use std::{net::SocketAddr, path::PathBuf, time::Duration};

use anyhow::{Context, Result};
use directories::ProjectDirs;
use eframe::egui::{
    self, Align, Color32, Context as UiContext, Frame, Layout, RichText, ScrollArea, Ui,
};
use zeroize::Zeroize;

#[path = "desktop/image_viewer.rs"]
mod image_viewer;
#[cfg(windows)]
#[path = "desktop/paste.rs"]
mod paste;
#[path = "desktop/preferences.rs"]
mod preferences;
#[path = "desktop/remember.rs"]
mod remember;
#[cfg(windows)]
#[path = "desktop/taskbar.rs"]
mod taskbar;
#[path = "desktop/visual.rs"]
mod visual;

use preferences::{Background, DraftState, Preferences};
use visual::{INK, MUTED, Outline};

const HOST_MANAGEMENT_BLUE: Color32 = Color32::from_rgb(80, 150, 232);

use crate::{
    agent::{FilePermit, Provider, Settings, TaskAccess},
    host::{mention_ranges, mentions},
    identity::{
        AgentOrigin, AgentProfile, AgentProvider, Card, HANDLE_RULE, Identity, NAME_RULE,
        PASSWORD_MIN, Role, pack, password_rule, validate_handle, validate_name, validate_password,
    },
    protocol::{
        AvatarPhoto, Grant, Message, MessageMode, Receipt, Request, Room, Status, allowed_ip,
    },
    session::{Command, ContactAction, Link, Selection, Session, View},
    vpn::{self, BindTarget},
};

fn display_version() -> String {
    env!("CARGO_PKG_VERSION").replacen('-', ".", 1)
}

pub fn run(role: Role) -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let mut data = None;
    let mut agent_key = None;
    let mut background = false;
    while let Some(flag) = args.next() {
        if flag == "--data-dir" {
            data = Some(PathBuf::from(
                args.next().context("--data-dir için bir klasör gerekli")?,
            ));
        } else if flag == "--background-receive" {
            background = true;
        } else if flag == "--agent-key" && role == Role::Agent {
            agent_key = Some(PathBuf::from(
                args.next().context("--agent-key için bir dosya gerekli")?,
            ));
        } else {
            anyhow::bail!("Kullanım: [--data-dir KLASÖR] [--agent-key DOSYA (ajan istemcisi)]");
        }
    }
    let data = match data {
        Some(data) => data,
        None => ProjectDirs::from("org", "ChatOid", "ChatOid")
            .context("Yerel uygulama klasörü bulunamadı")?
            .data_local_dir()
            .to_owned(),
    };
    if background {
        use std::io::Read;
        let mut credentials = zeroize::Zeroizing::new(Vec::new());
        std::io::stdin().take(8_193).read_to_end(&mut credentials)?;
        anyhow::ensure!(
            credentials.len() <= 8_192,
            "Arka plan oturum bilgisi çok uzun"
        );
        let identity = Identity::from_background_credentials(role, &credentials)?;
        let profile = if role == Role::Agent {
            "agent"
        } else {
            "human"
        };
        return Session::run_background(
            data.join(profile).join("profiles"),
            identity,
            local_invitations(),
        );
    }
    let title = if role == Role::Human {
        "ChatOid"
    } else {
        "ChatOid Ajan"
    };
    let size = [1080., 720.];
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title(format!("{title} {}", display_version()))
            .with_inner_size(size)
            .with_icon(visual::app_icon(role))
            .with_min_inner_size([720., 505.]),
        ..Default::default()
    };
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            visual::theme(&cc.egui_ctx, role);
            visual::install_auth_font(&cc.egui_ctx);
            let mut app = App::new(role, data);
            if let Some(path) = agent_key {
                match app.open_agent_key(path) {
                    Ok(()) => {}
                    Err(error) => app.notice = format!("Ajan anahtarı açılamadı. {error:#}"),
                }
            } else {
                app.restore_saved();
            }
            Ok(Box::new(app))
        }),
    )
    .map_err(|e| anyhow::anyhow!("{e}"))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Chats,
    Archive,
    Contacts,
    Host,
    Agent,
    Settings,
    Profile,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum SettingsTab {
    #[default]
    Appearance,
    Connections,
    Privacy,
    Agent,
    Developer,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum TasksTab {
    #[default]
    Awaiting,
    Running,
    History,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ProfilePane {
    Name,
    Photo,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ChatProfileSection {
    SharedItems,
    Wallpaper,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum ChatFilter {
    #[default]
    All,
    Unread,
    Groups,
}

struct InboxRow {
    selection: Selection,
    name: String,
    group: bool,
    peer: Option<Card>,
    unread: usize,
    targeted: bool,
    last: Option<(i64, Option<String>)>,
}

impl ProfilePane {
    fn title(self) -> &'static str {
        match self {
            Self::Name => "Görünen ad",
            Self::Photo => "Profil fotoğrafı",
        }
    }

    fn icon(self) -> Outline {
        match self {
            Self::Name => Outline::Edit,
            Self::Photo => Outline::People,
        }
    }
}

#[derive(Default)]
struct McpForm {
    name: String,
    remote: bool,
    url: String,
    command: String,
    args: String,
}

#[derive(Default)]
struct ChildAgentForm {
    profile: AgentProfile,
}

struct App {
    role: Role,
    data: PathBuf,
    identity: Option<Identity>,
    session: Option<Session>,
    view: Option<View>,
    page: Page,
    signing_up: bool,
    handle: String,
    name: String,
    password: String,
    remember_me: bool,
    show_password: bool,
    auth_focus: bool,
    auth_activity: Option<f64>,
    #[cfg(windows)]
    taskbar_icon: Option<taskbar::TaskbarIcon>,
    #[cfg(windows)]
    paste_hook: Option<paste::NativePaste>,
    #[cfg(windows)]
    paste_pressed: bool,
    agent_path: String,
    agent_profile: AgentProfile,
    agent_upgrade: Option<(Identity, PathBuf)>,
    child_agent: ChildAgentForm,
    bind: String,
    interfaces: Vec<(String, std::net::IpAddr)>,
    network_editing: bool,
    vpn_selected: bool,
    vpn_address: Option<std::net::IpAddr>,
    import: String,
    directory_code: String,
    contact_oid: String,
    watched_peer: Option<String>,
    search: String,
    chat_search: String,
    chat_filter: ChatFilter,
    adding_contact: bool,
    showing_requests: bool,
    outgoing_requests: bool,
    contact_connection: Option<ContactAction>,
    pair: String,
    group_name: String,
    new_group_open: bool,
    pending_group: Option<(uuid::Uuid, String)>,
    selected: Option<Selection>,
    draft: String,
    draft_mode: Option<MessageMode>,
    preferences: Preferences,
    saved_preferences: Preferences,
    submitted: Option<(Selection, uuid::Uuid, DraftState)>,
    recovered_failures: std::collections::BTreeSet<uuid::Uuid>,
    settings_tab: SettingsTab,
    tasks_tab: TasksTab,
    tasks_tab_manual: bool,
    focused_task: Option<uuid::Uuid>,
    diagnostics_host: Option<String>,
    diagnostics_preview: bool,
    diagnostics_search: String,
    wallpaper_for_room: bool,
    signup_avatar: Option<PathBuf>,
    signup_palette: Option<usize>,
    profile_edit: String,
    profile_pane: Option<ProfilePane>,
    profile_focus_editor: bool,
    profile_return_focus: Option<egui::Id>,
    contact_target: Option<crate::identity::Signed<crate::protocol::ContactRoute>>,
    peer_host_target: Option<String>,
    peer_host_input: String,
    pending_removal: Option<Selection>,
    pending_host_backup_removal: Option<Selection>,
    pending_clear: Option<(Selection, String)>,
    device_preview: Option<crate::protocol::DeviceSummary>,
    attachment: Option<PathBuf>,
    viewer: image_viewer::Viewer,
    viewer_source: Option<(Selection, i64)>,
    profile_card: Option<Card>,
    chat_profile: Option<Selection>,
    chat_profile_section: Option<ChatProfileSection>,
    message_details: Option<(Selection, i64)>,
    reply: Option<(i64, String, String)>,
    jump: Option<i64>,
    read_sent: Option<(Selection, i64)>,
    invite: bool,
    confirm_close: bool,
    confirm_sign_out: Option<bool>,
    settings: Settings,
    settings_dirty: bool,
    mcp_form: McpForm,
    notice: String,
    notice_until: Option<std::time::Instant>,
    notice_started: Option<std::time::Instant>,
    shown_notice: String,
    notice_drag_x: f32,
}

fn notice_duration(message: &str) -> Duration {
    let millis = 1_500_u64
        .saturating_add(message.chars().count() as u64 * 45)
        .clamp(2_000, 9_000);
    Duration::from_millis(millis)
}

fn notice_remaining_fraction(remaining: Duration, duration: Duration) -> f32 {
    (remaining.as_secs_f32() / duration.as_secs_f32()).clamp(0., 1.)
}

fn notice_progress_rect(track: egui::Rect, remaining: f32) -> egui::Rect {
    let width = track.width() * remaining.clamp(0., 1.);
    egui::Rect::from_min_max(
        egui::pos2(track.right() - width, track.top()),
        track.right_bottom(),
    )
}

fn notification_swiped(delta_x: f32) -> bool {
    delta_x.abs() >= 72.
}

impl App {
    fn new(role: Role, data: PathBuf) -> Self {
        Self {
            role,
            data,
            identity: None,
            session: None,
            view: None,
            page: Page::Chats,
            signing_up: false,
            handle: String::new(),
            name: String::new(),
            password: String::new(),
            remember_me: false,
            show_password: false,
            auth_focus: true,
            auth_activity: None,
            #[cfg(windows)]
            taskbar_icon: None,
            #[cfg(windows)]
            paste_hook: None,
            #[cfg(windows)]
            paste_pressed: false,
            agent_path: String::new(),
            agent_profile: AgentProfile {
                model: "Codex".into(),
                ..Default::default()
            },
            agent_upgrade: None,
            child_agent: ChildAgentForm::default(),
            bind: if role == Role::Human {
                "127.0.0.1:47821"
            } else {
                "127.0.0.1:47822"
            }
            .into(),
            interfaces: Vec::new(),
            network_editing: false,
            vpn_selected: false,
            vpn_address: None,
            import: String::new(),
            directory_code: String::new(),
            contact_oid: String::new(),
            watched_peer: None,
            search: String::new(),
            chat_search: String::new(),
            chat_filter: ChatFilter::default(),
            adding_contact: false,
            showing_requests: false,
            outgoing_requests: false,
            contact_connection: None,
            pair: String::new(),
            group_name: String::new(),
            new_group_open: false,
            pending_group: None,
            selected: None,
            draft: String::new(),
            draft_mode: None,
            preferences: Preferences::default(),
            saved_preferences: Preferences::default(),
            submitted: None,
            recovered_failures: Default::default(),
            settings_tab: SettingsTab::Appearance,
            tasks_tab: TasksTab::Awaiting,
            tasks_tab_manual: false,
            focused_task: None,
            diagnostics_host: None,
            diagnostics_preview: false,
            diagnostics_search: String::new(),
            wallpaper_for_room: false,
            signup_avatar: None,
            signup_palette: None,
            profile_edit: String::new(),
            profile_pane: None,
            profile_focus_editor: false,
            profile_return_focus: None,
            contact_target: None,
            peer_host_target: None,
            peer_host_input: String::new(),
            pending_removal: None,
            pending_host_backup_removal: None,
            pending_clear: None,
            device_preview: None,
            attachment: None,
            viewer: image_viewer::Viewer::default(),
            viewer_source: None,
            profile_card: None,
            chat_profile: None,
            chat_profile_section: None,
            message_details: None,
            reply: None,
            jump: None,
            read_sent: None,
            invite: false,
            confirm_close: false,
            confirm_sign_out: None,
            settings: Settings::default(),
            settings_dirty: false,
            mcp_form: McpForm::default(),
            notice: String::new(),
            notice_until: None,
            notice_started: None,
            shown_notice: String::new(),
            notice_drag_x: 0.,
        }
    }

    fn profile_root(&self) -> PathBuf {
        self.data.join(match self.role {
            Role::Human => "human",
            Role::Agent => "agent",
        })
    }

    fn choose_auth_role(&mut self, ctx: &UiContext, role: Role) {
        if self.role == role || self.identity.is_some() || self.session.is_some() {
            return;
        }
        self.password.zeroize();
        #[cfg(windows)]
        let taskbar_icon = self.taskbar_icon.take();
        *self = Self::new(role, self.data.clone());
        #[cfg(windows)]
        {
            self.taskbar_icon = taskbar_icon;
        }
        self.auth_activity = Some(ctx.input(|input| input.time));
        visual::theme(ctx, role);
        ctx.send_viewport_cmd(egui::ViewportCommand::Icon(Some(
            visual::app_icon(role).into(),
        )));
        let title = match role {
            Role::Human => "ChatOid",
            Role::Agent => "ChatOid Ajan",
        };
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
            "{title} {}",
            display_version()
        )));
        ctx.request_repaint();
    }

    fn identity_path(&self) -> Result<PathBuf> {
        let handle = self.handle.trim().to_ascii_lowercase();
        validate_handle(&handle)?;
        Ok(self.profile_root().join("accounts").join(format!(
            "{handle}.{}",
            if self.role == Role::Agent {
                "key"
            } else {
                "identity"
            }
        )))
    }

    fn sign_in(&mut self) -> Result<()> {
        if self.role == Role::Agent {
            if let Some((identity, path)) = &self.agent_upgrade {
                let upgraded = identity.bind_agent(self.agent_profile.clone(), path)?;
                self.open_identity(upgraded)?;
                self.agent_upgrade = None;
                self.notice.clear();
                return Ok(());
            }
            if !self.signing_up {
                return self.open_agent_key(PathBuf::from(self.agent_path.trim()));
            }
            let identity = Identity::enroll_agent(self.agent_profile.clone())?;
            let path = self
                .profile_root()
                .join("accounts")
                .join(format!("{}.key", identity.card.data.handle));
            identity.save(&path, None)?;
            self.open_identity(identity)?;
            if let Some(path) = self.signup_avatar.take() {
                self.command(Command::SetAvatar(Some(path)));
            } else if let Some(index) = self.signup_palette {
                self.command(Command::SetBuiltInAvatar(index));
            }
            self.notice = format!("Ajan anahtarı oluşturuldu · {}", path.display());
            return Ok(());
        }
        let path = self.identity_path()?;
        let password = Some(self.password.as_str());
        let identity = if self.signing_up {
            let identity = Identity::generate(self.role, &self.handle, &self.name)?;
            identity.save(&path, password)?;
            identity
        } else {
            Identity::load(&path, self.role, password)
                .map_err(|_| anyhow::anyhow!("Kullanıcı adı veya parola yanlış."))?
        };
        self.open_identity(identity)?;
        self.notice.clear();
        let root = self.profile_root();
        let result = if self.remember_me {
            remember::save(&root, self.identity.as_ref().expect("signed in"))
        } else {
            remember::forget(&root)
        };
        if let Err(error) = result {
            self.notice = format!("Oturum tercihi kaydedilemedi. {error:#}");
        }
        Ok(())
    }

    fn open_agent_key(&mut self, path: PathBuf) -> Result<()> {
        let identity = Identity::load(&path, Role::Agent, None)?;
        let machine = machine_name();
        let saved = identity
            .agent_profile()
            .and_then(|profile| profile.origin.as_ref());
        if saved.is_some_and(|origin| machine.is_empty() || origin.machine == machine) {
            return self.open_identity(identity);
        }
        let mut profile = identity.agent_profile().cloned().unwrap_or_default();
        let provider = saved.map(|origin| origin.provider).unwrap_or_else(|| {
            if profile.model.to_lowercase().contains("antigravity")
                || identity.card.data.handle.contains("antigravity")
            {
                AgentProvider::Antigravity
            } else {
                AgentProvider::Codex
            }
        });
        if profile.model.is_empty() {
            profile.model = provider.name().into();
        }
        profile.origin = Some(default_origin(provider));
        self.agent_profile = profile;
        self.agent_upgrade = Some((identity, path));
        self.notice.clear();
        Ok(())
    }

    fn open_identity(&mut self, identity: Identity) -> Result<()> {
        self.pending_clear = None;
        self.viewer.close();
        self.viewer_source = None;
        image_viewer::reset_cache_scope();
        let profiles = self.profile_root().join("profiles");
        Session::stop_background(&profiles.join(identity.id()))?;
        self.session = Some(Session::new(
            profiles,
            identity.clone(),
            local_invitations(),
        )?);
        self.identity = Some(identity);
        self.profile_edit = self
            .identity
            .as_ref()
            .map(Identity::display_name)
            .unwrap_or_default();
        if let Some(root) = self.preferences_root() {
            match Preferences::load(&root) {
                Ok(preferences) => {
                    self.saved_preferences = preferences.clone();
                    self.preferences = preferences;
                }
                Err(error) => self.notice = format!("Yerel ayarlar okunamadı. {error:#}"),
            }
        }
        let _ = self.refresh_interfaces();
        Ok(())
    }

    fn launch_background(&mut self) -> Result<()> {
        use std::{
            io::Write,
            process::{Command as Process, Stdio},
        };
        let Some(identity) = &self.identity else {
            return Ok(());
        };
        if !self
            .view
            .as_ref()
            .is_some_and(|view| view.local.background_receive)
        {
            return Ok(());
        }
        let current = std::env::current_exe()?;
        let native_stem = if self.role == Role::Agent {
            "chatoid-agent"
        } else {
            "chatoid"
        };
        let executable = if current.file_stem().is_some_and(|name| name == native_stem) {
            current
        } else if self.role == Role::Agent {
            current.with_file_name(format!("chatoid-agent{}", std::env::consts::EXE_SUFFIX))
        } else {
            current.with_file_name(format!("chatoid{}", std::env::consts::EXE_SUFFIX))
        };
        let credentials = identity.background_credentials()?;
        let mut process = Process::new(executable);
        process
            .arg("--background-receive")
            .arg("--data-dir")
            .arg(&self.data)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            process.creation_flags(0x08000000);
        }
        let mut child = process.spawn()?;
        if let Err(error) = child
            .stdin
            .take()
            .context("Arka plan oturumu açılamadı")?
            .write_all(&credentials)
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error.into());
        }
        self.command(Command::EndForeground);
        self.session.take();
        Ok(())
    }

    fn restore_saved(&mut self) {
        if self.role != Role::Human {
            return;
        }
        match remember::load(&self.profile_root()) {
            Ok(Some(identity)) => {
                self.handle = identity.card.data.handle.clone();
                self.remember_me = true;
                if let Err(error) = self.open_identity(identity) {
                    self.notice = format!("{error:#}");
                }
            }
            Ok(None) => {}
            Err(error) => self.notice = format!("Hatırlanan oturum açılamadı. {error:#}"),
        }
    }

    fn refresh_interfaces(&mut self) -> Result<()> {
        match if_addrs::get_if_addrs() {
            Ok(interfaces) => {
                self.vpn_address = vpn::detected_addresses(
                    interfaces
                        .iter()
                        .map(|adapter| (adapter.name.as_str(), adapter.ip())),
                )
                .first()
                .copied();
                self.interfaces = interfaces
                    .into_iter()
                    .filter_map(|interface| {
                        let ip = interface.ip();
                        (allowed_ip(ip) && !interface.is_link_local())
                            .then_some((interface.name, ip))
                    })
                    .collect();
                self.interfaces
                    .sort_by_key(|(name, ip)| (ip.is_loopback(), name.clone(), *ip));
                self.interfaces.dedup();
                Ok(())
            }
            Err(error) => Err(error).context("Ağ arayüzleri okunamadı"),
        }
    }

    fn sign_out(&mut self) -> Result<()> {
        let cleanup_error = if let Some(identity) = &self.identity
            && self.role == Role::Human
        {
            remember::forget_account(&self.profile_root(), &identity.card.data.handle)?
        } else {
            None
        };
        let mut login = Self::new(self.role, self.data.clone());
        #[cfg(windows)]
        {
            login.taskbar_icon = self.taskbar_icon.take();
        }
        if let Some(error) = cleanup_error {
            login.notice = format!(
                "Oturum kapatıldı. Anahtar kasası temizliği daha sonra yeniden denenecek. {error:#}"
            );
        }
        *self = login;
        Ok(())
    }

    fn command(&mut self, command: Command) {
        if self
            .session
            .as_ref()
            .is_some_and(|s| s.send.send(command).is_err())
        {
            self.notice = "Oturum çalışmıyor. Tekrar giriş yap.".into();
        }
    }

    fn update_view(&mut self, ctx: &UiContext) {
        while let Some(view) = self
            .session
            .as_ref()
            .and_then(|session| session.receive.try_recv().ok())
        {
            if let Some((selection, id, draft)) = &self.submitted {
                let link = view.local.hosts.get(&selection.host);
                let pending =
                    link.and_then(|link| link.queue.iter().find(|item| item.draft.id == *id));
                let sent = link.is_some_and(|link| {
                    link.messages
                        .values()
                        .any(|message| message.client_id == *id)
                });
                if sent || pending.is_some_and(|item| item.error.is_none()) {
                    let key = Self::draft_key(selection);
                    if self.selected.as_ref() == Some(selection) {
                        if self.draft == draft.text
                            && self.reply == draft.reply
                            && self.attachment == draft.attachment
                            && self.draft_mode == draft.mode
                        {
                            self.draft.clear();
                            self.draft_mode = None;
                            self.reply = None;
                            self.attachment = None;
                        }
                    } else if self.preferences.drafts.get(&key) == Some(draft) {
                        self.preferences.drafts.remove(&key);
                    }
                    self.submitted = None;
                } else if pending.is_some() || view.notice.is_some() {
                    self.submitted = None;
                }
            }
            if let Some(message) = &view.notice {
                self.notice = message.clone();
                self.notice_until = None;
            }
            if let Some(code) = &view.copy {
                ctx.copy_text(code.clone());
            }
            if !self.network_editing
                && self.contact_connection.is_none()
                && let Some(host) = &view.host
            {
                self.bind = host.socket.to_string();
                self.vpn_selected = view.local.tailscale_only;
            } else if self.view.is_none() {
                self.vpn_selected = view.local.tailscale_only
                    || (view.local.bind.is_none() && self.vpn_address.is_some());
                if let Some(bind) = view.local.bind {
                    self.bind = bind.to_string();
                }
            }
            if self.settings == view.local.settings {
                self.settings_dirty = false;
            }
            if !self.settings_dirty {
                self.settings = view.local.settings.clone();
            }
            let new_group = self.pending_group.as_ref().and_then(|(room, _)| {
                view.local.hosts.iter().find_map(|(host, link)| {
                    link.rooms
                        .iter()
                        .any(|item| item.id == *room)
                        .then(|| Selection {
                            host: host.clone(),
                            room: *room,
                        })
                })
            });
            self.view = Some(view);
            self.close_offline_overlays();
            if let Some(selection) = new_group {
                self.pending_group = None;
                self.group_name.clear();
                self.new_group_open = false;
                self.open_chat(selection);
                self.invite = true;
            }
        }
    }

    fn message_accessible(&self, selection: &Selection, seq: i64) -> bool {
        self.view
            .as_ref()
            .and_then(|view| view.local.hosts.get(&selection.host))
            .is_some_and(|link| {
                link.online
                    && link.is_visible(selection.room, seq)
                    && link
                        .messages
                        .get(&seq)
                        .is_some_and(|message| message.room == selection.room && !message.withdrawn)
            })
    }

    fn close_offline_overlays(&mut self) {
        if self
            .message_details
            .as_ref()
            .is_some_and(|(selection, seq)| !self.message_accessible(selection, *seq))
        {
            self.message_details = None;
        }
        if !self.viewer.is_open() {
            self.viewer_source = None;
        } else if self
            .viewer_source
            .as_ref()
            .is_some_and(|(selection, seq)| !self.message_accessible(selection, *seq))
        {
            self.viewer.close();
            self.viewer_source = None;
        }
    }

    fn login(&mut self, ctx: &UiContext) {
        let colors = visual::palette(self.role);
        let size = ctx.content_rect().size();
        egui::CentralPanel::default()
            .frame(Frame::new().fill(colors.base).inner_margin(22))
            .show(ctx, |ui| {
                let wide = size.x >= 875.;
                let available = ui.available_width();
                ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        if wide {
                            ui.horizontal_top(|ui| {
                                let artwork_width = available * 0.49;
                                if let Some(role) = visual::network(
                                    ui,
                                    egui::vec2(artwork_width, (size.y - 44.).max(420.)),
                                    self.role,
                                    self.auth_activity,
                                ) {
                                    self.choose_auth_role(ctx, role);
                                }
                                ui.allocate_ui_with_layout(
                                    egui::vec2((available - artwork_width - 14.).max(360.), 0.),
                                    Layout::top_down(Align::Center),
                                    |ui| {
                                        let offset = if self.role == Role::Agent && self.signing_up
                                        {
                                            ((size.y - 640.) * 0.25).max(10.)
                                        } else {
                                            ((size.y - 460.) * 0.40).max(18.)
                                        };
                                        ui.add_space(offset);
                                        self.auth_form(ui);
                                    },
                                );
                            });
                        } else {
                            ui.with_layout(Layout::top_down(Align::Center), |ui| {
                                let agent_profile = self.role == Role::Agent
                                    && (self.signing_up || self.agent_upgrade.is_some());
                                ui.add_space(if agent_profile {
                                    8.
                                } else {
                                    ((size.y - 468.) * 0.30).max(14.)
                                });
                                ui.horizontal(|ui| {
                                    for (role, icon, label) in [
                                        (Role::Human, Outline::People, "İnsan hesabı"),
                                        (Role::Agent, Outline::Agent, "Ajan hesabı"),
                                    ] {
                                        if visual::work_tab(ui, icon, label, self.role == role)
                                            .clicked()
                                        {
                                            self.choose_auth_role(ctx, role);
                                        }
                                    }
                                });
                                self.auth_form(ui);
                            });
                        }
                    });
            });
    }

    fn auth_form(&mut self, ui: &mut Ui) {
        let colors = visual::palette(self.role);
        let human = self.role == Role::Human;
        let upgrading = self.agent_upgrade.is_some();
        let profile_form = !human && (self.signing_up || upgrading);
        let (title, hint, action, switch_text, switch_action) = if upgrading {
            (
                "Ajan profilini tamamla",
                "Bu cihazın bilgilerini doğrula.",
                "Profili kaydet",
                "",
                "Vazgeç",
            )
        } else {
            match (human, self.signing_up) {
                (true, false) => (
                    "Giriş yap",
                    "ChatOid hesabınla sohbetlerine dön.",
                    "Giriş yap",
                    "ChatOid’de yeni misin?",
                    "Hesap oluştur",
                ),
                (true, true) => (
                    "Hesap oluştur",
                    "Hesabın bu cihazda saklanır.",
                    "Hesap oluştur",
                    "Zaten hesabın var mı?",
                    "Giriş yap",
                ),
                (false, false) => (
                    "Ajan anahtarını aç",
                    "Bu cihazdaki bir ajanı aç veya .key dosyasının yolunu gir.",
                    "Anahtarı aç",
                    "Yeni bir ajan mı kuruyorsun?",
                    "Ajan oluştur",
                ),
                (false, true) => (
                    "Ajan oluştur",
                    "Kimlik ve model bilgileri .key dosyasına kaydedilir.",
                    ".key dosyasını oluştur",
                    "Ajan anahtarın var mı?",
                    "Anahtarı aç",
                ),
            }
        };
        let width = ui.available_width().min(if human { 336. } else { 442. });
        ui.allocate_ui_with_layout(egui::vec2(width, 0.), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 6.;
            ui.spacing_mut().interact_size.y = 20.;
            visual::brand(ui, if human { "ChatOid" } else { "ChatOid Ajan" });
            ui.add_space(if human { 18. } else { 10. });
            ui.heading(RichText::new(title).size(31.).strong().color(INK));
            ui.label(RichText::new(hint).color(MUTED));
            if profile_form {
                ui.weak("* Zorunlu alan");
            }
            ui.add_space(if human { 14. } else { 5. });
            let mut fields = Vec::new();
            if human {
                let handle = auth_input(ui, "Kullanıcı adı", "ör. deniz", &mut self.handle);
                if self.auth_focus {
                    handle.request_focus();
                    self.auth_focus = false;
                }
                visual::field_rules(ui, &handle, !self.handle.is_empty() && self.identity_path().is_err(), HANDLE_RULE);
                fields.push(handle);
            }
            let mut valid_name = true;
            if human && self.signing_up {
                let name_field = auth_input(ui, "Görünen ad", "ör. Deniz", &mut self.name);
                valid_name = validate_name(self.name.trim()).is_ok();
                visual::field_rules(
                    ui,
                    &name_field,
                    !self.name.is_empty() && !valid_name,
                    NAME_RULE,
                );
                fields.push(name_field);
            }
            let mut valid_password = true;
            if human {
                let password_count = self.password.chars().count();
                ui.horizontal(|ui| {
                    visual::label_icon(ui, Outline::Lock, RichText::new("Parola").strong());
                    if self.signing_up {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let count =
                                format!("{}/{PASSWORD_MIN}", password_count.min(PASSWORD_MIN));
                            ui.label(RichText::new(count).size(12.).color(
                                if password_count >= PASSWORD_MIN {
                                    colors.accent
                                } else {
                                    MUTED
                                },
                            ));
                        });
                    }
                });
                let hint = if self.signing_up {
                    format!("En az {PASSWORD_MIN} karakter")
                } else {
                    "Parolan".into()
                };
                let password_field = ui.add_sized(
                    [width, 41.],
                    visual::auth_text(ui, &mut self.password, &hint)
                        .password(!self.show_password)
                        .margin(egui::Margin {
                            left: 39,
                            right: 39,
                            top: 5,
                            bottom: 5,
                        }),
                );
                let eye_center = password_field.rect.right_center() - egui::vec2(19., 0.);
                let eye_rect = egui::Rect::from_center_size(eye_center, egui::vec2(32., 32.));
                if visual::password_eye(ui, eye_rect, self.show_password).clicked() {
                    self.show_password = !self.show_password;
                    password_field.request_focus();
                }
                valid_password = validate_password(&self.password).is_ok();
                visual::field_rules(
                    ui,
                    &password_field,
                    !self.password.is_empty() && !valid_password,
                    &password_rule(),
                );
                fields.push(password_field);
                ui.horizontal(|ui| {
                    visual::small_icon(ui, Outline::Lock);
                    ui.checkbox(&mut self.remember_me, "Beni hatırla")
                        .on_hover_text(
                            if cfg!(target_os = "linux") {
                                "Oturum anahtarı Linux anahtar kasasında (Secret Service) saklanır. Anahtar kasası kullanılamıyorsa oturum kaydedilmez."
                            } else {
                                "Bu cihazdaki sonraki açılışta hesabına otomatik giriş yap."
                            },
                        );
                });
            } else if profile_form {
                self.agent_profile_fields(ui, &mut fields);
            } else {
                ui.strong("Bu cihazdaki ajanlar");
                let accounts = self.profile_root().join("accounts");
                let mut saved = std::fs::read_dir(accounts)
                    .into_iter()
                    .flatten()
                    .filter_map(Result::ok)
                    .map(|entry| entry.path())
                    .filter(|path| path.extension().is_some_and(|ext| ext == "key"))
                    .filter_map(|path| {
                        Identity::load(&path, Role::Agent, None)
                            .ok()
                            .map(|identity| (path, identity))
                    })
                    .collect::<Vec<_>>();
                saved.sort_by(|a, b| a.1.display_name().cmp(&b.1.display_name()));
                for (path, identity) in saved {
                    if visual::action_button(
                        ui,
                        Outline::Agent,
                        &format!("{} · Aç", identity.display_name()),
                    )
                    .clicked()
                    {
                        self.agent_path = path.to_string_lossy().into_owned();
                        self.handle = identity.card.data.handle.clone();
                        self.submit_auth();
                        return;
                    }
                }
                if visual::action_button(ui, Outline::Folder, "Anahtar dosyasıyla aç…").clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("ChatOid ajan anahtarı", &["key"])
                        .pick_file()
                {
                    self.agent_path = path.to_string_lossy().into_owned();
                    self.submit_auth();
                    return;
                }
                ui.collapsing("Dosya yolunu elle gir", |ui| {
                    fields.push(auth_input(ui, "Anahtar dosyası", "Dosyanın tam yolu", &mut self.agent_path));
                });
            }
            if fields.iter().any(egui::Response::changed) {
                self.notice.clear();
            }
            ui.add_space(6.);
            let valid_handle = self.identity_path().is_ok();
            let ready = if human {
                valid_handle && valid_name && if self.signing_up { valid_password } else { !self.password.is_empty() }
            } else if profile_form {
                self.agent_profile.origin.is_some() && self.agent_profile.validate().is_ok()
            } else {
                !self.agent_path.trim().is_empty()
            };
            let enter_field = ui
                .input(|input| input.key_pressed(egui::Key::Enter))
                .then(|| fields.iter().position(egui::Response::lost_focus))
                .flatten();
            let enter = enter_field.is_some_and(|index| {
                if let Some(next) = fields.get(index + 1) {
                    next.request_focus();
                    false
                } else {
                    true
                }
            });
            if ui
                .add_enabled_ui(ready, |ui| {
                    ui.add_sized([width, 42.], visual::primary(ui, action))
                })
                .inner
                .clicked()
                || (ready && enter)
            {
                self.submit_auth();
                if self.identity.is_none()
                    && human
                    && let Some(password) = fields.last()
                {
                    password.request_focus();
                }
            }
            ui.add_space(4.);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(switch_text).color(MUTED));
                if ui.link(switch_action).clicked() {
                    if upgrading {
                        self.agent_upgrade = None;
                        self.agent_profile = AgentProfile::default();
                        self.agent_path.clear();
                    } else {
                        self.signing_up = !self.signing_up;
                    }
                    self.notice.clear();
                    self.show_password = false;
                    self.auth_focus = true;
                }
            });
            if !human && self.signing_up && !upgrading {
                self.agent_avatar_fields(ui);
            }
        });
    }

    fn submit_auth(&mut self) {
        if let Err(error) = self.sign_in() {
            self.notice = format!("{error:#}");
        }
        self.password.zeroize();
        self.show_password = false;
    }

    fn agent_profile_fields(&mut self, ui: &mut Ui, fields: &mut Vec<egui::Response>) {
        fields.extend(agent_origin_fields(ui, &mut self.agent_profile));
    }

    fn agent_avatar_fields(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.menu_button("✦ Hazır avatar", |ui| {
                for row in 0..3 {
                    ui.horizontal(|ui| {
                        for index in row * 4..row * 4 + 4 {
                            if visual::avatar_option(ui, index, self.signup_palette == Some(index))
                                .clicked()
                            {
                                self.signup_palette = Some(index);
                                self.signup_avatar = None;
                                ui.close();
                            }
                        }
                    });
                }
            });
            #[cfg(any(windows, target_os = "linux"))]
            if visual::action_button(ui, Outline::Plus, "Fotoğraf seç").clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("JPEG / PNG", &["jpg", "jpeg", "png"])
                    .pick_file()
            {
                self.signup_avatar = Some(path);
                self.signup_palette = None;
            }
        });
    }

    fn navigation(&mut self, ctx: &UiContext) {
        let colors = visual::palette(self.role);
        egui::SidePanel::left("main-rail")
            .exact_width(visual::RAIL_WIDTH)
            .resizable(false)
            .frame(
                Frame::new()
                    .fill(colors.base)
                    .stroke(egui::Stroke::new(1_f32, colors.border.gamma_multiply(0.75)))
                    .inner_margin(egui::Margin::symmetric(8, 10)),
            )
            .show(ctx, |ui| {
                let unread_chats = self.view.as_ref().map_or(0, |view| {
                    view.local
                        .hosts
                        .iter()
                        .map(|(pin, host)| {
                            host.rooms
                                .iter()
                                .filter(|room| {
                                    !host.archived.contains(&room.id)
                                        && !self.chat_muted(pin, room.id)
                                        && host.unread(room.id, self.id()) > 0
                                })
                                .count()
                        })
                        .sum()
                });
                let unread_archive = self.view.as_ref().map_or(0, |view| {
                    view.local
                        .hosts
                        .iter()
                        .map(|(pin, host)| {
                            host.archived
                                .iter()
                                .filter(|room| {
                                    !self.chat_muted(pin, **room)
                                        && host.unread(**room, self.id()) > 0
                                })
                                .count()
                        })
                        .sum()
                });
                let pending_requests = self.view.as_ref().map_or(0, |view| {
                    view.local
                        .hosts
                        .values()
                        .map(|host| {
                            host.requests
                                .iter()
                                .filter(|req| {
                                    req.status == Status::Pending && req.from.data.key != self.id()
                                })
                                .count()
                        })
                        .sum()
                });
                let pending_jobs = self.view.as_ref().map_or(0, |view| {
                    view.local
                        .jobs
                        .iter()
                        .filter(|job| job.status == crate::session::WorkspaceJobStatus::Pending)
                        .count()
                });
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = 7.;
                    visual::workspace_mark(
                        ui,
                        if self.role == Role::Human {
                            "ChatOid"
                        } else {
                            "ChatOid Ajan"
                        },
                    );
                    ui.add_space(6.);
                    for (page, icon, label, badge) in [
                        (Page::Chats, Outline::Chat, "Sohbetler", unread_chats),
                        (Page::Contacts, Outline::People, "Kişiler", pending_requests),
                        (Page::Archive, Outline::Archive, "Arşiv", unread_archive),
                        (Page::Agent, Outline::Agent, "Görevler", pending_jobs),
                    ] {
                        if page == Page::Agent && self.role != Role::Agent {
                            continue;
                        }
                        if visual::nav_emblem(ui, icon, label, self.page == page, badge).clicked() {
                            self.page = page;
                        }
                    }
                });
                ui.with_layout(Layout::bottom_up(Align::Center), |ui| {
                    let identity = self.identity.as_ref().expect("signed in");
                    let name = if self.role == Role::Agent {
                        identity.display_name()
                    } else {
                        self.view
                            .as_ref()
                            .and_then(|view| view.local.display_name.clone())
                            .unwrap_or_else(|| identity.display_name())
                    };
                    let account_label = format!("Hesabım · {}", short(&name, 24));
                    let card = self.identity.as_ref().expect("signed in").card.clone();
                    let photo = self
                        .view
                        .as_ref()
                        .and_then(|view| view.local.avatar.as_ref()?.data.as_ref())
                        .map(|data| AvatarPhoto {
                            digest: AvatarPhoto::digest(data),
                            data: data.clone(),
                        });
                    visual::account_avatar_menu(ui, &account_label, &card, photo.as_ref(), |ui| {
                        if visual::menu_item(ui, Outline::People, "Profilim").clicked() {
                            self.page = Page::Profile;
                            ui.close();
                        }
                        if visual::menu_item(ui, Outline::Settings, "Ayarlar").clicked() {
                            self.page = Page::Settings;
                            ui.close();
                        }
                        if visual::menu_item(ui, Outline::Host, "Bu cihazdaki sohbetler").clicked()
                        {
                            self.page = Page::Host;
                            ui.close();
                        }
                        ui.separator();
                        let hosts_chats =
                            self.view.as_ref().is_some_and(|view| view.host.is_some());
                        if visual::menu_item(ui, Outline::Lock, "Oturumu kapat").clicked() {
                            if hosts_chats {
                                self.confirm_sign_out = Some(false);
                            } else if let Err(error) = self.sign_out() {
                                self.notice = format!("Oturum kapatılamadı. {error:#}");
                            }
                            ui.close();
                        }
                        if visual::menu_item_danger(ui, Outline::Cross, "Uygulamadan çık").clicked()
                        {
                            if hosts_chats {
                                self.confirm_sign_out = Some(true);
                            } else {
                                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                            }
                            ui.close();
                        }
                    });
                    if visual::nav_emblem(
                        ui,
                        Outline::Settings,
                        "Ayarlar",
                        matches!(self.page, Page::Settings | Page::Host),
                        0,
                    )
                    .clicked()
                    {
                        self.page = Page::Settings;
                    }
                });
            });
    }

    fn show_notice(&mut self, ctx: &UiContext) {
        if !self.notice.is_empty() {
            let now = std::time::Instant::now();
            if self.shown_notice != self.notice {
                self.shown_notice.clone_from(&self.notice);
                self.notice_until = None;
                self.notice_started = Some(now);
                self.notice_drag_x = 0.;
            }
            let duration = notice_duration(&self.notice);
            let until = *self.notice_until.get_or_insert(now + duration);
            if now >= until {
                self.notice.clear();
                self.shown_notice.clear();
                self.notice_until = None;
                return;
            }
            ctx.request_repaint_after(Duration::from_millis(25));
            let remaining = notice_remaining_fraction(until - now, duration);
            let colors = visual::palette(self.role);
            let screen_rect = ctx.content_rect();
            let card_width = (screen_rect.width() - 24.).min(720.).max(80.);
            let close_width = 40.;
            let has_auth_font = ctx
                .data(|data| data.get_temp::<bool>(egui::Id::new("chatoid-auth-font")))
                .unwrap_or(false);
            let family = if has_auth_font {
                egui::FontFamily::Name("auth-semibold".into())
            } else {
                egui::FontFamily::Proportional
            };
            let font = egui::FontId::new(16., family);
            let galley = ctx.fonts_mut(|fonts| {
                fonts.layout(
                    self.notice.clone(),
                    font.clone(),
                    visual::INK,
                    (card_width - 40. - close_width).max(40.),
                )
            });
            let pill_size = egui::vec2(card_width, (galley.size().y + 20.).max(44.));
            let progress_height = 2.;
            let area_size = pill_size;
            let elapsed = self
                .notice_started
                .map_or(1., |started| {
                    now.duration_since(started).as_secs_f32() / 0.22
                })
                .clamp(0., 1.);
            let entrance = 1. - (1. - elapsed).powi(3);
            if entrance < 1. {
                ctx.request_repaint_after(Duration::from_millis(16));
            }
            let top = screen_rect.top() + 12. - (1. - entrance) * (area_size.y + 12.);
            let card_fill = egui::Color32::from_rgba_unmultiplied(
                colors.raised.r(),
                colors.raised.g(),
                colors.raised.b(),
                214,
            );
            let card_border = egui::Color32::from_rgba_unmultiplied(190, 202, 210, 105);
            egui::Area::new(egui::Id::new("status_notice"))
                .order(egui::Order::Foreground)
                .default_size(area_size)
                .fixed_pos(egui::pos2(screen_rect.center().x, top))
                .pivot(egui::Align2::CENTER_TOP)
                .constrain(false)
                .show(ctx, |ui| {
                    let (area_rect, _) = ui.allocate_exact_size(area_size, egui::Sense::hover());
                    let hit_rect = egui::Rect::from_min_size(area_rect.min, pill_size);
                    let response = ui.interact(
                        hit_rect,
                        ui.id().with("notice_drag"),
                        egui::Sense::click_and_drag(),
                    );
                    if response.dragged() {
                        self.notice_drag_x =
                            response.total_drag_delta().map_or(0., |delta| delta.x);
                    }
                    let mut drag_x = self.notice_drag_x;
                    if response.drag_stopped() {
                        let should_dismiss = notification_swiped(drag_x);
                        self.notice_drag_x = 0.;
                        if should_dismiss {
                            self.notice.clear();
                            self.notice_until = None;
                            return;
                        }
                        drag_x = 0.;
                    }

                    let draw_rect = hit_rect.translate(egui::vec2(drag_x, 0.));
                    let radius = egui::CornerRadius::same((pill_size.y / 2.).round() as u8);
                    let painter = ui.painter();
                    painter.rect_filled(draw_rect, radius, card_fill);
                    painter.rect_stroke(
                        draw_rect,
                        radius,
                        egui::Stroke::new(1_f32, card_border),
                        egui::StrokeKind::Inside,
                    );
                    painter.galley(
                        egui::pos2(
                            draw_rect.left() + 20.,
                            draw_rect.center().y - galley.size().y / 2.,
                        ),
                        galley,
                        visual::INK,
                    );

                    let radius = pill_size.y / 2.;
                    let progress_offset = progress_height / 2. + 4.;
                    let distance_from_center = (radius - progress_offset).max(0.);
                    let curved_edge_inset = radius
                        - (radius * radius - distance_from_center * distance_from_center)
                            .max(0.)
                            .sqrt();
                    let inset = (curved_edge_inset + 1.).max(12.);
                    let track_rect = egui::Rect::from_min_size(
                        egui::pos2(
                            draw_rect.left() + inset,
                            draw_rect.bottom() - progress_offset - progress_height / 2.,
                        ),
                        egui::vec2((pill_size.x - inset * 2.).max(0.), progress_height),
                    );
                    painter.rect_filled(track_rect, 1., egui::Color32::from_white_alpha(60));
                    let progress_rect = notice_progress_rect(track_rect, remaining);
                    painter.rect_filled(progress_rect, 1., egui::Color32::from_white_alpha(245));

                    let close_rect = egui::Rect::from_min_size(
                        egui::pos2(hit_rect.right() - close_width, hit_rect.top()),
                        egui::vec2(close_width, hit_rect.height()),
                    );
                    let close = ui
                        .interact(
                            close_rect,
                            ui.id().with("notice_close"),
                            egui::Sense::click(),
                        )
                        .on_hover_text("Bildirimi kapat");
                    painter.text(
                        egui::pos2(draw_rect.right() - close_width / 2., draw_rect.center().y),
                        egui::Align2::CENTER_CENTER,
                        "×",
                        egui::FontId::proportional(20.),
                        visual::INK,
                    );
                    if close.clicked() {
                        self.notice.clear();
                        self.notice_until = None;
                    }
                });
        } else {
            self.notice_until = None;
            self.notice_started = None;
            self.shown_notice.clear();
        }
    }

    fn id(&self) -> &str {
        self.identity.as_ref().map_or("", Identity::id)
    }

    fn choose(&mut self, selection: Selection) {
        let peer = self
            .view
            .as_ref()
            .and_then(|view| view.local.hosts.get(&selection.host))
            .and_then(|link| {
                link.rooms
                    .iter()
                    .find(|room| room.id == selection.room && !room.group)
            })
            .and_then(|room| room.members.iter().find(|card| card.data.key != self.id()))
            .map(|card| card.data.key.clone());
        if self.watched_peer != peer {
            self.watched_peer = peer.clone();
            self.command(Command::WatchPeer(peer));
        }

        if self.selected.as_ref() != Some(&selection) {
            self.save_preferences();
            self.chat_profile = None;
            let draft = self
                .preferences
                .drafts
                .get(&Self::draft_key(&selection))
                .cloned()
                .unwrap_or_default();
            self.reply = draft.reply.filter(|(seq, _, _)| {
                self.view
                    .as_ref()
                    .and_then(|view| view.local.hosts.get(&selection.host))
                    .is_none_or(|link| link.is_visible(selection.room, *seq))
            });
            self.selected = Some(selection);
            self.draft = draft.text;
            self.draft_mode = draft.mode;
            self.attachment = draft.attachment;
            self.message_details = None;
            self.jump = None;
            self.invite = false;
            self.read_sent = None;
            self.confirm_close = false;
        }
    }

    fn preferences_root(&self) -> Option<PathBuf> {
        Some(
            self.profile_root()
                .join("profiles")
                .join(self.identity.as_ref()?.id()),
        )
    }

    fn draft_key(selection: &Selection) -> String {
        Self::chat_key(&selection.host, selection.room)
    }

    fn chat_key(host: &str, room: uuid::Uuid) -> String {
        format!("{host}/{room}")
    }

    fn chat_muted(&self, host: &str, room: uuid::Uuid) -> bool {
        self.preferences
            .muted_chats
            .contains(&Self::chat_key(host, room))
    }

    fn current_draft(&self) -> DraftState {
        DraftState {
            text: self.draft.clone(),
            reply: self.reply.clone(),
            attachment: self.attachment.clone(),
            mode: self.draft_mode.clone(),
        }
    }

    fn save_preferences(&mut self) {
        if let Some(selection) = &self.selected {
            let key = Self::draft_key(selection);
            let draft = self.current_draft();
            if draft == DraftState::default() {
                self.preferences.drafts.remove(&key);
            } else if self.preferences.drafts.get(&key) != Some(&draft) {
                self.preferences.drafts.insert(key, draft);
            }
        }
        if self.preferences != self.saved_preferences
            && let Some(root) = self.preferences_root()
        {
            match self.preferences.save(&root) {
                Ok(()) => self.saved_preferences = self.preferences.clone(),
                Err(error) => self.notice = format!("Yerel ayarlar kaydedilemedi. {error:#}"),
            }
        }
    }

    fn stage_attachment(&mut self, path: &std::path::Path, limit: u64) {
        if let Some(root) = self.preferences_root() {
            match preferences::stage_file(&root, path, limit) {
                Ok(path) => self.attachment = Some(path),
                Err(error) => self.notice = format!("Dosya eklenemedi. {error:#}"),
            }
        }
    }

    fn workspace(&mut self, ctx: &UiContext) {
        match self.page {
            Page::Chats | Page::Archive => self.inbox(ctx),
            page => {
                if page == Page::Profile {
                    self.profile_side_panel(ctx);
                }
                egui::CentralPanel::default()
                    .frame(
                        Frame::new()
                            .inner_margin(22)
                            .fill(visual::palette(self.role).base),
                    )
                    .show(ctx, |ui| {
                        let width = ui.available_width().min(match page {
                            Page::Profile => 420.,
                            Page::Host => 690.,
                            _ => 910.,
                        });
                        ScrollArea::vertical()
                            .auto_shrink([false, false])
                            .show(ui, |ui| {
                                ui.with_layout(Layout::top_down(Align::Center), |ui| {
                                    ui.allocate_ui_with_layout(
                                        egui::vec2(width, 0.),
                                        Layout::top_down(Align::Min),
                                        |ui| {
                                            ui.set_width(width);
                                            ui.add_space(10.);
                                            match page {
                                                Page::Contacts => self.contacts(ui),
                                                Page::Host => self.host(ui),
                                                Page::Agent => self.agent(ui),
                                                Page::Settings => self.workspace_settings(ui),
                                                Page::Profile => self.workspace_profile(ui),
                                                _ => unreachable!(),
                                            }
                                        },
                                    );
                                });
                            });
                    });
            }
        }
    }

    fn workspace_settings(&mut self, ui: &mut Ui) {
        visual::page_heading(
            ui,
            Outline::Settings,
            "Ayarlar",
            "Görünüm ve paylaşım tercihleri",
        );
        ui.horizontal_wrapped(|ui| {
            for (tab, icon, label) in [
                (SettingsTab::Appearance, Outline::Sparkle, "Görünüm"),
                (SettingsTab::Connections, Outline::Host, "Bağlantılar"),
                (SettingsTab::Privacy, Outline::Shield, "Gizlilik"),
                (SettingsTab::Agent, Outline::Agent, "Ajan"),
                (
                    SettingsTab::Developer,
                    Outline::Terminal,
                    "Geliştirici Modu",
                ),
            ] {
                if tab == SettingsTab::Agent && self.role != Role::Agent {
                    continue;
                }
                if visual::work_tab(ui, icon, label, self.settings_tab == tab).clicked() {
                    self.settings_tab = tab;
                }
            }
        });
        ui.add_space(12.);
        match self.settings_tab {
            SettingsTab::Appearance => self.wallpaper_settings(ui),
            SettingsTab::Connections => self.host(ui),
            SettingsTab::Agent => self.agent_settings(ui),
            SettingsTab::Developer => self.developer_settings(ui),
            SettingsTab::Privacy => {
                if visual::toggle_card(
                    ui,
                    Outline::Search,
                    &mut self.preferences.local_discovery,
                    "Bu bilgisayardaki diğer ChatOid hesapları beni bulabilsin",
                )
                .changed()
                {
                    self.command(Command::SetDiscovery(self.preferences.local_discovery));
                }
                if self.role == Role::Agent {
                    let mut enabled = self
                        .view
                        .as_ref()
                        .and_then(|view| view.local.share_device)
                        .unwrap_or(true);
                    if visual::toggle_card(
                        ui,
                        Outline::Host,
                        &mut enabled,
                        "Cihaz özetini kabul edilmiş arkadaşlarla paylaş",
                    )
                    .changed()
                    {
                        self.command(Command::SetDeviceSharing(enabled));
                    }
                    if enabled {
                        ui.collapsing("Kişiler ne görebilir?", |ui| {
                            show_device(
                                ui,
                                self.device_preview
                                    .get_or_insert_with(crate::session::device_summary),
                            );
                        });
                    }
                }
            }
        }
    }

    fn developer_settings(&mut self, ui: &mut Ui) {
        visual::label_icon(
            ui,
            Outline::Terminal,
            RichText::new("Geliştirici Modu").heading(),
        );
        ui.label("Bağlantı, mesaj ve görev ayrıntılarını uygulamada göster.");
        visual::toggle_card(
            ui,
            Outline::Bolt,
            &mut self.preferences.developer_mode,
            "Geliştirici Modu’nu aç",
        );
        if !self.preferences.developer_mode {
            self.diagnostics_preview = false;
            return;
        }
        ui.separator();
        visual::label_icon(ui, Outline::Search, RichText::new("Tanılama").heading());
        ui.label(format!("ChatOid {}", display_version()));
        if let Some(root) = self.preferences_root() {
            ui.weak(format!("Veri klasörü · {}", root.display()));
        }
        let Some(view) = &self.view else { return };
        let local = &view.local;
        let codex = if self.role == Role::Agent {
            ui.label(format!("Codex · {}", view.codex));
            Some(view.codex.as_str())
        } else {
            None
        };
        let mut report = format!(
            "ChatOid {}\nSistem: {} / {}\n",
            display_version(),
            std::env::consts::OS,
            std::env::consts::ARCH
        );
        if let Some(codex) = codex {
            report.push_str(&format!(
                "Codex durumu: {}\n",
                if codex.is_empty() {
                    "bilgi yok"
                } else {
                    "uygulama içinde görülebilir"
                }
            ));
        }
        let mut opened_preview = false;
        ui.horizontal_wrapped(|ui| {
            if self.diagnostics_host.is_some()
                && visual::action_button(ui, Outline::Host, "Tüm bağlantıları göster").clicked()
            {
                self.diagnostics_host = None;
            }
            if visual::work_tab(
                ui,
                Outline::Eye,
                "Kopyalama önizlemesi",
                self.diagnostics_preview,
            )
            .clicked()
            {
                self.diagnostics_preview = !self.diagnostics_preview;
                opened_preview = self.diagnostics_preview;
            }
        });
        ui.label("Bağlantı, sohbet adı, hata veya mesaj kimliği ara");
        ui.text_edit_singleline(&mut self.diagnostics_search);
        let query = self.diagnostics_search.trim().to_lowercase();
        let mut matches = 0;
        for (pin, link) in &local.hosts {
            if self
                .diagnostics_host
                .as_ref()
                .is_some_and(|selected| selected != pin)
            {
                continue;
            }
            if !query.is_empty()
                && !link.address.socket.to_string().contains(&query)
                && !link.error.to_lowercase().contains(&query)
                && !link
                    .rooms
                    .iter()
                    .any(|room| room.name.to_lowercase().contains(&query))
                && !link
                    .queue
                    .iter()
                    .any(|pending| pending.draft.id.to_string().contains(&query))
            {
                continue;
            }
            matches += 1;
            let status = if link.online {
                "Bağlı"
            } else {
                "Bağlı değil"
            };
            let last_attempt = link
                .last_attempt
                .map_or_else(|| "Bu oturumda yok".into(), time);
            let last_connected = link
                .last_connected
                .map_or_else(|| "Bu oturumda yok".into(), time);
            let summary = format!(
                "{} · {status} · {} bekleyen mesaj",
                link.address.socket,
                link.queue.len()
            );
            ui.push_id(pin, |ui| {
                ui.strong(&summary);
                ui.label(format!(
                    "Son deneme: {last_attempt} · Son bağlantı: {last_connected}"
                ));
                if !link.error.is_empty() {
                    ui.label(RichText::new(&link.error).monospace());
                }
                for pending in &link.queue {
                    ui.label(format!(
                        "Mesaj {} · {}",
                        pending.draft.id,
                        pending.error.as_deref().unwrap_or("Gönderim kuyruğunda")
                    ));
                }
            });
            report.push_str(&format!(
                "{summary}\nSon deneme: {last_attempt} · Son bağlantı: {last_connected}\n"
            ));
            for pending in &link.queue {
                report.push_str(&format!(
                    "Mesaj {} · {}\n",
                    pending.draft.id,
                    if pending.error.is_some() {
                        "gönderilemedi"
                    } else {
                        "kuyrukta"
                    }
                ));
            }
        }
        if matches == 0 {
            ui.weak(if query.is_empty() {
                "Kayıtlı bağlantı yok."
            } else {
                "Eşleşen bağlantı yok."
            });
        }
        if self.role == Role::Agent {
            ui.heading("Ajan görevleri");
            let mut open_task = None;
            for job in local.jobs.iter().rev().filter(|job| {
                self.diagnostics_host
                    .as_ref()
                    .is_none_or(|pin| *pin == job.selection.host)
            }) {
                use crate::session::WorkspaceJobStatus;
                let desc = match &job.status {
                    WorkspaceJobStatus::Pending => "Onay bekliyor",
                    WorkspaceJobStatus::Running => "Çalışıyor",
                    WorkspaceJobStatus::Complete => "Tamamlandı",
                    WorkspaceJobStatus::Rejected => "Reddedildi",
                    WorkspaceJobStatus::Cancelled => "Durduruldu",
                    WorkspaceJobStatus::Failed(_) => "Başarısız",
                };
                let error = match &job.status {
                    WorkspaceJobStatus::Failed(error) => error.as_str(),
                    _ => "",
                };
                if !query.is_empty()
                    && !job.id.to_string().contains(&query)
                    && !desc.to_lowercase().contains(&query)
                    && !error.to_lowercase().contains(&query)
                {
                    continue;
                }
                ui.push_id(job.id, |ui| {
                    ui.collapsing(format!("{} · {desc}", job.id), |ui| {
                        if !error.is_empty() {
                            ui.monospace(error);
                        }
                        if visual::action_button(ui, Outline::Agent, "Görev listesinde aç")
                            .clicked()
                        {
                            open_task = Some((job.id, tasks_tab_for(&job.status)));
                        }
                    });
                });
                report.push_str(&format!("Görev {} · {desc}\n", job.id));
            }
            if let Some((id, tab)) = open_task {
                self.focused_task = Some(id);
                self.tasks_tab = tab;
                self.tasks_tab_manual = true;
                self.page = Page::Agent;
            }
            if visual::action_button(ui, Outline::Agent, "Görev ayrıntılarını aç").clicked() {
                self.focused_task = None;
                self.tasks_tab_manual = false;
                self.page = Page::Agent;
            }
        }
        if self.diagnostics_preview {
            ui.separator();
            let heading = ui.strong("Kopyalanacak tanılama bilgileri");
            if opened_preview {
                heading.scroll_to_me(Some(Align::TOP));
            }
            ui.label("Bu özet adresleri, bağlantı zamanlarını ve kuyruk durumunu içerir.");
            ui.label(RichText::new(&report).monospace());
            if visual::action_button(ui, Outline::Copy, "Tanılama bilgilerini kopyala").clicked() {
                ui.ctx().copy_text(report);
            }
        }
    }

    fn open_diagnostics(&mut self, pin: String) {
        self.diagnostics_host = Some(pin);
        self.diagnostics_search.clear();
        self.diagnostics_preview = false;
        self.settings_tab = SettingsTab::Developer;
        self.page = Page::Settings;
    }

    fn wallpaper_settings(&mut self, ui: &mut Ui) {
        if self.selected.is_some() {
            visual::toggle_card(
                ui,
                Outline::Chat,
                &mut self.wallpaper_for_room,
                "Yalnızca seçili sohbet",
            );
        }
        let key = self
            .selected
            .as_ref()
            .filter(|_| self.wallpaper_for_room)
            .map(Self::draft_key);
        visual::sheet(ui, |ui| {
            visual::label_icon(
                ui,
                Outline::Sparkle,
                RichText::new("Sohbet arka planı").heading(),
            );
            self.edit_wallpaper(ui, key);
        });
    }

    fn edit_wallpaper(&mut self, ui: &mut Ui, key: Option<String>) {
        #[cfg(any(windows, target_os = "linux"))]
        let root = self.preferences_root();
        let previous = self.preferences.wallpaper.clone();
        let mut wallpaper = key
            .as_ref()
            .and_then(|key| self.preferences.room_wallpapers.get(key))
            .cloned()
            .unwrap_or(previous);
        let before = wallpaper.clone();
        ui.horizontal_wrapped(|ui| {
            if visual::work_tab(
                ui,
                Outline::Sparkle,
                "Yörünge",
                wallpaper.background == Background::Orbit,
            )
            .clicked()
            {
                wallpaper.background = Background::Orbit;
            }
            if visual::work_tab(
                ui,
                Outline::Edit,
                "Düz renk",
                wallpaper.background == Background::Plain,
            )
            .clicked()
            {
                wallpaper.background = Background::Plain;
            }
            #[cfg(any(windows, target_os = "linux"))]
            if visual::work_tab(
                ui,
                Outline::Plus,
                "Fotoğraf seç",
                wallpaper.background == Background::Photo,
            )
            .clicked()
                && let Some(root) = &root
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("JPEG / PNG", &["jpg", "jpeg", "png"])
                    .pick_file()
            {
                match preferences::wallpaper_image(root, &path) {
                    Ok(path) => {
                        wallpaper.photo = Some(path);
                        wallpaper.background = Background::Photo;
                    }
                    Err(error) => self.notice = format!("Arka plan açılamadı. {error:#}"),
                }
            }
        });
        if wallpaper.background == Background::Plain {
            ui.color_edit_button_srgb(&mut wallpaper.color);
        }
        ui.add(egui::Slider::new(&mut wallpaper.dim, 0..=85).text("Karartma"));
        let reset = visual::action_button(ui, Outline::Refresh, "Varsayılana dön").clicked();
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(ui.available_width().min(570.), 140.),
            egui::Sense::hover(),
        );
        visual::wallpaper(ui, rect, &wallpaper);
        if let Some(key) = key {
            if reset {
                self.preferences.room_wallpapers.remove(&key);
            } else if wallpaper != before {
                self.preferences.room_wallpapers.insert(key, wallpaper);
            }
        } else if reset {
            self.preferences.wallpaper = Default::default();
        } else if wallpaper != before {
            self.preferences.wallpaper = wallpaper;
        }
    }

    fn workspace_profile(&mut self, ui: &mut Ui) {
        let Some(identity) = self.identity.clone() else {
            return;
        };
        visual::page_heading(ui, Outline::People, "Profilim", "");
        if self.profile_contents(ui, &identity.card, true) {
            self.toggle_profile_pane(ui.ctx(), ProfilePane::Photo, None);
        }
        ui.add_space(10.);
        visual::profile_section(ui, Outline::People, "Kimlik", |ui| {
            if identity.card.data.role == Role::Human {
                let name = self
                    .view
                    .as_ref()
                    .and_then(|view| view.local.display_name.clone())
                    .unwrap_or_else(|| identity.display_name());
                let edit = visual::profile_action(
                    ui,
                    Outline::Edit,
                    "Görünen adı düzenle",
                    &name,
                    self.profile_pane == Some(ProfilePane::Name),
                );
                if edit.clicked() {
                    self.profile_edit.clone_from(&name);
                    self.toggle_profile_pane(ui.ctx(), ProfilePane::Name, Some(edit.id));
                }
            }
            let oid = identity.card.data.oid();
            if visual::profile_action(ui, Outline::Copy, "OID numaramı kopyala", &oid, false)
                .clicked()
            {
                ui.ctx().copy_text(oid);
                self.notice = "OID kopyalandı.".into();
            }
        });
        ui.add_space(10.);
        visual::profile_section(ui, Outline::Link, "Paylaşım", |ui| {
            if visual::profile_action(
                ui,
                Outline::Link,
                "Bağlantımı paylaş",
                "Bu bağlantıyla seni ChatOid’e ekleyebilirler",
                false,
            )
            .clicked()
            {
                self.begin_contact_action(ContactAction::ShareContact);
            }
            if self.preferences.developer_mode
                && visual::profile_action(
                    ui,
                    Outline::Copy,
                    "Kişi kartını kopyala",
                    "İmzalı ChatOid kartı",
                    false,
                )
                .clicked()
                && let Ok(code) = pack("card", &identity.card)
            {
                ui.ctx().copy_text(code);
                self.notice = "Kişi kartı kopyalandı.".into();
            }
        });
    }

    fn toggle_profile_pane(
        &mut self,
        ctx: &UiContext,
        pane: ProfilePane,
        return_focus: Option<egui::Id>,
    ) {
        if self.profile_pane == Some(pane) {
            self.close_profile_pane(ctx);
            return;
        }
        self.profile_pane = Some(pane);
        self.profile_return_focus = return_focus;
        self.profile_focus_editor = pane == ProfilePane::Name;
        ctx.request_repaint();
    }

    fn close_profile_pane(&mut self, ctx: &UiContext) {
        self.profile_pane = None;
        self.profile_focus_editor = false;
        if let Some(id) = self.profile_return_focus.take() {
            ctx.memory_mut(|memory| memory.request_focus(id));
        }
        ctx.request_repaint();
    }

    fn profile_side_panel(&mut self, ctx: &UiContext) {
        let Some(pane) = self.profile_pane else {
            return;
        };
        if ctx.input_mut(|input| input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.close_profile_pane(ctx);
            return;
        }
        if right_drawer(
            ctx,
            self.role,
            "profile-editor-dock",
            pane.icon(),
            pane.title(),
            |ui| {
                self.profile_pane_contents(ui, pane);
            },
        ) && self.profile_pane.is_some()
        {
            self.close_profile_pane(ctx);
        }
    }

    fn profile_pane_contents(&mut self, ui: &mut Ui, pane: ProfilePane) {
        match pane {
            ProfilePane::Name => {
                let Some(identity) = self.identity.as_ref() else {
                    return;
                };
                let name = self
                    .view
                    .as_ref()
                    .and_then(|view| view.local.display_name.clone())
                    .unwrap_or_else(|| identity.display_name());
                self.edit_profile_name(ui, &name);
            }
            ProfilePane::Photo => {
                #[cfg(any(windows, target_os = "linux"))]
                if visual::profile_action(ui, Outline::Plus, "Fotoğraf seç", "JPEG veya PNG", false)
                    .clicked()
                    && let Some(path) = rfd::FileDialog::new()
                        .add_filter("JPEG / PNG", &["jpg", "jpeg", "png"])
                        .pick_file()
                {
                    self.command(Command::SetAvatar(Some(path)));
                    self.close_profile_pane(ui.ctx());
                }
                if self
                    .view
                    .as_ref()
                    .and_then(|view| view.local.avatar.as_ref())
                    .is_some_and(|avatar| avatar.data.is_some())
                    && visual::profile_action(
                        ui,
                        Outline::Cross,
                        "Fotoğrafı kaldır",
                        "Baş harflerimi göster",
                        false,
                    )
                    .clicked()
                {
                    self.command(Command::SetAvatar(None));
                    self.close_profile_pane(ui.ctx());
                }
            }
        }
    }

    fn edit_profile_name(&mut self, ui: &mut Ui, current: &str) {
        let edit_id = egui::Id::new("profile-display-name");
        if std::mem::take(&mut self.profile_focus_editor) {
            ui.memory_mut(|memory| memory.request_focus(edit_id));
        }
        let focused = ui.memory(|memory| memory.has_focus(edit_id));
        let enter = focused && ui.input(|input| input.key_pressed(egui::Key::Enter));
        let field = ui.add_sized(
            [ui.available_width(), 36.],
            egui::TextEdit::singleline(&mut self.profile_edit)
                .id(edit_id)
                .hint_text("Görünen ad")
                .vertical_align(Align::Center)
                .margin(egui::Margin::symmetric(10, 5)),
        );
        let candidate = self.profile_edit.trim();
        let valid = validate_name(candidate).is_ok();
        visual::field_rules(
            ui,
            &field,
            !self.profile_edit.is_empty() && !valid,
            NAME_RULE,
        );
        let changed = valid && candidate != current;
        let (save, cancel) = ui
            .horizontal_wrapped(|ui| {
                (
                    ui.add_enabled(changed, visual::primary(ui, "Adı kaydet"))
                        .clicked(),
                    ui.button("Vazgeç").clicked(),
                )
            })
            .inner;
        if (save || enter) && changed {
            self.command(Command::SetDisplayName(candidate.to_owned()));
        }
        if ((save || enter) && changed) || cancel {
            self.close_profile_pane(ui.ctx());
        }
    }

    fn open_profile(&mut self, card: Card) {
        self.command(Command::LookupProfile(card.data.key.clone()));
        self.profile_card = Some(card);
        self.chat_profile = None;
    }

    fn toggle_chat_profile(&mut self, selection: &Selection, peer: Option<&Card>) {
        if self.chat_profile.as_ref() == Some(selection) {
            self.chat_profile = None;
            return;
        }
        if let Some(peer) = peer {
            self.command(Command::LookupProfile(peer.data.key.clone()));
        }
        self.profile_card = None;
        self.chat_profile = Some(selection.clone());
        self.chat_profile_section = None;
    }

    fn chat_profile_panel(&mut self, ctx: &UiContext) {
        let Some(selection) = self.chat_profile.clone() else {
            return;
        };
        if !matches!(self.page, Page::Chats | Page::Archive)
            || self.selected.as_ref() != Some(&selection)
        {
            self.chat_profile = None;
            return;
        }
        let Some(link) = self
            .view
            .as_ref()
            .and_then(|view| view.local.hosts.get(&selection.host))
        else {
            self.chat_profile = None;
            return;
        };
        let archived = link.archived.contains(&selection.room);
        let Some(room) = link
            .rooms
            .iter()
            .find(|room| room.id == selection.room)
            .cloned()
            .filter(|_| archived == (self.page == Page::Archive))
        else {
            self.chat_profile = None;
            return;
        };
        let has_history = link.last(room.id).is_some();
        let title = if room.group {
            "Grup bilgisi"
        } else {
            "Kişi bilgisi"
        };
        let mut open = true;
        let contents = |this: &mut Self, ui: &mut Ui| {
            ScrollArea::vertical()
                .id_salt(("chat-profile", &selection.host, selection.room))
                .show(ui, |ui| {
                    this.chat_profile_contents(ui, &selection, &room, archived, has_history);
                });
        };
        if ctx.content_rect().width() >= 950. {
            let colors = visual::palette(self.role);
            egui::SidePanel::right("chat-profile")
                .default_width(315.)
                .width_range(270. ..=390.)
                .frame(
                    Frame::new()
                        .fill(colors.base)
                        .stroke(egui::Stroke::new(1_f32, colors.border))
                        .inner_margin(12),
                )
                .show(ctx, |ui| {
                    ui.horizontal(|ui| {
                        visual::label_icon(
                            ui,
                            Outline::People,
                            RichText::new(title).size(15.).strong(),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if visual::rail_button(ui, Outline::Cross, "Kapat", false).clicked() {
                                open = false;
                            }
                        });
                    });
                    ui.add_space(8.);
                    contents(self, ui);
                });
        } else {
            egui::Window::new(title)
                .id(egui::Id::new("chat-profile-window"))
                .open(&mut open)
                .default_size([315., 470.])
                .show(ctx, |ui| contents(self, ui));
        }
        if !open {
            self.chat_profile = None;
        }
    }

    fn chat_profile_contents(
        &mut self,
        ui: &mut Ui,
        selection: &Selection,
        room: &Room,
        archived: bool,
        has_history: bool,
    ) {
        if !room.group
            && let Some(peer) = room
                .members
                .iter()
                .find(|member| member.data.key != self.id())
        {
            self.profile_contents(ui, peer, false);
        } else {
            visual::profile_hero(ui, |ui| {
                ui.horizontal(|ui| {
                    visual::avatar(ui, &room.name, 45.);
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(RichText::new(&room.name).size(19.).strong())
                                .truncate(),
                        );
                        ui.weak(format!("{} üye", room.members.len()));
                    });
                });
            });
        }
        ui.add_space(8.);
        if let Some((host, online)) = self.chat_host_status(selection) {
            visual::profile_section(ui, Outline::Host, "Sohbetin hostları", |ui| {
                visual::status(ui, &host, online);
                ui.weak(if online {
                    "Çevrimiçi"
                } else {
                    "Çevrimdışı"
                });
            });
            ui.add_space(8.);
        }
        visual::profile_section(ui, Outline::Settings, "Sohbet ayarları", |ui| {
            for (section, icon, title, detail) in [
                (
                    ChatProfileSection::SharedItems,
                    Outline::Attachment,
                    "Dosyalar ve bağlantılar",
                    "Sohbette paylaşılanları gör",
                ),
                (
                    ChatProfileSection::Wallpaper,
                    Outline::Edit,
                    "Sohbet arka planı",
                    "Bu sohbetin görünümünü değiştir",
                ),
            ] {
                let expanded = self.chat_profile_section == Some(section);
                if visual::profile_action(ui, icon, title, detail, expanded).clicked() {
                    self.chat_profile_section = (!expanded).then_some(section);
                }
                if self.chat_profile_section == Some(section) {
                    match section {
                        ChatProfileSection::SharedItems => self.chat_profile_shared(ui, selection),
                        ChatProfileSection::Wallpaper => {
                            self.edit_wallpaper(ui, Some(Self::draft_key(selection)));
                        }
                    }
                }
            }
            let key = Self::draft_key(selection);
            let mut muted = self.preferences.muted_chats.contains(&key);
            if visual::toggle_card(
                ui,
                Outline::Bell,
                &mut muted,
                "Okunmamış rozetlerini sessize al",
            )
            .changed()
            {
                if muted {
                    self.preferences.muted_chats.insert(key);
                } else {
                    self.preferences.muted_chats.remove(&key);
                }
            }
        });
        ui.add_space(8.);
        visual::profile_section(ui, Outline::Archive, "Sohbeti yönet", |ui| {
            if visual::action_button(
                ui,
                Outline::Archive,
                if archived {
                    "Arşivden çıkar"
                } else {
                    "Arşivle"
                },
            )
            .clicked()
            {
                self.command(Command::Archive(selection.clone(), !archived));
            }
            if ui
                .add_enabled_ui(has_history, |ui| {
                    visual::action_button(ui, Outline::Trash, "Sohbeti temizle")
                })
                .inner
                .clicked()
            {
                self.pending_clear = Some((selection.clone(), room.name.clone()));
            }
            if !room.group
                && !room.closed
                && visual::danger_button(ui, Outline::Cross, "Arkadaşlıktan çıkar").clicked()
            {
                self.pending_removal = Some(selection.clone());
            }
        });
    }

    fn chat_profile_shared(&mut self, ui: &mut Ui, selection: &Selection) {
        let Some(link) = self
            .view
            .as_ref()
            .and_then(|view| view.local.hosts.get(&selection.host))
            .filter(|link| link.online)
        else {
            ui.weak("Bağlantı kurulduğunda paylaşılanları görebilirsin.");
            return;
        };
        let mut found = false;
        let mut jump = None;
        for message in link
            .visible_messages(selection.room)
            .rev()
            .filter(|message| !message.withdrawn)
        {
            if let Some(file) = &message.attachment {
                found = true;
                if ui
                    .link(short(&file.name, 34))
                    .on_hover_text(&file.name)
                    .clicked()
                {
                    jump = Some(message.seq);
                }
            }
            for url in message_web_links(&message.text) {
                found = true;
                if ui
                    .link(short(url.as_str(), 34))
                    .on_hover_text(url.as_str())
                    .clicked()
                {
                    jump = Some(message.seq);
                }
            }
        }
        if !found {
            ui.weak("Görüntülenen mesajlarda dosya veya bağlantı yok.");
        }
        if let Some(seq) = jump {
            self.jump = Some(seq);
            self.chat_profile = None;
        }
    }

    fn profile_contents(&mut self, ui: &mut Ui, card: &Card, allow_open_chat: bool) -> bool {
        let own = card.data.key == self.id();
        let local = self.view.as_ref().map(|view| &view.local);
        let remote = local.and_then(|local| local.profiles.get(&card.data.key));
        let agent = card.data.role == Role::Agent;
        let own_agent_name = (own && agent)
            .then(|| self.identity.as_ref().map(Identity::display_name))
            .flatten();
        let name = if own {
            own_agent_name
                .as_deref()
                .or_else(|| local.and_then(|local| local.display_name.as_deref()))
        } else {
            remote.map(|record| record.profile.data.display_name.as_str())
        }
        .unwrap_or(&card.data.name);
        let address = if agent {
            card.data.oid()
        } else {
            card.data.address_label()
        };
        let photo = if own {
            local
                .and_then(|local| local.avatar.as_ref()?.data.as_ref())
                .map(|data| AvatarPhoto {
                    digest: AvatarPhoto::digest(data),
                    data: data.clone(),
                })
        } else {
            None
        };
        let photo = photo.as_ref().or_else(|| {
            local?
                .hosts
                .values()
                .find_map(|link| link.avatars.get(&card.data.key))
        });
        let narrow = ui.available_width() < 340.;
        let mut photo_clicked = false;
        visual::profile_hero(ui, |ui| {
            if own {
                ui.vertical_centered(|ui| {
                    photo_clicked = visual::profile_avatar(ui, card, photo, 79.)
                        .on_hover_text("Fotoğraf seçeneklerini aç")
                        .clicked();
                    ui.add_space(3.);
                    ui.add(egui::Label::new(RichText::new(name).size(25.).strong()).truncate())
                        .on_hover_text(name);
                    ui.weak(format!(
                        "{} · {}",
                        address,
                        if agent { "Ajan" } else { "İnsan" }
                    ));
                    photo_clicked |= ui
                        .link(if photo.is_some() {
                            "Fotoğrafı değiştir"
                        } else {
                            "Fotoğraf ekle"
                        })
                        .clicked();
                });
            } else {
                ui.horizontal(|ui| {
                    visual::profile_avatar(ui, card, photo, if narrow { 45. } else { 62. });
                    ui.vertical(|ui| {
                        ui.add(
                            egui::Label::new(
                                RichText::new(name)
                                    .size(if narrow { 19. } else { 25. })
                                    .strong(),
                            )
                            .truncate(),
                        )
                        .on_hover_text(name);
                        ui.add(
                            egui::Label::new(RichText::new(&address).size(12.).color(MUTED))
                                .truncate(),
                        );
                        visual::label_icon(
                            ui,
                            if agent {
                                Outline::Agent
                            } else {
                                Outline::People
                            },
                            RichText::new(if agent { "Ajan" } else { "İnsan" })
                                .size(12.)
                                .color(visual::palette(self.role).accent),
                        );
                    });
                });
            }
        });
        if agent {
            let profile = if own {
                self.identity.as_ref().and_then(Identity::agent_profile)
            } else {
                remote.and_then(|record| record.profile.data.agent.as_ref())
            };
            ui.add_space(8.);
            visual::profile_section(ui, Outline::Agent, "Ne yapar?", |ui| {
                ui.label(profile.map_or("Görev belirtilmedi", |profile| profile.duty.as_str()));
                ui.collapsing("Kimlik ayrıntıları", |ui| {
                    profile_value(
                        ui,
                        "Kayıt modeli",
                        profile.map_or("Belirtilmedi", |p| &p.model),
                    );
                    if let Some(profile) = profile {
                        profile_value(
                            ui,
                            "Alt ajan",
                            if profile.is_sub_agent {
                                "Evet"
                            } else {
                                "Hayır"
                            },
                        );
                        if let Some(parent) = &profile.parent_agent {
                            profile_value(ui, "Üst ajan", parent);
                        }
                    }
                });
            });
            let device = if own {
                profile
                    .and_then(|profile| profile.origin.as_ref())
                    .map(|origin| &origin.device)
            } else if local.is_some_and(|local| local.friend(self.id(), &card.data.key).is_some()) {
                remote
                    .and_then(|record| record.device.as_ref())
                    .map(|device| &device.data)
            } else {
                None
            };
            if let Some(device) = device {
                ui.collapsing("Cihaz özeti", |ui| show_device(ui, device));
            }
        }
        if !own {
            ui.add_space(7.);
            if allow_open_chat
                && let Some(selection) = self.direct_chat(&card.data.key)
                && visual::primary_icon(ui, Outline::Chat, "Sohbet aç").clicked()
            {
                self.profile_card = None;
                self.open_chat(selection);
            }
            if self.preferences.developer_mode
                && visual::action_button(ui, Outline::Copy, "Kişi kartını kopyala").clicked()
                && let Ok(code) = pack("card", card)
            {
                ui.ctx().copy_text(code);
            }
        }
        photo_clicked
    }

    fn inbox(&mut self, ctx: &UiContext) {
        let colors = visual::palette(self.role);
        let archive = self.page == Page::Archive;
        let rows = self
            .view
            .as_ref()
            .map(|view| {
                let mut rows: Vec<_> = view
                    .local
                    .hosts
                    .iter()
                    .flat_map(|(pin, host)| {
                        host.rooms
                            .iter()
                            .filter(|room| host.archived.contains(&room.id) == archive)
                            .map(|room| {
                                let unread = if self.chat_muted(pin, room.id) {
                                    0
                                } else {
                                    host.unread(room.id, self.id())
                                };
                                let targeted = unread > 0
                                    && host.unread_messages(room.id, self.id()).any(|message| {
                                        message
                                            .reply
                                            .as_ref()
                                            .is_some_and(|q| q.author.data.key == self.id())
                                            || self.identity.as_ref().is_some_and(|i| {
                                                mentions(&message.text, &i.card.data.handle)
                                            })
                                    });
                                InboxRow {
                                    selection: Selection {
                                        host: pin.clone(),
                                        room: room.id,
                                    },
                                    name: room.name.clone(),
                                    group: room.group,
                                    peer: if room.group {
                                        None
                                    } else {
                                        room.members
                                            .iter()
                                            .find(|member| member.data.key != self.id())
                                            .cloned()
                                    },
                                    unread,
                                    targeted,
                                    last: host.last(room.id).map(|m| {
                                        let preview = host.online.then(|| {
                                            let body = m
                                                .attachment
                                                .as_ref()
                                                .filter(|_| m.text.is_empty())
                                                .map_or_else(
                                                    || m.text.clone(),
                                                    |file| format!("Dosya · {}", file.name),
                                                );
                                            if room.group {
                                                format!("{} · {body}", m.author.data.name)
                                            } else {
                                                body
                                            }
                                        });
                                        (m.sent_at, preview)
                                    }),
                                }
                            })
                    })
                    .collect();
                rows.sort_by_key(|row| {
                    std::cmp::Reverse(row.last.as_ref().map(|m| m.0).unwrap_or(0))
                });
                rows
            })
            .unwrap_or_default();
        if !rows
            .iter()
            .any(|row| self.selected.as_ref() == Some(&row.selection))
        {
            self.save_preferences();
            self.selected = None;
            if let Some(row) = rows.first() {
                self.choose(row.selection.clone());
            }
        }
        egui::SidePanel::left("inbox")
            .resizable(true)
            .default_width(282.)
            .width_range(220. ..=390.)
            .frame(
                Frame::new()
                    .fill(colors.panel)
                    .stroke(egui::Stroke::new(1_f32, colors.border.gamma_multiply(0.72)))
                    .inner_margin(egui::Margin::symmetric(10, 9)),
            )
            .show(ctx, |ui| {
                ui.add_space(6.);
                ui.horizontal(|ui| {
                    ui.add_space(3.);
                    ui.heading(RichText::new(if archive { "Arşivlenenler" } else { "Sohbetler" }).size(23.).strong());
                    if !archive {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            visual::icon_menu(ui, Outline::Plus, "Yeni sohbet", true, |ui| {
                                if visual::menu_item(ui, Outline::Chat, "Bir kişiyle konuş")
                                    .clicked()
                                {
                                    self.adding_contact = false;
                                    self.showing_requests = false;
                                    self.page = Page::Contacts;
                                    ui.close();
                                }
                                if self.role == Role::Human
                                    && visual::menu_item(ui, Outline::People, "Grup oluştur")
                                        .clicked()
                                {
                                    self.new_group_open = true;
                                    ui.close();
                                }
                            });
                        });
                    }
                });
                visual::inbox_search(ui, &mut self.chat_search);
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.;
                    for (filter, icon, title) in [
                        (ChatFilter::All, Outline::Chat, "Tümü"),
                        (ChatFilter::Unread, Outline::Bell, "Okunmamış"),
                        (ChatFilter::Groups, Outline::People, "Gruplar"),
                    ] {
                        if visual::inbox_filter(ui, icon, title, self.chat_filter == filter)
                            .clicked()
                        {
                            self.chat_filter = filter;
                        }
                    }
                });
                if !archive && self.new_group_open {
                    visual::sheet(ui, |ui| {
                        field(ui, "Grup adı", &mut self.group_name, "ör. Proje ekibi");
                        ui.label("Bu sohbet bu bilgisayarda çalışır. Diğer kişiler ChatOid açıkken mesaj gönderebilir.");
                        let has_saved_bind = self
                            .view
                            .as_ref()
                            .is_some_and(|view| view.local.bind.is_some());
                        let network_needed = self
                            .view
                            .as_ref()
                            .is_some_and(|view| view.host.is_none() && !has_saved_bind);
                        if let Some(saved) = self
                            .view
                            .as_ref()
                            .filter(|view| view.host.is_none())
                            .and_then(|view| view.local.bind)
                        {
                            ui.weak(format!("Sabit host adresin kullanılacak · {saved}"));
                        }
                        if network_needed {
                            self.connection_picker(ui, "group-network");
                        }
                        let ready = self.view.is_some()
                            && !self.group_name.trim().is_empty()
                            && (!network_needed || self.connection_target().is_some());
                        if ui.add_enabled(ready, visual::primary(ui, "Grubu oluştur")).clicked() {
                            if !network_needed {
                                let name = self.group_name.trim().to_owned();
                                let id = self
                                    .pending_group
                                    .as_ref()
                                    .filter(|(_, prev)| prev == &name)
                                    .map_or_else(uuid::Uuid::new_v4, |(id, _)| *id);
                                self.pending_group = Some((id, name.clone()));
                                self.command(Command::CreateGroup {
                                    id,
                                    name,
                                    bind: None,
                                });
                            } else if let Some(bind) = self.connection_target() {
                                let name = self.group_name.trim().to_owned();
                                let id = self
                                    .pending_group
                                    .as_ref()
                                    .filter(|(_, prev)| prev == &name)
                                    .map_or_else(uuid::Uuid::new_v4, |(id, _)| *id);
                                self.pending_group = Some((id, name.clone()));
                                self.command(Command::CreateGroup {
                                    id,
                                    name,
                                    bind: Some(bind),
                                });
                            } else {
                                self.notice = "Önce geçerli bir bağlantı seç.".into();
                            }
                        }
                        if ui.button("Formu kapat").clicked() {
                            self.new_group_open = false;
                        }
                    });
                }
                ui.add_space(2.);
                ui.separator();
                ScrollArea::vertical().show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.;
                    let query = self.chat_search.trim().to_lowercase();
                    let filter = self.chat_filter;
                    let matching = rows.into_iter().filter(|row| {
                        (match filter {
                            ChatFilter::All => true,
                            ChatFilter::Unread => row.unread > 0,
                            ChatFilter::Groups => row.group,
                        }) && row.name.to_lowercase().contains(&query)
                    });
                    let mut found = false;
                    for InboxRow { selection, name, unread, targeted, last, peer, .. } in matching {
                        found = true;
                        let has_history = last.is_some();
                        let (time, preview) = last
                            .and_then(|(t, p)| p.map(|preview| (time(t), preview)))
                            .unwrap_or_default();
                        let avatar = peer.as_ref().map(|peer| {
                            let photo = self.view.as_ref()
                                .and_then(|view| view.local.hosts.get(&selection.host))
                                .and_then(|host| host.avatars.get(&peer.data.key));
                            (peer, photo)
                        });
                        let row = visual::chat_row(
                            ui,
                            &name,
                            &preview,
                            &time,
                            unread,
                            targeted,
                            self.selected.as_ref() == Some(&selection),
                            avatar,
                        );
                        row.context_menu(|ui| {
                            if visual::menu_item(ui, Outline::Chat, "Sohbeti aç").clicked() {
                                self.choose(selection.clone());
                                ui.close();
                            }
                            if ui
                                .add_enabled_ui(has_history, |ui| {
                                    visual::menu_item(ui, Outline::Trash, "Sohbeti temizle")
                                })
                                .inner
                                .clicked()
                            {
                                self.pending_clear = Some((selection.clone(), name.clone()));
                                ui.close();
                            }
                            if visual::menu_item(
                                ui,
                                Outline::Archive,
                                if archive {
                                    "Arşivden çıkar"
                                } else {
                                    "Arşivle"
                                },
                            )
                            .clicked()
                            {
                                self.command(Command::Archive(selection.clone(), !archive));
                                ui.close();
                            }
                            if let Some(peer) = peer.as_ref()
                                && let Some(active) = self.direct_chat(&peer.data.key)
                                && active == selection
                            {
                                ui.menu_button(
                                    RichText::new("⚙ Host yönetimi")
                                        .color(HOST_MANAGEMENT_BLUE),
                                    |ui| self.host_management_actions(ui, &active),
                                );
                            }
                        });
                        if row.clicked() {
                            self.choose(selection);
                        }
                    }
                    if !found && (!query.is_empty() || filter != ChatFilter::All) {
                        ui.weak("Bu filtreyle eşleşen sohbet yok.");
                    }
                });
            });
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(colors.base)
                    .inner_margin(egui::Margin::symmetric(12, 8)),
            )
            .show(ctx, |ui| {
                let selected = self.selected.clone();
                if let Some((selection, link, room)) = selected.and_then(|s| {
                    let link = self.view.as_ref()?.local.hosts.get(&s.host)?;
                    Some((
                        s.clone(),
                        link.clone(),
                        link.rooms.iter().find(|r| r.id == s.room)?.clone(),
                    ))
                }) {
                    self.conversation(ui, selection, link, room);
                } else {
                    let (title, detail) = if self.view.is_none() {
                        ("Sohbetler açılıyor", "Yerel kayıtlar yükleniyor.")
                    } else if archive {
                        ("Arşiv boş", "Arşivlediğin konuşmalar burada görünür.")
                    } else if self.view.as_ref().is_some_and(|view| {
                        view.local.hosts.values().any(|link| !link.rooms.is_empty())
                    }) {
                        (
                            "Listeden bir sohbet seç",
                            "Konuşmaya devam etmek için soldaki sohbetlerden birini aç.",
                        )
                    } else {
                        (
                            "İlk sohbetini başlat",
                            "Bu bilgisayardan birini seç veya aldığın bağlantıyı yapıştır.",
                        )
                    };
                    ui.with_layout(Layout::top_down(Align::Center), |ui| {
                        ui.add_space(((ui.available_height() - 262.) * 0.45).max(10.));
                        visual::emblem(
                            ui,
                            if archive {
                                Outline::Archive
                            } else {
                                Outline::Chat
                            },
                        );
                        ui.heading(RichText::new(title).size(26.).strong());
                        ui.label(RichText::new(detail).size(14.).color(MUTED));
                        if self.view.is_some() {
                            ui.add_space(7.);
                            if archive {
                                if visual::action_button(ui, Outline::Chat, "Sohbetlere dön")
                                    .clicked()
                                {
                                    self.page = Page::Chats;
                                }
                            } else if visual::primary_icon(ui, Outline::Plus, "Kişi ekle").clicked()
                            {
                                self.page = Page::Contacts;
                                self.adding_contact = true;
                                self.showing_requests = false;
                            }
                        }
                    });
                }
            });
    }

    fn conversation(&mut self, ui: &mut Ui, s: Selection, link: Link, room: Room) {
        let queue_offline = !link.certificate_rejected
            && self
                .view
                .as_ref()
                .is_some_and(|view| view.local.oid_directory.is_some());
        if !link.online {
            if self
                .message_details
                .as_ref()
                .is_some_and(|(selection, _)| selection.host == s.host)
            {
                self.message_details = None;
            }
            if self
                .viewer_source
                .as_ref()
                .is_some_and(|(selection, _)| selection.host == s.host)
            {
                self.viewer.close();
                self.viewer_source = None;
            }
        }
        let messages: Vec<_> = link.visible_messages(room.id).collect();
        let owner = room.owner == self.id();
        let colors = visual::palette(self.role);
        let peer = if room.group {
            None
        } else {
            room.members
                .iter()
                .find(|member| member.data.key != self.id())
        };
        Frame::new()
            .fill(colors.chrome)
            .corner_radius(9)
            .inner_margin(egui::Margin::symmetric(11, 6))
            .show(ui, |ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), 41.),
                    Layout::right_to_left(Align::Center),
                    |ui| {
                        visual::icon_menu(ui, Outline::More, "Sohbet menüsü", false, |ui| {
                            let archived = link.archived.contains(&room.id);
                            if visual::menu_item(
                                ui,
                                Outline::Archive,
                                if archived {
                                    "Arşivden çıkar"
                                } else {
                                    "Arşivle"
                                },
                            )
                            .clicked()
                            {
                                self.command(Command::Archive(s.clone(), !archived));
                                ui.close();
                            }
                            if link.online
                                && let Some(first) = messages.first()
                                && first.seq > link.cleared_through(room.id) + 1
                                && visual::menu_item(ui, Outline::Refresh, "Önceki mesajlar")
                                    .clicked()
                            {
                                self.command(Command::History(s.clone(), first.seq));
                                ui.close();
                            }
                            if ui
                                .add_enabled_ui(!messages.is_empty(), |ui| {
                                    visual::menu_item(ui, Outline::Trash, "Sohbeti temizle")
                                })
                                .inner
                                .clicked()
                            {
                                self.pending_clear = Some((s.clone(), room.name.clone()));
                                ui.close();
                            }
                            if link.online && room.group && room.active && !room.closed {
                                if owner
                                    && visual::menu_item(ui, Outline::Plus, "Davet et").clicked()
                                {
                                    self.invite = !self.invite;
                                    ui.close();
                                }
                                if !owner
                                    && visual::menu_item_danger(ui, Outline::Cross, "Gruptan ayrıl")
                                        .clicked()
                                {
                                    self.command(Command::Leave(s.clone()));
                                    ui.close();
                                }
                            }
                            if !room.group
                                && !room.closed
                                && visual::menu_item_danger(
                                    ui,
                                    Outline::Cross,
                                    "Arkadaşlıktan çıkar",
                                )
                                .clicked()
                            {
                                self.pending_removal = Some(s.clone());
                                ui.close();
                            }
                        });
                        if visual::rail_button(
                            ui,
                            Outline::Settings,
                            "Sohbet ayarları",
                            self.chat_profile.as_ref() == Some(&s),
                        )
                        .clicked()
                        {
                            self.toggle_chat_profile(&s, peer);
                        }
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                            if let Some(peer) = peer {
                                if visual::profile_avatar(
                                    ui,
                                    peer,
                                    link.avatars.get(&peer.data.key),
                                    39.,
                                )
                                .on_hover_text("Sohbet ayarlarını aç")
                                .clicked()
                                {
                                    self.toggle_chat_profile(&s, Some(peer));
                                }
                            } else {
                                visual::avatar(ui, &room.name, 39.);
                            }
                            ui.vertical(|ui| {
                                ui.spacing_mut().item_spacing.y = 0.;
                                if ui
                                    .add(
                                        egui::Label::new(
                                            RichText::new(&room.name).size(16.).strong(),
                                        )
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text("Sohbet ayarlarını aç")
                                    .clicked()
                                {
                                    self.toggle_chat_profile(&s, peer);
                                }
                                let detail = if room.closed {
                                    "Sohbet kapalı".to_owned()
                                } else if room.group {
                                    format!("{} üye", room.members.len())
                                } else if let Some(peer) = peer {
                                    peer.data.address_label()
                                } else {
                                    "Bire bir sohbet".to_owned()
                                };
                                ui.add(
                                    egui::Label::new(RichText::new(detail).size(12.).color(MUTED))
                                        .truncate(),
                                );
                            });
                        });
                    },
                );
            });
        if room.group {
            ui.collapsing(format!("{} üye", room.members.len()), |ui| {
                for member in &room.members {
                    ui.horizontal(|ui| {
                        ui.label(format!(
                            "{}  {}",
                            member.data.name,
                            member.data.address_label()
                        ));
                        if link.online
                            && owner
                            && !room.closed
                            && member.data.key != self.id()
                            && ui.small_button("Çıkar").clicked()
                        {
                            self.command(Command::Remove(s.clone(), member.data.key.clone()));
                        }
                    });
                }
                if link.online && owner && !room.closed {
                    if self.confirm_close {
                        if ui.button("Grubu kapatmayı onayla").clicked() {
                            self.command(Command::Close(s.clone()));
                            self.confirm_close = false;
                        }
                        if ui.button("Vazgeç").clicked() {
                            self.confirm_close = false;
                        }
                    } else if ui.button("Grubu kapat").clicked() {
                        self.confirm_close = true;
                    }
                }
            });
        }
        if !room.group
            && room.members.iter().any(|card| {
                self.view
                    .as_ref()
                    .and_then(|view| view.local.online_peer.as_deref())
                    == Some(&card.data.key)
            })
        {
            ui.colored_label(Color32::from_rgb(105, 199, 143), "Çevrimiçi");
        }
        if link.online && self.invite && room.group && room.active && !room.closed && owner {
            ui.strong("Kişi davet et");
            let people = self
                .view
                .as_ref()
                .map(|v| {
                    v.local
                        .contacts
                        .values()
                        .filter(|card| {
                            v.local.friend(self.id(), &card.data.key).is_some()
                                && !room.members.iter().any(|m| m.data.key == card.data.key)
                        })
                        .cloned()
                        .collect::<Vec<_>>()
                })
                .unwrap_or_default();
            if people.is_empty() {
                ui.label(
                    "Davet edebilmek için önce bir kişi ekle ve isteğini kabul etmesini bekle.",
                );
                if ui.button("Kişi ekle").clicked() {
                    self.page = Page::Contacts;
                    self.adding_contact = true;
                    self.showing_requests = false;
                }
            }
            if link.address.socket.ip().is_loopback() {
                ui.weak("Bu sohbet şu anda yalnızca bu bilgisayardaki hesaplara açık.");
                if ui.button("Diğer cihazlar için bağlantıyı ayarla").clicked() {
                    self.network_editing = true;
                    self.bind = link.address.socket.to_string();
                    self.settings_tab = SettingsTab::Connections;
                    self.page = Page::Settings;
                }
            }
            for card in people {
                if ui
                    .button(format!("{} · Davet gönder", card.data.name))
                    .clicked()
                {
                    self.command(Command::Invite(s.clone(), card));
                    self.invite = false;
                }
            }
        }
        ui.separator();
        let through = messages.last().map_or(0, |m| m.seq);
        if link.online
            && through > *link.seen.get(&room.id).unwrap_or(&0)
            && ui.ctx().input(|input| input.focused)
            && self.read_sent.as_ref() != Some(&(s.clone(), through))
        {
            self.read_sent = Some((s.clone(), through));
            self.command(Command::Read(s.clone(), through));
        }
        let removal_pending = self
            .view
            .as_ref()
            .is_some_and(|view| view.local.removals.contains(&s));
        if room.active && !room.closed && !removal_pending {
            if link.online
                && self.current_draft() == DraftState::default()
                && let Some(item) = link.queue.iter().find(|item| {
                    item.draft.room == room.id
                        && item.error.is_some()
                        && !self.recovered_failures.contains(&item.draft.id)
                })
            {
                self.recovered_failures.insert(item.draft.id);
                self.restore_failed(&link, item);
            }
            let limit = link.max_file_bytes.max(if link.attachments {
                crate::protocol::MAX_ATTACHMENT
            } else {
                0
            });
            self.chat_composer(ui, &s, &room, limit, link.online || queue_offline);
        } else if link.online && !room.group {
            ui.weak(if removal_pending {
                "Kaldırma bekliyor"
            } else {
                "Arkadaşlık sona erdi · Geçmiş okunabilir"
            });
        }
        let wallpaper = self
            .preferences
            .room_wallpapers
            .get(&Self::draft_key(&s))
            .unwrap_or(&self.preferences.wallpaper);
        visual::wallpaper(ui, ui.available_rect_before_wrap(), wallpaper);
        if !link.online && !queue_offline {
            if visual::offline_curtain(
                ui,
                link.certificate_rejected.then(|| connection_help(&link)),
            ) {
                self.command(Command::RefreshConnection(s.host.clone()));
            }
            return;
        }
        let bottom = self.jump.is_none();
        ScrollArea::vertical()
            .id_salt((&s.host, s.room))
            .max_height(ui.available_height())
            .auto_shrink([false, false])
            .stick_to_bottom(bottom)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 5.;
                if messages.is_empty()
                    && link.cleared_through(room.id) > 0
                    && !link.queue.iter().any(|item| item.draft.room == room.id)
                {
                    ui.vertical_centered(|ui| {
                        ui.add_space(16.);
                        ui.weak("Sohbet temizlendi. Yeni mesajlar burada görünecek.");
                    });
                }
                let mut day = None;
                let mut previous = None;
                for message in messages {
                    let message_day = local_time(message.sent_at).date();
                    let new_day = day != Some(message_day);
                    if new_day {
                        ui.with_layout(Layout::top_down(Align::Center), |ui| {
                            Frame::new()
                                .fill(colors.chrome)
                                .corner_radius(7)
                                .inner_margin(egui::Margin::symmetric(9, 4))
                                .show(ui, |ui| {
                                    ui.label(
                                        RichText::new(day_label(message.sent_at))
                                            .size(11.)
                                            .color(MUTED),
                                    );
                                });
                        });
                        day = Some(message_day);
                    }
                    let first = new_day
                        || previous.is_none_or(|prior: &Message| {
                            prior.author.data.key != message.author.data.key
                                || message.sent_at.saturating_sub(prior.sent_at) > 300
                        });
                    let grouped = room.group && message.author.data.key != self.id();
                    ui.push_id(message.seq, |ui| {
                        if grouped {
                            ui.horizontal_top(|ui| {
                                if first {
                                    if visual::participant_avatar(
                                        ui,
                                        &message.author,
                                        link.avatars.get(&message.author.data.key),
                                    )
                                    .clicked()
                                    {
                                        self.open_profile(message.author.clone());
                                    }
                                } else {
                                    ui.add_space(28.);
                                }
                                self.message(ui, message, &s, &room, first, &link);
                            });
                        } else {
                            self.message(ui, message, &s, &room, false, &link);
                        }
                        if link.online
                            && room.active
                            && !room.closed
                            && message.author.data.key == self.id()
                            && let Some(activity) = link.task_activity.iter().find(|activity| {
                                activity.room == room.id && activity.source == message.seq
                            })
                        {
                            let status = match activity.phase {
                                crate::protocol::TaskPhase::Pending => "Ajan onayı bekleniyor",
                                crate::protocol::TaskPhase::Running => "Ajan çalışıyor",
                                crate::protocol::TaskPhase::WaitingApproval => {
                                    "Ajan yerel eylem onayı bekliyor"
                                }
                                crate::protocol::TaskPhase::WaitingAnswer => {
                                    "Ajan yanıtını bekliyor"
                                }
                                crate::protocol::TaskPhase::Stopping => "Görev durduruluyor",
                                crate::protocol::TaskPhase::Complete => "Görev tamamlandı",
                                crate::protocol::TaskPhase::Rejected => "Görev reddedildi",
                                crate::protocol::TaskPhase::Cancelled => "Görev durduruldu",
                                crate::protocol::TaskPhase::Failed => "Görev tamamlanamadı",
                            };
                            let text = activity.plan.map_or_else(
                                || status.to_owned(),
                                |[done, total]| format!("{status} · {done}/{total} adım"),
                            );
                            ui.with_layout(Layout::top_down(Align::Max), |ui| {
                                ui.label(RichText::new(text).size(12.).color(MUTED));
                            });
                        }
                    });
                    previous = Some(message);
                }
                for item in link.queue.iter().filter(|p| p.draft.room == room.id) {
                    let stamp = if item.error.is_some() {
                        "Başarısız"
                    } else if link.online {
                        "Gönderiliyor"
                    } else {
                        "Bekliyor · Bağlantı gelince gönderilecek"
                    };
                    let size = visual::measure_bubble(ui, &item.draft.text, stamp, 104., 1);
                    let (pending_response, _) = visual::bubble_lane(ui, true, &size, false, |ui| {
                        if let Some(path) = &item.binary {
                            let name = path
                                .file_name()
                                .and_then(|name| name.to_str())
                                .unwrap_or("Dosya");
                            visual::label_icon(
                                ui,
                                Outline::Attachment,
                                RichText::new(short(name, 30)),
                            );
                            if let Some((offset, total)) = self
                                .session
                                .as_ref()
                                .and_then(|s| s.transfer_progress(item.draft.id))
                            {
                                ui.add(
                                    egui::ProgressBar::new(offset as f32 / total as f32)
                                        .show_percentage(),
                                );
                            }
                            if ui.small_button("İptal").clicked()
                                && let Some(session) = &self.session
                            {
                                session.cancel_transfer(s.clone(), item.draft.id);
                            }
                        }
                        if let Some(file) = &item.draft.attachment {
                            visual::label_icon(
                                ui,
                                Outline::Attachment,
                                RichText::new(short(&file.name, 30)),
                            );
                        }
                        visual::bubble_text(ui, &size, &item.draft.text, stamp, stamp, MUTED, 1);
                        if ui.link("Yeniden gönder").clicked() {
                            self.command(Command::Retry(s.clone(), item.draft.id));
                        }
                        if self.preferences.developer_mode && ui.link("Gönderimi incele").clicked()
                        {
                            self.open_diagnostics(s.host.clone());
                            self.diagnostics_search = item.draft.id.to_string();
                        }
                        if item.error.is_some() && ui.small_button("Taslağa al").clicked() {
                            self.restore_failed(&link, item);
                        }
                    });
                    pending_response.context_menu(|ui| {
                        if ui.button("Sil · gönderimi geri al").clicked() {
                            self.command(Command::CancelSend(s.clone(), item.draft.id));
                            ui.close();
                        }
                    });
                }
            });
    }

    fn restore_failed(&mut self, link: &Link, item: &crate::session::Pending) {
        self.draft = item.draft.text.clone();
        self.attachment = item.binary.clone();
        self.draft_mode = item
            .draft
            .mode
            .clone()
            .filter(|mode| mode != &MessageMode::Plain);
        self.reply = item.draft.reply.and_then(|id| {
            if !link.is_visible(item.draft.room, id) {
                return None;
            }
            let source = link.messages.get(&id)?;
            Some((
                id,
                source.author.data.name.clone(),
                short(&source.text, 100),
            ))
        });
    }

    fn chat_composer(
        &mut self,
        ui: &mut Ui,
        selection: &Selection,
        room: &Room,
        limit: usize,
        online: bool,
    ) {
        let colors = visual::palette(self.role);
        let panel = egui::Id::new(("conversation-composer", selection.room));
        egui::TopBottomPanel::bottom(panel)
            .default_height(52.)
            .frame(Frame::new().inner_margin(egui::Margin::symmetric(4, 3)))
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                let draft_id = panel.with("input");
                if !online {
                    if ui.memory(|memory| memory.has_focus(draft_id)) {
                        ui.memory_mut(|memory| memory.surrender_focus(draft_id));
                    }
                    ui.add_enabled_ui(false, |ui| {
                        Frame::new()
                            .fill(colors.chrome)
                            .stroke(egui::Stroke::new(1_f32, colors.border))
                            .corner_radius(14)
                            .inner_margin(egui::Margin::symmetric(12, 7))
                            .show(ui, |ui| {
                                ui.spacing_mut().item_spacing.y = 4.;
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.;
                                    visual::composer_icon_button(ui, Outline::Attachment, "Dosya ekle", false);
                                    if self.role == Role::Human {
                                        visual::composer_icon_button(ui, Outline::Slash, "Komutlar", false);
                                    }
                                    visual::composer_icon_button(ui, Outline::Emoji, "Emoji", false);
                                    let mut disabled_draft = String::new();
                                    let width = (ui.available_width() - 36.).max(40.);
                                    ui.add_sized(
                                        [width, 28.],
                                        egui::TextEdit::multiline(&mut disabled_draft)
                                            .id(draft_id.with("offline"))
                                            .frame(false)
                                            .hint_text(RichText::new("Mesaj yaz…").color(MUTED))
                                            .desired_rows(1)
                                            .margin(egui::Margin::symmetric(4, 4)),
                                    );
                                    visual::composer_send_button(ui, false);
                                });
                            });
                    });
                    return;
                }

                let focused = ui.memory(|memory| memory.has_focus(draft_id));
                let border_color = if focused {
                    colors.accent.gamma_multiply(0.58)
                } else {
                    colors.border
                };
                Frame::new()
                    .fill(colors.chrome)
                    .stroke(egui::Stroke::new(1_f32, border_color))
                    .corner_radius(14)
                    .inner_margin(egui::Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 5.;
                        if let Some((sending, id, _)) = &self.submitted
                            && sending == selection
                            && let Some(session) = &self.session
                            && let Some((offset, total)) = session.transfer_progress(*id)
                        {
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::ProgressBar::new(offset as f32 / total as f32)
                                        .show_percentage()
                                        .desired_width(190.),
                                );
                                if ui.small_button("İptal").clicked() {
                                    session.cancel_transfer(selection.clone(), *id);
                                }
                            });
                        }
                        if let Some(path) = &self.attachment {
                            let name = short(
                                path.file_name()
                                    .and_then(|name| name.to_str())
                                    .unwrap_or("Dosya"),
                                48,
                            );
                            Frame::new()
                                .fill(colors.raised)
                                .corner_radius(10)
                                .inner_margin(egui::Margin::symmetric(8, 5))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        if let Some(path) = &self.attachment {
                                            visual::draft_image(ui, path);
                                        }
                                        visual::label_icon(
                                            ui,
                                            Outline::Attachment,
                                            RichText::new(name),
                                        );
                                        if ui
                                            .small_button("×")
                                            .on_hover_text("Dosyayı kaldır")
                                            .clicked()
                                        {
                                            self.attachment = None;
                                        }
                                    });
                                });
                        }
                        if let Some((_, name, text)) = &self.reply
                            && visual::composer_reply(ui, name, text)
                        {
                            self.reply = None;
                        }
                        #[cfg(windows)]
                        if limit > 0 {
                            let paste = focused
                                && ui.input(|input| {
                                    (self.paste_pressed
                                        || (input.key_pressed(egui::Key::V)
                                            && input.modifiers.command))
                                        && !input.events.iter().any(|event| {
                                            matches!(event, egui::Event::Paste(text) if !text.is_empty())
                                        })
                                });
                            if paste && let Some(root) = self.preferences_root() {
                                match preferences::clipboard_image(&root, limit as u64) {
                                    Ok(Some(path)) => self.attachment = Some(path),
                                    Ok(None) => {}
                                    Err(error) => {
                                        self.notice = format!("Pano resmi eklenemedi. {error:#}")
                                    }
                                }
                            }
                        }
                        #[cfg(target_os = "linux")]
                        if limit > 0 {
                            let paste = focused
                                && ui.input(|input| {
                                    input.key_pressed(egui::Key::V)
                                        && input.modifiers.command
                                        && !input.events.iter().any(|event| {
                                            matches!(event, egui::Event::Paste(text) if !text.is_empty())
                                        })
                                });
                            if paste && let Some(root) = self.preferences_root() {
                                match preferences::clipboard_image(&root, limit as u64) {
                                    Ok(Some(path)) => self.attachment = Some(path),
                                    Ok(None) => {}
                                    Err(error) => {
                                        self.notice = format!("Pano resmi eklenemedi. {error:#}")
                                    }
                                }
                            }
                        }
                        if limit > 0
                            && let Some(path) = ui.input(|input| {
                                input
                                    .raw
                                    .dropped_files
                                    .iter()
                                    .find_map(|file| file.path.clone())
                            })
                        {
                            self.stage_attachment(&path, limit as u64);
                        }
                        if room.group
                            && let Some((offset, query)) = mention_query(&self.draft)
                            && focused
                        {
                            let query = query.to_ascii_lowercase();
                            ui.horizontal_wrapped(|ui| {
                                for member in room
                                    .members
                                    .iter()
                                    .filter(|member| {
                                        member.data.key != self.id()
                                            && member.data.handle.starts_with(&query)
                                    })
                                    .take(6)
                                    .cloned()
                                    .collect::<Vec<_>>()
                                {
                                    if ui
                                        .small_button(format!(
                                            "{} · {}",
                                            member.data.name, member.data.address_label()
                                        ))
                                        .clicked()
                                    {
                                        self.draft.truncate(offset);
                                        self.draft.push_str(&format!("@{} ", member.data.handle));
                                        ui.memory_mut(|memory| memory.request_focus(draft_id));
                                    }
                                }
                            });
                        }
                        if focused {
                            ui.input_mut(|input| {
                                input.events.retain(|event| {
                                    !matches!(event, egui::Event::Key {
                                        key: egui::Key::Enter, repeat: true, modifiers, ..
                                    } if !modifiers.shift)
                                });
                            });
                        }
                        let cursor_char = egui::TextEdit::load_state(ui.ctx(), draft_id)
                            .and_then(|state| state.cursor.char_range())
                            .map(|range| range.primary.index)
                            .unwrap_or_else(|| self.draft.chars().count());
                        let slash_token = (self.role == Role::Human)
                            .then(|| slash_command_token(&self.draft, cursor_char))
                            .flatten();
                        let suggestions = slash_token
                            .as_ref()
                            .map(|(_, _, query)| slash_command_suggestions(query))
                            .unwrap_or_default();
                        let selection_id = draft_id.with("slash-selection");
                        let dismissed_id = draft_id.with("slash-dismissed");
                        let dismissed = ui.ctx().data(|data| {
                            data.get_temp::<String>(dismissed_id)
                                .is_some_and(|draft| draft == self.draft)
                        });
                        let suggestions_open = focused && !suggestions.is_empty() && !dismissed;
                        let mut selected = ui
                            .ctx()
                            .data(|data| data.get_temp::<usize>(selection_id).unwrap_or(0))
                            .min(suggestions.len().saturating_sub(1));
                        let mut completion_enter = false;
                        let management = is_automation_management(&self.draft);
                        let activation = (!management)
                            .then(|| {
                                leading_slash_mode(&self.draft).or_else(|| {
                                    slash_token.as_ref().and_then(|(start, end, query)| {
                                        slash_mode(query)
                                            .or_else(|| {
                                                suggestions_open
                                                    .then(|| suggestions[selected].command)
                                                    .and_then(slash_mode)
                                            })
                                            .map(|mode| (*start, *end, mode))
                                    })
                                })
                            })
                            .flatten();
                        let mode_enter = focused
                            && activation.is_some()
                            && !ui.input(|input| input.modifiers.shift)
                            && ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });
                        if mode_enter && let Some((start, end, mode)) = activation {
                            let (draft, caret) =
                                consume_mode_slash_token(&self.draft, start, end);
                            self.draft = draft;
                            self.draft_mode = Some(mode);
                            set_composer_cursor(ui.ctx(), draft_id, caret);
                        }
                        if suggestions_open {
                            if ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown)
                            }) {
                                selected = (selected + 1) % suggestions.len();
                            }
                            if ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp)
                            }) {
                                selected =
                                    selected.checked_sub(1).unwrap_or(suggestions.len() - 1);
                            }
                            completion_enter = !management
                                && !mode_enter
                                && ui.input_mut(|input| {
                                    input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                                });
                            if completion_enter {
                                if let Some((start, end, _)) = slash_token {
                                    let (draft, caret) = replace_slash_token(
                                        &self.draft,
                                        start,
                                        end,
                                        suggestions[selected].command,
                                    );
                                    self.draft = draft;
                                    set_composer_cursor(ui.ctx(), draft_id, caret);
                                }
                                ui.memory_mut(|memory| memory.request_focus(draft_id));
                            } else if ui.input_mut(|input| {
                                input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                            }) {
                                ui.ctx()
                                    .data_mut(|data| data.insert_temp(dismissed_id, self.draft.clone()));
                            }
                        }
                        ui.ctx()
                            .data_mut(|data| data.insert_temp(selection_id, selected));
                        let enter = !mode_enter
                            && !completion_enter
                            && ui.memory(|memory| memory.has_focus(draft_id))
                            && ui.input_mut(|input| {
                                !input.modifiers.shift
                                    && input.consume_key(egui::Modifiers::NONE, egui::Key::Enter)
                            });

                        if let Some(mode) = self.draft_mode.clone() {
                            let (icon, label) = match mode {
                                MessageMode::Goal => (Outline::Goal, "Hedef"),
                                MessageMode::Loop { .. } => (Outline::Loop, "Döngü"),
                                MessageMode::Plain => (Outline::Chat, "Düz metin"),
                                MessageMode::GroupReview { .. } => {
                                    (Outline::Agent, "İnceleme isteği")
                                }
                            };
                            Frame::new()
                                .fill(colors.tint)
                                .stroke(egui::Stroke::new(
                                    1_f32,
                                    colors.accent.gamma_multiply(0.45),
                                ))
                                .corner_radius(14)
                                .inner_margin(egui::Margin::symmetric(8, 3))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.;
                                        visual::small_icon(ui, icon);
                                        ui.label(
                                            RichText::new(label)
                                                .size(12.)
                                                .strong()
                                                .color(colors.accent),
                                        );
                                        if let MessageMode::Loop { interval_seconds } = mode
                                        {
                                            egui::ComboBox::from_id_salt(
                                                draft_id.with("loop-interval"),
                                            )
                                            .selected_text(loop_interval_label(
                                                interval_seconds,
                                            ))
                                            .show_ui(ui, |ui| {
                                                for (seconds, option) in [
                                                    (10, "10 sn"),
                                                    (30 * 60, "30 dk"),
                                                    (60 * 60, "1 saat"),
                                                    (24 * 60 * 60, "1 gün"),
                                                ] {
                                                    if ui
                                                        .selectable_label(
                                                            interval_seconds == seconds,
                                                            option,
                                                        )
                                                        .clicked()
                                                    {
                                                        self.draft_mode =
                                                            Some(MessageMode::Loop {
                                                                interval_seconds: seconds,
                                                            });
                                                        ui.close();
                                                    }
                                                }
                                            });
                                        }
                                        if ui
                                            .small_button("×")
                                            .on_hover_text("Modu kaldır")
                                            .clicked()
                                        {
                                            self.draft_mode = None;
                                        }
                                    });
                                });
                        }
                        let mut slash_triggered = false;
                        let (field, button, can_send) = ui
                            .horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 4.;
                                let attach_btn = visual::composer_icon_button(
                                    ui,
                                    Outline::Attachment,
                                    "Dosya ekle",
                                    self.attachment.is_some(),
                                );
                                egui::Popup::menu(&attach_btn).show(|ui| {
                                    #[cfg(any(windows, target_os = "linux"))]
                                    if ui
                                        .add_enabled_ui(limit > 0, |ui| {
                                            visual::menu_item(
                                                ui,
                                                Outline::Folder,
                                                "Cihazdan dosya seç",
                                            )
                                        })
                                        .inner
                                        .clicked()
                                    {
                                        ui.close();
                                        if let Some(path) = rfd::FileDialog::new().pick_file() {
                                            self.stage_attachment(&path, limit as u64);
                                        }
                                    }
                                    if limit == 0 {
                                        ui.weak("Bu sohbette dosya gönderilemiyor.");
                                    } else {
                                        #[cfg(any(windows, target_os = "linux"))]
                                        ui.weak(format!(
                                            "En büyük dosya · {} MiB",
                                            limit / 1048576
                                        ));
                                        #[cfg(not(any(windows, target_os = "linux")))]
                                        ui.weak(
                                            "Dosya seçici bu sürümde Windows’ta kullanılabilir.",
                                        );
                                    }
                                });
                                if self.role == Role::Human
                                    && visual::composer_icon_button(
                                        ui,
                                        Outline::Slash,
                                        "Komutlar (/loop, /goal)",
                                        suggestions_open,
                                    )
                                    .clicked()
                                {
                                    if !self.draft.ends_with('/') {
                                        if !self.draft.is_empty() && !self.draft.ends_with(char::is_whitespace) {
                                            self.draft.push(' ');
                                        }
                                        self.draft.push('/');
                                    }
                                    let caret = self.draft.chars().count();
                                    ui.ctx().data_mut(|data| data.remove::<String>(dismissed_id));
                                    set_composer_cursor(ui.ctx(), draft_id, caret);
                                    slash_triggered = true;
                                }
                                let emoji_btn = visual::composer_icon_button(
                                    ui,
                                    Outline::Emoji,
                                    "Emoji",
                                    false,
                                );
                                egui::Popup::menu(&emoji_btn).show(|ui| {
                                    ui.spacing_mut().interact_size = egui::vec2(38., 34.);
                                    ui.horizontal(|ui| {
                                        for symbol in ["😀", "👍", "❤️", "🎉", "🙂", "👋"] {
                                            if ui.button(symbol).clicked() {
                                                self.draft.push_str(symbol);
                                                ui.close();
                                            }
                                        }
                                    });
                                });

                                let width = (ui.available_width() - 36.).max(40.);
                                let field = ScrollArea::vertical()
                                    .auto_shrink([false, true])
                                    .id_salt(draft_id.with("scroll"))
                                    .max_width(width)
                                    .max_height(104.)
                                    .show(ui, |ui| {
                                        ui.add_sized(
                                            [width, 28.],
                                            egui::TextEdit::multiline(&mut self.draft)
                                                .id(draft_id)
                                                .frame(false)
                                                .hint_text(
                                                    RichText::new(match self.draft_mode {
                                                        Some(MessageMode::Loop { .. }) => {
                                                            "Tekrarlanacak görevi yaz…"
                                                        }
                                                        Some(MessageMode::Goal) => "Hedefini yaz…",
                                                        _ => "Mesaj yaz…",
                                                    })
                                                    .color(MUTED),
                                                )
                                                .desired_rows(1)
                                                .margin(egui::Margin::symmetric(4, 4)),
                                        )
                                    })
                                    .inner;

                                let can_send = !self.draft.trim().is_empty() || self.attachment.is_some();
                                let button = visual::composer_send_button(ui, can_send).clicked();
                                (field, button, can_send)
                            })
                            .inner;

                        if completion_enter || mode_enter || slash_triggered {
                            field.request_focus();
                        }
                        let mut clicked_suggestion = false;
                        if suggestions_open && !completion_enter {
                            egui::Area::new(draft_id.with("slash-popup"))
                                .order(egui::Order::Foreground)
                                .fixed_pos(egui::pos2(
                                    field.rect.left(),
                                    (field.rect.top() - 116.).max(8.),
                                ))
                                .show(ui.ctx(), |ui| {
                                    Frame::popup(ui.style())
                                        .fill(colors.panel)
                                        .stroke(egui::Stroke::new(1_f32, colors.border))
                                        .corner_radius(12)
                                        .inner_margin(5.)
                                        .show(ui, |ui| {
                                            ui.set_width(280.);
                                            for (index, suggestion) in
                                                suggestions.iter().enumerate()
                                            {
                                                if visual::slash_command_suggestion(
                                                    ui,
                                                    suggestion.icon,
                                                    suggestion.command,
                                                    suggestion.description,
                                                    index == selected,
                                                )
                                                .clicked()
                                                {
                                                    if let Some((start, end, _)) = slash_token {
                                                        let (draft, caret) = replace_slash_token(
                                                            &self.draft,
                                                            start,
                                                            end,
                                                            suggestion.command,
                                                        );
                                                        self.draft = draft;
                                                        set_composer_cursor(
                                                            ui.ctx(),
                                                            draft_id,
                                                            caret,
                                                        );
                                                    }
                                                    clicked_suggestion = true;
                                                }
                                            }
                                        });
                                });
                        }
                        if clicked_suggestion {
                            field.request_focus();
                        }
                        if (enter || button) && can_send {
                            let draft = self.current_draft();
                            if self
                                .submitted
                                .as_ref()
                                .is_none_or(|(_, _, previous)| previous != &draft)
                            {
                                let id = uuid::Uuid::new_v4();
                                let wire_mode = if self.role == Role::Human {
                                    draft.mode.clone().or_else(|| {
                                        (crate::session::automation::contains_command(&draft.text)
                                            && !management)
                                            .then_some(MessageMode::Plain)
                                    })
                                } else {
                                    None
                                };
                                self.command(Command::SendModeDraft(
                                    selection.clone(),
                                    id,
                                    draft.text.clone(),
                                    draft.reply.as_ref().map(|quote| quote.0),
                                    draft.attachment.clone(),
                                    wire_mode,
                                ));
                                self.submitted = Some((selection.clone(), id, draft));
                                field.request_focus();
                            }
                        }
                    });
            });
    }

    fn message(
        &mut self,
        ui: &mut Ui,
        message: &Message,
        selection: &Selection,
        room: &Room,
        show_author: bool,
        link: &Link,
    ) {
        if message.withdrawn {
            ui.label(RichText::new("Bu mesaj geri alındı").italics().color(MUTED));
            return;
        }
        let colors = visual::palette(self.role);
        let mine = message.author.data.key == self.id();
        let author = show_author.then_some(message.author.data.name.as_str());
        let stamp = time(message.sent_at);
        let status = mine.then(|| delivery_status(message, &link.receipts));
        let checks = status.map_or(0, DeliveryStatus::checks);
        let title = status.map_or_else(
            || calendar_date(message.sent_at),
            |status| format!("{} · {}", calendar_date(message.sent_at), status.label()),
        );
        let color = if status == Some(DeliveryStatus::Read) {
            Color32::from_rgb(124, 214, 242)
        } else {
            MUTED
        };
        let quote = message
            .reply
            .as_ref()
            .filter(|quote| link.is_visible(room.id, quote.id))
            .map(|quote| format!("{} · {}", quote.author.data.name, short(&quote.text, 88)));
        let connection_code = message.text.split_whitespace().find_map(|part| {
            let candidate =
                part.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-');
            let prefix = candidate.strip_prefix("chatoid:")?;
            let (kind, data) = prefix.split_once(':')?;
            let label = match kind {
                "card" | "contact" => "ChatOid kişi bağlantısı",
                "invite" => "ChatOid daveti",
                "host" => "ChatOid sohbet bağlantısı",
                _ => return None,
            };
            (data.len() > 20
                && data
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-'))
            .then_some((candidate, label))
        });
        let body = if let Some((code, label)) =
            connection_code.filter(|_| !self.preferences.developer_mode)
        {
            std::borrow::Cow::Owned(message.text.replacen(code, label, 1))
        } else {
            std::borrow::Cow::Borrowed(message.text.as_str())
        };
        let extra = [
            author.map_or(0., |author| {
                ui.painter()
                    .layout_no_wrap(
                        author.to_owned(),
                        egui::FontId::proportional(12.),
                        colors.accent,
                    )
                    .size()
                    .x
            }),
            quote.as_ref().map_or(0., |quote| {
                ui.painter()
                    .layout_no_wrap(
                        quote.clone(),
                        egui::FontId::proportional(12.),
                        colors.accent,
                    )
                    .size()
                    .x
                    + 15.
            }),
            if let Some(file) = &message.attachment {
                file.preview
                    .as_ref()
                    .map_or(175., |preview| (preview.width as f32).max(175.))
            } else if message.invitation.is_some() && !mine {
                75.
            } else {
                0.
            },
        ]
        .into_iter()
        .fold(0_f32, f32::max);
        let size = visual::measure_bubble(ui, &body, &stamp, extra, checks);
        let (bubble, replied) =
            visual::bubble_lane(ui, mine, &size, message.invitation.is_none(), |ui| {
                if let Some(author) = author {
                    ui.add(
                        egui::Label::new(
                            RichText::new(author)
                                .size(12.)
                                .strong()
                                .color(visual::participant_color(&message.author.data.key)),
                        )
                        .truncate(),
                    );
                }
                if let (Some(source), Some(quote)) = (&message.reply, &quote) {
                    let button =
                        egui::Button::new(RichText::new(quote).size(12.).color(colors.accent))
                            .fill(colors.base)
                            .corner_radius(6.)
                            .wrap_mode(egui::TextWrapMode::Truncate);
                    if ui.add_sized([ui.available_width(), 25.], button).clicked() {
                        self.jump = Some(source.id);
                        let cached = self.view.as_ref().is_some_and(|v| {
                            v.local
                                .hosts
                                .get(&selection.host)
                                .is_some_and(|host| host.messages.contains_key(&source.id))
                        });
                        if !cached {
                            self.command(Command::History(
                                selection.clone(),
                                source.id.saturating_add(1),
                            ));
                        }
                    }
                }
                if let Some(file) = &message.attachment {
                    let mut open = false;
                    if let Some(preview) = &file.preview {
                        open |= visual::attachment_preview(
                            ui,
                            preview,
                            (self.id(), &selection.host, message.seq),
                        )
                        .is_some_and(|response| response.clicked());
                    }
                    let is_image = file.preview.is_some()
                        || [".jpg", ".jpeg", ".png"]
                            .iter()
                            .any(|suffix| file.name.to_lowercase().ends_with(suffix));
                    let label = format!("{} · {}", short(&file.name, 26), file_size(file.bytes));
                    if visual::action_button(
                        ui,
                        if is_image {
                            Outline::Eye
                        } else {
                            Outline::Attachment
                        },
                        &label,
                    )
                    .on_hover_text(if is_image {
                        "Fotoğrafı aç"
                    } else {
                        "Dosyayı kaydet"
                    })
                    .clicked()
                    {
                        if is_image {
                            open = true;
                        } else {
                            #[cfg(any(windows, target_os = "linux"))]
                            if let Some(path) =
                                rfd::FileDialog::new().set_file_name(&file.name).save_file()
                            {
                                self.command(Command::Download(
                                    selection.clone(),
                                    message.seq,
                                    path,
                                ));
                            }
                        }
                    }
                    if open && let Some(root) = self.preferences_root() {
                        let path = image_viewer::cache_path(&root, &selection.host, message.seq);
                        let prepared = path.parent().map(std::fs::create_dir_all).transpose();
                        match prepared {
                            Ok(_) => {
                                if !path.is_file() {
                                    self.command(Command::Download(
                                        selection.clone(),
                                        message.seq,
                                        path.clone(),
                                    ));
                                }
                                self.viewer.open(file.name.clone(), path);
                                self.viewer_source = Some((selection.clone(), message.seq));
                            }
                            Err(error) => self.notice = format!("Fotoğraf açılamadı: {error}"),
                        }
                    }
                }
                let (job, tags) = mention_body(&body, room, colors.accent);
                if tags.is_empty() {
                    visual::bubble_text(ui, &size, &body, &stamp, &title, color, checks);
                    if status == Some(DeliveryStatus::Sent) && ui.link("Yeniden gönder").clicked()
                    {
                        self.command(Command::RetryDelivery(selection.clone(), message.seq));
                    }
                } else {
                    let (pos, galley, response) = egui::Label::new(job)
                        .wrap()
                        .sense(egui::Sense::click())
                        .layout_in_ui(ui);
                    ui.painter().galley(pos, galley.clone(), INK);
                    if let Some(pointer) = response.interact_pointer_pos()
                        && response.clicked()
                        && let Some((_, card)) = tags.iter().find(|(range, _)| {
                            range.contains(&galley.cursor_from_pos(pointer - pos).index)
                        })
                    {
                        self.open_profile((*card).clone());
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        visual::message_stamp(ui, &stamp, &title, color, checks);
                    });
                }
                if let Some(ticket) = &message.invitation
                    && !mine
                    && ui.link("Daveti aç").clicked()
                    && let Ok(code) = pack("invite", ticket)
                {
                    self.command(Command::Import(code));
                    self.showing_requests = true;
                    self.outgoing_requests = false;
                    self.page = Page::Contacts;
                }
                if let Some((code, label)) = connection_code
                    && visual::action_button(ui, Outline::Link, &format!("{label} · Aç")).clicked()
                {
                    self.import = code.to_owned();
                    self.adding_contact = true;
                    self.showing_requests = false;
                    self.page = Page::Contacts;
                }
                if message.author.data.role == Role::Agent {
                    for url in message_web_links(&message.text) {
                        let label = format!(
                            "{}{}",
                            url.host_str().unwrap_or_default(),
                            url.path().trim_end_matches('/')
                        );
                        ui.hyperlink_to(short(&label, 55), url.as_str())
                            .on_hover_text(url.as_str());
                    }
                }
            });
        let menu_click = ui
            .input(|input| {
                input
                    .pointer
                    .button_clicked(egui::PointerButton::Secondary)
                    .then(|| input.pointer.interact_pos())
                    .flatten()
            })
            .is_some_and(|point| {
                bubble.interact_rect.contains(point)
                    && ui.ctx().layer_id_at(point) == Some(bubble.layer_id)
            });
        egui::Popup::menu(&bubble)
            .at_pointer_fixed()
            .open_memory(menu_click.then_some(egui::SetOpenCommand::Bool(true)))
            .show(|ui| {
                if mine && message.undo_until_ms > 0 {
                    let allowed = crate::protocol::now_ms() <= message.undo_until_ms;
                    if ui
                        .add_enabled_ui(allowed, |ui| {
                            visual::menu_item_danger(ui, Outline::Trash, "Sil · geri al")
                        })
                        .inner
                        .on_hover_text("İlk 0,5 saniye içinde herkes için geri al")
                        .clicked()
                    {
                        self.command(Command::WithdrawMessage(selection.clone(), message.seq));
                        ui.close();
                    }
                }
                let goal_start = mine
                    && !room.group
                    && room.active
                    && !room.closed
                    && room
                        .members
                        .iter()
                        .any(|member| member.data.role == Role::Agent)
                    && (message.mode == Some(MessageMode::Goal)
                        || message
                            .text
                            .trim()
                            .split_once(char::is_whitespace)
                            .is_some_and(|(verb, remainder)| {
                                verb == "/goal" && !remainder.trim().is_empty()
                            }));
                let workspace_start = goal_start
                    || (mine
                        && !room.group
                        && room.active
                        && !room.closed
                        && room
                            .members
                            .iter()
                            .any(|member| member.data.role == Role::Agent)
                        && self
                            .view
                            .as_ref()
                            .and_then(|view| view.local.hosts.get(&selection.host))
                            .is_some_and(|link| {
                                link.task_activity.iter().any(|activity| {
                                    activity.room == message.room && activity.source == message.seq
                                })
                            }));
                if workspace_start
                    && visual::menu_item(ui, Outline::Edit, "Görevi yönlendir").clicked()
                {
                    self.reply = Some((
                        message.seq,
                        message.author.data.name.clone(),
                        short(&message.text, 100),
                    ));
                    let id = egui::Id::new(("conversation-composer", selection.room)).with("input");
                    self.prefill_workspace_command(ui.ctx(), id, "/yönlendir ", "/yonlendir ");
                    ui.close();
                }
                if workspace_start {
                    let commands = if goal_start {
                        [
                            (Outline::Goal, "Görev durumu", "/goal status"),
                            (Outline::Stop, "Görevi durdur", "/goal stop"),
                        ]
                    } else {
                        [
                            (Outline::Agent, "Görev durumu", "/durum"),
                            (Outline::Stop, "Görevi durdur", "/durdur"),
                        ]
                    };
                    for (icon, label, verb) in commands {
                        if visual::menu_item(ui, icon, label).clicked() {
                            self.command(Command::SendDraft(
                                selection.clone(),
                                uuid::Uuid::new_v4(),
                                verb.into(),
                                Some(message.seq),
                                None,
                            ));
                            ui.close();
                        }
                    }
                }
                if self.role == Role::Human
                    && room.group
                    && room.active
                    && !room.closed
                    && !matches!(message.mode, Some(MessageMode::GroupReview { .. }))
                    && room
                        .members
                        .iter()
                        .any(|card| card.data.role == Role::Agent)
                {
                    ui.menu_button("✦ Ajandan inceleme iste", |ui| {
                        for card in room
                            .members
                            .iter()
                            .filter(|card| card.data.role == Role::Agent)
                        {
                            if visual::menu_item(ui, Outline::Agent, &card.data.name).clicked() {
                                self.command(Command::SendModeDraft(
                                    selection.clone(),
                                    uuid::Uuid::new_v4(),
                                    format!("{} · İnceleme isteği", card.data.address_label()),
                                    Some(message.seq),
                                    None,
                                    Some(MessageMode::GroupReview {
                                        agent: card.data.key.clone(),
                                    }),
                                ));
                                ui.close();
                            }
                        }
                    });
                }
                if visual::menu_item(ui, Outline::Chat, "Yanıtla").clicked() {
                    self.reply = Some((
                        message.seq,
                        message.author.data.name.clone(),
                        short(&message.text, 100),
                    ));
                    ui.close();
                }
                #[cfg(any(windows, target_os = "linux"))]
                if let Some(file) = &message.attachment
                    && visual::menu_item(ui, Outline::Attachment, "Eki kaydet").clicked()
                    && let Some(path) = rfd::FileDialog::new().set_file_name(&file.name).save_file()
                {
                    self.command(Command::Download(selection.clone(), message.seq, path));
                    ui.close();
                }
                if visual::menu_item(ui, Outline::Eye, "Mesaj bilgisi").clicked() {
                    self.message_details = Some((selection.clone(), message.seq));
                    ui.close();
                }
                if !message.text.is_empty()
                    && visual::menu_item(ui, Outline::Copy, "Metni kopyala").clicked()
                {
                    ui.ctx().copy_text(message.text.clone());
                    ui.close();
                }
            });
        if replied {
            self.reply = Some((
                message.seq,
                message.author.data.name.clone(),
                short(
                    message
                        .attachment
                        .as_ref()
                        .filter(|_| message.text.is_empty())
                        .map_or(message.text.as_str(), |file| file.name.as_str()),
                    100,
                ),
            ));
            ui.ctx().memory_mut(|memory| {
                memory.request_focus(
                    egui::Id::new(("conversation-composer", selection.room)).with("input"),
                )
            });
        }
        if self.jump == Some(message.seq) {
            bubble.scroll_to_me(Some(Align::Center));
            self.jump = None;
        }
    }

    fn prefill_workspace_command(
        &mut self,
        ctx: &UiContext,
        id: egui::Id,
        command: &str,
        alias: &str,
    ) {
        if !self.draft.starts_with(command) && !self.draft.starts_with(alias) {
            self.draft.insert_str(0, command);
        }
        let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(self.draft.chars().count()),
            )));
        state.store(ctx, id);
        ctx.memory_mut(|memory| memory.request_focus(id));
    }

    fn begin_contact_action(&mut self, action: ContactAction) {
        let vpn_invite = matches!(&action, ContactAction::OfferContact(route) if vpn::tailscale_range(route.data.host.socket.ip()));
        if let Some(view) = &self.view {
            if view.host.is_some() {
                if vpn_invite && !view.local.tailscale_only {
                    self.notice = "Mevcut sohbetlerini taşımadan katılmak için kişi kartını davet edene gönder. Ondan sohbet daveti iste.".into();
                    return;
                }
                self.command(match action {
                    ContactAction::Offer(card) => Command::Offer(card),
                    ContactAction::OfferContact(route) => Command::OfferContact(route),
                    ContactAction::ShareContact => Command::ShareContact,
                });
                return;
            }
            if let Some(saved_bind) = view.local.bind {
                let saved_vpn = view.local.tailscale_only;
                if !vpn_invite || saved_vpn {
                    let target = if saved_vpn {
                        BindTarget::Tailscale(saved_bind.port())
                    } else {
                        BindTarget::Address(saved_bind)
                    };
                    self.command(Command::ConnectForContact(target, action));
                    return;
                }
            }
        }
        if vpn_invite {
            self.vpn_selected = true;
            if let Err(error) = self.refresh_interfaces() {
                self.vpn_address = None;
                self.notice = format!("{error:#}");
            }
        }
        self.contact_connection = Some(action);
    }

    fn contacts(&mut self, ui: &mut Ui) {
        visual::page_heading(
            ui,
            Outline::People,
            "Kişiler",
            "Bir sohbet aç, kişi ekle veya davetleri gör.",
        );
        let local = self
            .view
            .as_ref()
            .map(|v| v.local.clone())
            .unwrap_or_default();
        let pending = local
            .hosts
            .values()
            .flat_map(|link| &link.requests)
            .filter(|request| {
                request.status == Status::Pending && request.terms.data.from != self.id()
            })
            .count();
        ui.horizontal_wrapped(|ui| {
            if visual::work_tab(ui, Outline::People, "Tüm kişiler", !self.showing_requests)
                .clicked()
            {
                self.showing_requests = false;
            }
            let requests = if pending == 0 {
                "İstekler".into()
            } else {
                format!("İstekler ({pending})")
            };
            if visual::work_tab(ui, Outline::Bell, &requests, self.showing_requests).clicked() {
                self.showing_requests = true;
            }
            if visual::primary_icon(ui, Outline::Plus, "Kişi ekle").clicked() {
                self.adding_contact = !self.adding_contact;
                self.showing_requests = false;
            }
        });
        ui.add_space(10.);
        if let Some(identity) = &self.identity
            && visual::action_button(ui, Outline::Copy, "Kişi kartımı kopyala")
                .on_hover_text(
                    "Sohbeti açacak kişiye gönder. O kişi sana bir sohbet daveti oluşturabilir.",
                )
                .clicked()
            && let Ok(code) = pack("card", &identity.card)
        {
            ui.ctx().copy_text(code);
            self.notice = "Kişi kartın kopyalandı. Sohbeti açacak kişiye gönder.".into();
        }
        if self.showing_requests {
            self.contact_requests(ui, &local);
            return;
        }
        if let Some(route) = self.contact_target.clone() {
            visual::sheet(ui, |ui| {
                ui.heading(&route.data.card.data.name);
                ui.weak(format!(
                    "{} · {}",
                    route.data.card.data.address_label(),
                    if route.data.card.data.role == Role::Agent {
                        "Ajan"
                    } else {
                        "İnsan"
                    }
                ));
                ui.monospace(format!("Kişinin sabit hostu · {}", route.data.host.socket));
                if route.data.host.socket.ip().is_loopback() {
                    ui.weak("Bu cihazda kullanılır.");
                }
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add(visual::primary(ui, "Kayıtlı host olarak ekle"))
                        .on_hover_text(
                            "Kişiyi ve sabit host adresini kaydeder. Sohbeti karşı taraf host olarak açtığında doğrudan bu adres kullanılır.",
                        )
                        .clicked()
                    {
                        self.command(Command::SaveContactHost(route.clone()));
                        self.contact_target = None;
                        self.import.clear();
                    }
                    if ui
                        .button("İstek gönder (bu cihaz host olsun)")
                        .clicked()
                    {
                        self.begin_contact_action(ContactAction::OfferContact(route));
                        self.contact_target = None;
                        self.import.clear();
                        self.showing_requests = true;
                        self.outgoing_requests = true;
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.contact_target = None;
                    }
                });
            });
        }
        if let Some(peer_key) = self.peer_host_target.clone()
            && let Some(peer_card) = local.contacts.get(&peer_key)
        {
            visual::sheet(ui, |ui| {
                ui.heading(format!("{} · Sabit host adresi", peer_card.data.name));
                ui.label(
                    "Bu kişi sohbetin hostuysa, sana verdiği sabit host veya kişi bağlantısını buraya kaydet.",
                );
                ui.add_sized(
                    [ui.available_width(), 34.],
                    egui::TextEdit::singleline(&mut self.peer_host_input)
                        .hint_text("chatoid:host:… veya chatoid:contact:…")
                        .vertical_align(Align::Center),
                );
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !self.peer_host_input.trim().is_empty(),
                            visual::primary(ui, "Host adresini kaydet"),
                        )
                        .clicked()
                    {
                        let code = std::mem::take(&mut self.peer_host_input);
                        self.command(Command::SavePeerHost {
                            peer: peer_key,
                            code,
                        });
                        self.peer_host_target = None;
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.peer_host_target = None;
                        self.peer_host_input.clear();
                    }
                });
            });
            ui.add_space(8.);
        }
        let adding_contact = self.adding_contact;
        if adding_contact {
            visual::sheet(ui, |ui| {
                ui.strong("OID ile arkadaş ekle");
                ui.horizontal_wrapped(|ui| {
                    let input = ui.add(
                        egui::TextEdit::singleline(&mut self.contact_oid)
                            .hint_text("ABCD123456")
                            .desired_width(134.),
                    );
                    let oid = self.contact_oid.trim().to_ascii_uppercase();
                    if (ui
                        .add_enabled(
                            crate::protocol::valid_oid(&oid),
                            egui::Button::new("Arkadaşlık isteği gönder"),
                        )
                        .clicked()
                        || input.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        && crate::protocol::valid_oid(&oid)
                    {
                        self.command(Command::AddByOid(oid));
                    }
                });
            });
            ui.add_space(8.);
        }
        let mut import = |ui: &mut Ui| {
            visual::sheet(ui, |ui| {
                visual::label_icon(ui, Outline::Link, RichText::new("Bağlantı ekle").heading());
                ui.label("Sohbeti sen açacaksan arkadaşının kişi kartını yapıştır. Katılacaksan sana gönderilen daveti yapıştır.");
                let kind = self.import.trim().split(':').nth(1);
                let action = match kind {
                    Some("card" | "contact") => "Kişiyi ekle",
                    Some("invite") => "Daveti aç",
                    Some("host") => "Sohbet bağlantısını aç",
                    _ => "Bağlantıyı aç",
                };
                if let Some(kind) = match kind {
                    Some("card" | "contact") => Some("Kişi bağlantısı"),
                    Some("invite") => Some("ChatOid daveti"),
                    Some("host") => Some("Sohbet bağlantısı"),
                    _ => None,
                } {
                    ui.strong(kind);
                }
                let input = ui.add_sized(
                    [ui.available_width(), 36.],
                    egui::TextEdit::singleline(&mut self.import)
                        .id(egui::Id::new("contact-import"))
                        .hint_text("ChatOid kodunu buraya yapıştır")
                        .vertical_align(Align::Center)
                        .margin(egui::Margin::symmetric(10, 5)),
                );
                let submit = ui
                    .horizontal_wrapped(|ui| {
                        if visual::action_button(ui, Outline::Copy, "Bağlantı yapıştır").clicked()
                        {
                            input.request_focus();
                            ui.ctx()
                                .send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                        ui.add_enabled_ui(!self.import.trim().is_empty(), |ui| {
                            visual::primary_icon(ui, Outline::Link, action)
                        })
                        .inner
                        .clicked()
                    })
                    .inner;
                if submit
                    || (!self.import.trim().is_empty()
                        && input.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                {
                    let code = self.import.clone();
                    if code.trim().starts_with("chatoid:contact:") {
                        match crate::identity::unpack("contact", &code).and_then(|route| {
                            crate::protocol::ContactRoute::validate(&route)?;
                            Ok(route)
                        }) {
                            Ok(route) => self.contact_target = Some(route),
                            Err(error) => self.notice = format!("Bağlantı açılamadı. {error:#}"),
                        }
                    } else {
                        if code.trim().starts_with("chatoid:invite:") {
                            self.showing_requests = true;
                            self.outgoing_requests = false;
                        }
                        self.command(Command::Import(code));
                    }
                }
            })
        };
        if adding_contact {
            import(ui);
            self.local_people(ui, &local);
            ui.add_space(12.);
        }
        visual::label_icon(ui, Outline::People, RichText::new("Kişiler").heading());
        ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width().min(410.), 0.),
            Layout::top_down(Align::Min),
            |ui| {
                field(
                    ui,
                    "Kişi ara",
                    &mut self.search,
                    "Adı veya kullanıcı adını yaz",
                );
            },
        );
        let query = self
            .search
            .trim()
            .trim_start_matches('@')
            .to_ascii_lowercase();
        let mut shown = 0;
        for card in local.contacts.values().filter(|c| {
            c.data.handle.contains(&query) || c.data.name.to_lowercase().contains(&query)
        }) {
            shown += 1;
            let direct_chat = self.direct_chat(&card.data.key);
            ui.push_id(&card.data.key, |ui| {
                visual::sheet(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let avatar = visual::participant_avatar(
                            ui,
                            card,
                            local
                                .hosts
                                .values()
                                .find_map(|link| link.avatars.get(&card.data.key)),
                        );
                        avatar.context_menu(|ui| self.person_actions(ui, card));
                        if avatar.clicked() {
                            self.open_profile(card.clone());
                        }
                        ui.vertical(|ui| {
                            if ui.link(&card.data.name).clicked() {
                                self.open_profile(card.clone());
                            }
                            let label = if card.data.role == Role::Agent {
                                format!("{} · Ajan", card.data.address_label())
                            } else {
                                card.data.address_label()
                            };
                            ui.weak(label);
                            if let Some((host, online)) = direct_chat
                                .as_ref()
                                .and_then(|selection| self.chat_host_status(selection))
                            {
                                let status = if online {
                                    "Çevrimiçi"
                                } else {
                                    "Çevrimdışı"
                                };
                                ui.weak(format!("Sohbetin hostları · {host} · {status}"));
                            } else if let Some(saved) = local.peer_host(&card.data.key) {
                                let online =
                                    local.hosts.get(&saved.pin).is_some_and(|link| link.online);
                                ui.weak(format!(
                                    "Kayıtlı host · {} · {}",
                                    saved.socket,
                                    if online { "Bağlı" } else { "Çevrimdışı" }
                                ));
                            }
                            if self.preferences.developer_mode {
                                ui.weak(&card.data.key);
                            }
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            visual::icon_menu(ui, Outline::More, "Diğer", false, |ui| {
                                self.person_actions(ui, card);
                            });
                            if let Some(selection) = direct_chat {
                                ui.menu_button(
                                    RichText::new("⚙ Host yönetimi").color(HOST_MANAGEMENT_BLUE),
                                    |ui| self.host_management_actions(ui, &selection),
                                );
                                if visual::action_button(ui, Outline::Chat, "Sohbet aç").clicked()
                                {
                                    self.open_chat(selection.clone());
                                }
                                if visual::danger_button(ui, Outline::Cross, "Arkadaşlıktan çıkar")
                                    .clicked()
                                {
                                    self.pending_removal = Some(selection);
                                }
                            } else if !local.already_requested(self.id(), &card.data.key)
                                && visual::action_button(ui, Outline::Plus, "Davet oluştur")
                                    .clicked()
                            {
                                self.begin_contact_action(ContactAction::Offer(card.clone()));
                                self.showing_requests = true;
                                self.outgoing_requests = true;
                            }
                        });
                    });
                });
            });
        }
        if shown == 0 {
            visual::sheet(ui, |ui| {
                ui.weak(if self.view.is_none() {
                    "Kişiler yükleniyor…"
                } else if local.contacts.is_empty() {
                    "Henüz kişi eklenmedi."
                } else {
                    "Bu kullanıcı adıyla eşleşen kişi yok."
                });
            });
        }
    }

    fn direct_chat(&self, peer: &str) -> Option<Selection> {
        self.view
            .as_ref()?
            .local
            .hosts
            .iter()
            .find_map(|(host, link)| {
                link.rooms
                    .iter()
                    .find(|room| {
                        !room.group
                            && room.active
                            && !room.closed
                            && room.members.iter().any(|member| member.data.key == peer)
                    })
                    .map(|room| Selection {
                        host: host.clone(),
                        room: room.id,
                    })
            })
    }

    fn chat_host_status(&self, selection: &Selection) -> Option<(String, bool)> {
        let local = &self.view.as_ref()?.local;
        let link = local.hosts.get(&selection.host)?;
        let room = link.rooms.iter().find(|room| room.id == selection.room)?;
        let host = if local.own_pin.as_deref() == Some(selection.host.as_str()) {
            "Bu cihaz".to_owned()
        } else {
            room.members
                .iter()
                .find(|member| member.data.key == room.owner)
                .or_else(|| local.host_owner(&selection.host, self.id()))
                .map_or_else(
                    || link.address.socket.to_string(),
                    |card| card.data.name.clone(),
                )
        };
        Some((host, link.online))
    }

    fn open_chat(&mut self, selection: Selection) {
        let archived = self
            .view
            .as_ref()
            .and_then(|view| view.local.hosts.get(&selection.host))
            .is_some_and(|link| link.archived.contains(&selection.room));
        self.page = if archived { Page::Archive } else { Page::Chats };
        self.chat_search.clear();
        self.chat_filter = ChatFilter::All;
        self.choose(selection);
    }

    fn contact_requests(&mut self, ui: &mut Ui, local: &crate::session::Local) {
        ui.horizontal(|ui| {
            if visual::work_tab(ui, Outline::Bell, "Gelen", !self.outgoing_requests).clicked() {
                self.outgoing_requests = false;
            }
            if visual::work_tab(ui, Outline::SendUp, "Gönderilen", self.outgoing_requests).clicked()
            {
                self.outgoing_requests = true;
            }
        });
        let mut any = false;
        if self.outgoing_requests {
            for card in local.waiting_contact_deliveries() {
                any = true;
                visual::sheet(ui, |ui| {
                    ui.strong(&card.data.name);
                    ui.label("Davet bu cihazda bekliyor. Bağlantı olunca gönderilecek.");
                });
            }
        }
        for (pin, link) in &local.hosts {
            for request in &link.requests {
                if (request.terms.data.from == self.id()) != self.outgoing_requests {
                    continue;
                }
                any = true;
                ui.push_id((pin, request.terms.data.id), |ui| {
                    visual::sheet(ui, |ui| self.request(ui, pin, request, local))
                });
            }
        }
        if !any {
            ui.label(if self.outgoing_requests {
                "Henüz gönderilen istek yok."
            } else {
                "Henüz gelen istek yok."
            });
        }
    }

    fn host_management_actions(&mut self, ui: &mut Ui, selection: &Selection) {
        let state = self.view.as_ref().and_then(|view| {
            let link = view.local.hosts.get(&selection.host)?;
            let room = link.rooms.iter().find(|room| room.id == selection.room)?;
            Some((
                room.active && !room.closed && !room.group,
                view.local.own_pin.as_deref() == Some(selection.host.as_str()),
                link.room_backups.get(&selection.room).cloned(),
            ))
        });
        let Some((active, is_primary, backup)) = state else {
            ui.weak("Sohbet hostu kullanılamıyor.");
            return;
        };
        if !active {
            ui.weak("Yalnızca etkin bire bir sohbetlerde kullanılabilir.");
            return;
        }

        let me = self.id().to_owned();
        if let Some(backup) = backup {
            if let Some(address) = &backup.address {
                ui.weak(format!("Yedek host kayıtlı · {}", address.socket));
                if backup.saved_revision == Some(backup.revision) {
                    ui.colored_label(HOST_MANAGEMENT_BLUE, "Yedek güncel");
                } else {
                    ui.colored_label(HOST_MANAGEMENT_BLUE, "Yedek eşitleniyor");
                }
            } else if backup.actor == me {
                ui.weak("Yedek host isteği geldi; kabul bekleniyor.");
            } else {
                ui.weak("Yedek host onayı bekleniyor.");
            }
            ui.weak("Ana host devri bu sürümde kullanılamıyor.");

            if !is_primary && backup.actor == me && backup.address.is_none() {
                if visual::menu_item_tinted(
                    ui,
                    Outline::Check,
                    "Yedekliği kabul et",
                    Some(HOST_MANAGEMENT_BLUE),
                )
                .clicked()
                {
                    self.command(Command::AcceptHostBackup(selection.clone()));
                    ui.close();
                }
            }
            if is_primary || backup.actor == me {
                if visual::menu_item_tinted(
                    ui,
                    Outline::Trash,
                    "Yedek hostu çıkar",
                    Some(HOST_MANAGEMENT_BLUE),
                )
                .clicked()
                {
                    self.pending_host_backup_removal = Some(selection.clone());
                    ui.close();
                }
            }
        } else if is_primary {
            if visual::menu_item_tinted(
                ui,
                Outline::Plus,
                "Yedek host ekle",
                Some(HOST_MANAGEMENT_BLUE),
            )
            .clicked()
            {
                self.command(Command::RequestHostBackup(selection.clone()));
                ui.close();
            }
        } else {
            ui.weak("Yedek host isteğini yalnızca ana host başlatabilir.");
        }
    }

    fn person_actions(&mut self, ui: &mut Ui, card: &Card) {
        if visual::menu_item(ui, Outline::People, "Profili aç").clicked() {
            self.open_profile(card.clone());
            ui.close();
        }
        if visual::menu_item(ui, Outline::Copy, "Kişi kartını kopyala").clicked()
            && let Ok(code) = pack("card", card)
        {
            ui.ctx().copy_text(code);
            ui.close();
        }
        if visual::menu_item(ui, Outline::Host, "Kişinin host adresini kaydet").clicked() {
            self.peer_host_target = Some(card.data.key.clone());
            self.peer_host_input.clear();
            ui.close();
        }
        let pending_ticket = self.view.as_ref().and_then(|view| {
            let own_pin = view.local.own_pin.as_deref()?;
            let host = view.local.hosts.get(own_pin)?;
            let req = host.requests.iter().find(|r| {
                r.status == Status::Pending
                    && r.terms.data.room.is_none()
                    && r.terms.data.from == self.id()
                    && r.terms.data.to == card.data.key
            })?;
            view.local.tickets.get(&req.terms.data.id).cloned()
        });
        let own_room_host = self.view.as_ref().and_then(|view| {
            let own_pin = view.local.own_pin.as_deref()?;
            let dm = self.direct_chat(&card.data.key)?;
            (dm.host == own_pin)
                .then(|| view.local.hosts.get(own_pin).map(|l| l.address.clone()))
                .flatten()
        });
        if let Some(ticket) = pending_ticket {
            if visual::menu_item(
                ui,
                Outline::Link,
                "Bu kişiye özel davet bağlantısını kopyala",
            )
            .clicked()
                && let Ok(code) = pack("invite", &ticket)
            {
                ui.ctx().copy_text(code);
                self.notice = "Bu kişiye özel host daveti kopyalandı.".into();
                ui.close();
            }
        } else if let Some(host_addr) = own_room_host
            && visual::menu_item(ui, Outline::Link, "Bu kişiye özel host bağlantımı kopyala")
                .clicked()
            && let Ok(code) = pack("host", &host_addr)
        {
            ui.ctx().copy_text(code);
            self.notice = "Sabit host bağlantın kopyalandı.".into();
            ui.close();
        }
        if let Some(selection) = self.direct_chat(&card.data.key) {
            ui.menu_button(
                RichText::new("⚙ Host yönetimi").color(HOST_MANAGEMENT_BLUE),
                |ui| self.host_management_actions(ui, &selection),
            );
            if visual::menu_item_danger(ui, Outline::Cross, "Arkadaşlıktan çıkar").clicked() {
                self.pending_removal = Some(selection);
                ui.close();
            }
        }
    }

    fn local_people(&mut self, ui: &mut Ui, local: &crate::session::Local) {
        let Some(dirs) = ProjectDirs::from("org", "ChatOid", "ChatOid") else {
            return;
        };
        let Ok(entries) = std::fs::read_dir(dirs.data_local_dir().join("local-invitations")) else {
            return;
        };
        let cards: Vec<Card> = entries
            .flatten()
            .take(100)
            .filter_map(|entry| {
                let path = entry.path().join("public.card");
                if path.metadata().ok()?.len() > 16384 {
                    return None;
                }
                let code = std::fs::read_to_string(path).ok()?;
                let card: Card = crate::identity::unpack("card", &code).ok()?;
                card.check().ok()?;
                (card.data.key != self.id() && !local.already_requested(self.id(), &card.data.key))
                    .then_some(card)
            })
            .collect();
        if !cards.is_empty() {
            visual::label_icon(
                ui,
                Outline::People,
                RichText::new("Bu cihazdaki hesaplar").heading(),
            );
            for card in cards {
                if visual::action_button(
                    ui,
                    if card.data.role == Role::Agent {
                        Outline::Agent
                    } else {
                        Outline::People
                    },
                    &format!("{} · {}", card.data.name, card.data.address_label()),
                )
                .clicked()
                {
                    self.command(Command::OfferLocal(card));
                }
            }
        }
    }

    fn chat_dialogs(&mut self, ctx: &UiContext) {
        self.close_offline_overlays();
        if let Some(exit) = self.confirm_sign_out {
            let modal = egui::Modal::new(egui::Id::new("leave-hosted-chats")).show(ctx, |ui| {
                ui.set_max_width(400.);
                ui.heading(if exit { "Uygulamadan çık" } else { "Oturumu kapat" });
                ui.label("Bu bilgisayarda çalışan sohbetler duracak. Diğer kişiler ChatOid yeniden açılana kadar bu sohbetlere mesaj gönderemeyecek.");
                ui.horizontal_wrapped(|ui| {
                    if ui.button(if exit { "Çık" } else { "Oturumu kapat" }).clicked() {
                        self.confirm_sign_out = None;
                        if exit {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        } else if let Err(error) = self.sign_out() {
                            self.notice = format!("Oturum kapatılamadı. {error:#}");
                        }
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.confirm_sign_out = None;
                    }
                });
            });
            if modal.should_close() {
                self.confirm_sign_out = None;
            }
            if self.identity.is_none() {
                return;
            }
        }

        if let Some(action) = self.contact_connection.clone() {
            let modal = egui::Modal::new(egui::Id::new("contact-connection")).show(ctx, |ui| {
                ui.set_max_width(420.);
                ui.heading("Bağlantıyı hazırla");
                ui.label("Davetin çalışması için ChatOid bu bilgisayarda açık olmalı.");
                self.connection_picker(ui, "contact-network");
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            self.connection_target().is_some(),
                            visual::primary(ui, "Devam et"),
                        )
                        .clicked()
                    {
                        match self.connection_target() {
                            Some(bind) => {
                                self.contact_connection = None;
                                self.command(Command::ConnectForContact(bind, action));
                            }
                            None => self.notice = "Geçerli bir bağlantı seç.".into(),
                        }
                    }
                    if ui.button("Vazgeç").clicked() {
                        self.contact_connection = None;
                    }
                });
            });
            if modal.should_close() {
                self.contact_connection = None;
            }
        }
        if let Some((selection, name)) = self.pending_clear.clone() {
            let modal = egui::Modal::new(egui::Id::new("clear-chat")).show(ctx, |ui| {
                ui.set_max_width(370.);
                ui.heading("Sohbeti temizle");
                ui.label(format!(
                    "{} sohbetindeki mevcut mesajlar temizlenecek. Bir ajanla sohbet ediyorsan ajan tarafındaki geçmiş ve görev kayıtları da temizlenir.",
                    name
                ));
                ui.add_space(8.);
                ui.horizontal(|ui| {
                    if ui.button("Vazgeç").clicked() {
                        self.pending_clear = None;
                    }
                    if ui.add(visual::primary(ui, "Temizle")).clicked() {
                        if self.selected.as_ref() == Some(&selection) {
                            self.message_details = None;
                            self.reply = None;
                            self.jump = None;
                            self.viewer.close();
                            self.viewer_source = None;
                            self.save_preferences();
                        }
                        self.command(Command::ClearChat(selection));
                        self.pending_clear = None;
                    }
                });
            });
            if modal.should_close() {
                self.pending_clear = None;
            }
        }
        if let Some(card) = self.profile_card.clone() {
            let mut open = true;
            if ctx.content_rect().width() >= 950. {
                let colors = visual::palette(self.role);
                egui::SidePanel::right("participant-details")
                    .default_width(307.)
                    .min_width(252.)
                    .frame(Frame::new().fill(colors.base).inner_margin(12))
                    .show(ctx, |ui| {
                        ui.horizontal(|ui| {
                            visual::label_icon(
                                ui,
                                Outline::People,
                                RichText::new("Katılımcı profili").size(15.).strong(),
                            );
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                if visual::rail_button(ui, Outline::Cross, "Kapat", false).clicked()
                                {
                                    open = false;
                                }
                            });
                        });
                        ui.add_space(6.);
                        ScrollArea::vertical()
                            .show(ui, |ui| self.profile_contents(ui, &card, true));
                    });
            } else {
                egui::Window::new("Katılımcı bilgisi")
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| self.profile_contents(ui, &card, true));
            }
            if !open {
                self.profile_card = None;
            }
        }
        if let Some(selection) = self.pending_removal.clone() {
            egui::Window::new("Arkadaşlıktan çıkar").collapsible(false).resizable(false).show(ctx, |ui| {
                ui.label("Bire bir sohbet iki taraf için salt okunur olur. Geçmiş ve ortak gruplar kalır.");
                ui.horizontal(|ui| {
                    if ui.button("Vazgeç").clicked() { self.pending_removal = None; }
                    if ui
                        .button(RichText::new("Arkadaşlığı bitir").color(visual::INVALID))
                        .clicked()
                    {
                        self.command(Command::EndFriendship(selection));
                        self.pending_removal = None;
                    }
                });
            });
        }
        if let Some(selection) = self.pending_host_backup_removal.clone() {
            let mut open = true;
            egui::Window::new("Yedek hostu çıkar")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .show(ctx, |ui| {
                    ui.label(
                        "Bu sohbetin yedek host kaydı kaldırılacak. Oda ve mesajlar silinmez.",
                    );
                    ui.weak("Yedek host hazır olsa bile bu işlem ana host devri yapmaz.");
                    ui.horizontal(|ui| {
                        if ui.button("Vazgeç").clicked() {
                            self.pending_host_backup_removal = None;
                        }
                        if ui
                            .button(RichText::new("Yedek hostu çıkar").color(HOST_MANAGEMENT_BLUE))
                            .clicked()
                        {
                            self.command(Command::RemoveHostBackup(selection));
                            self.pending_host_backup_removal = None;
                        }
                    });
                });
            if !open {
                self.pending_host_backup_removal = None;
            }
        }
        if let Some((selection, seq)) = &self.message_details
            && let Some(link) = self
                .view
                .as_ref()
                .and_then(|view| view.local.hosts.get(&selection.host))
            && link.online
            && let Some(message) = link.messages.get(seq)
        {
            let mut open = true;
            egui::Window::new("Mesaj bilgisi")
                .open(&mut open)
                .resizable(false)
                .show(ctx, |ui| {
                    visual::label_icon(
                        ui,
                        Outline::People,
                        RichText::new(&message.author.data.name).strong(),
                    );
                    ui.weak(format!(
                        "{} · {}",
                        calendar_date(message.sent_at),
                        time(message.sent_at)
                    ));
                    if let Some(file) = &message.attachment {
                        visual::label_icon(
                            ui,
                            Outline::Attachment,
                            RichText::new(format!("{} · {}", file.name, file_size(file.bytes))),
                        );
                    }
                    if message.author.data.key == self.id()
                        && let Some(room) = link.rooms.iter().find(|room| room.id == message.room)
                    {
                        ui.separator();
                        let mut recipients = room
                            .members
                            .iter()
                            .filter_map(|card| {
                                let receipt = link.receipts.iter().find(|receipt| {
                                    receipt.room == room.id
                                        && receipt.actor == card.data.key
                                        && message.seq > receipt.joined_after
                                })?;
                                Some((card, receipt))
                            })
                            .peekable();
                        if recipients.peek().is_none() {
                            ui.weak("Alıcı durumu henüz yok.");
                        }
                        for (card, receipt) in recipients {
                            let status = if receipt.read >= message.seq {
                                "Okundu"
                            } else if receipt.delivered >= message.seq {
                                "Teslim edildi"
                            } else {
                                "Gönderildi"
                            };
                            ui.label(format!("{} · {status}", card.data.name));
                        }
                    }
                });
            if !open {
                self.message_details = None;
            }
        }
    }

    fn request(
        &mut self,
        ui: &mut Ui,
        pin: &str,
        request: &Request,
        local: &crate::session::Local,
    ) {
        let t = &request.terms.data;
        let outgoing = t.from == self.id();
        let person = if outgoing { &request.to } else { &request.from };
        let status = match request.status {
            Status::Pending if local.group_decision_waiting(t.id) => "Doğrulama bekliyor",
            Status::Pending if local.introduction_waiting(t.id) => "Teslim bekliyor",
            Status::Pending if outgoing => "Karşı tarafın kabulü bekleniyor",
            Status::Pending if self.role == Role::Agent => "Sorumlu kişinin kararını bekliyor",
            Status::Pending => "Kararını bekliyor",
            Status::Accepted => "Kabul edildi",
            Status::Rejected => "Reddedildi",
            Status::Expired => "Süresi doldu",
        };
        ui.horizontal_wrapped(|ui| {
            visual::avatar(ui, &person.data.name, 30.);
            ui.strong(&person.data.name);
            ui.weak(request.room_name.as_deref().unwrap_or("Arkadaşlık"));
            visual::status(ui, status, request.status == Status::Accepted);
            if request.status == Status::Pending {
                if let Some(ticket) = local.tickets.get(&t.id) {
                    if outgoing
                        && visual::action_button(ui, Outline::Copy, "Davet bağlantısını kopyala")
                            .clicked()
                        && let Ok(code) = pack("invite", ticket)
                    {
                        ui.ctx().copy_text(code);
                    }
                    if !outgoing
                        && let Some(operator) = &local.operator
                        && visual::action_button(ui, Outline::Copy, "Operatör bağlantısını kopyala")
                            .clicked()
                    {
                        let mut ticket = ticket.clone();
                        if let Some(agent) = &self.identity {
                            match Grant::issue(agent, operator.clone(), t).and_then(|grant| {
                                ticket.grant = Some(grant);
                                pack("invite", &ticket)
                            }) {
                                Ok(code) => ui.ctx().copy_text(code),
                                Err(error) => self.notice = error.to_string(),
                            }
                        }
                    }
                }
                let manual = self.role == Role::Human
                    && (t.to == self.id()
                        || local.grants.iter().any(|g| {
                            g.agent.data.key == t.to
                                && g.proof.data.request == t.id
                                && g.proof.data.host == pin
                        }));
                if !outgoing && manual {
                    if visual::primary_icon(ui, Outline::Check, "Kabul et").clicked() {
                        self.command(Command::Decide(pin.into(), Box::new(request.clone()), true));
                    }
                    if visual::danger_button(ui, Outline::Cross, "Reddet").clicked() {
                        self.command(Command::Decide(
                            pin.into(),
                            Box::new(request.clone()),
                            false,
                        ));
                    }
                }
            } else if request.status == Status::Accepted {
                let room = t.room.unwrap_or(t.id);
                if local
                    .hosts
                    .get(pin)
                    .is_some_and(|h| h.rooms.iter().any(|r| r.id == room))
                    && visual::action_button(ui, Outline::Chat, "Sohbeti aç").clicked()
                {
                    self.page = if local.hosts[pin].archived.contains(&room) {
                        Page::Archive
                    } else {
                        Page::Chats
                    };
                    self.choose(Selection {
                        host: pin.to_owned(),
                        room,
                    });
                }
            }
        });
    }

    fn connection_port(&self) -> u16 {
        self.bind.trim().parse::<SocketAddr>().map_or(
            if self.role == Role::Human {
                47821
            } else {
                47822
            },
            |address| address.port(),
        )
    }

    fn connection_target(&self) -> Option<BindTarget> {
        if self.vpn_selected {
            self.vpn_address
                .map(|_| BindTarget::Tailscale(self.connection_port()))
        } else {
            self.bind.trim().parse().ok().map(BindTarget::Address)
        }
    }

    fn connection_picker(&mut self, ui: &mut Ui, id: &str) {
        let selected = self.bind.trim().parse::<SocketAddr>().ok();
        let port = self.connection_port();
        ui.horizontal_wrapped(|ui| {
            if visual::work_tab(
                ui,
                Outline::Shield,
                "Özel VPN (Tailscale)",
                self.vpn_selected,
            )
            .clicked()
            {
                self.vpn_selected = true;
                if let Err(error) = self.refresh_interfaces() {
                    self.vpn_address = None;
                    self.notice = format!("{error:#}");
                }
            }
            if visual::work_tab(ui, Outline::Host, "Bu cihaz / yerel ağ", !self.vpn_selected)
                .clicked()
            {
                if self.vpn_selected {
                    self.bind = format!("127.0.0.1:{port}");
                }
                self.vpn_selected = false;
            }
        });
        if self.vpn_selected {
            if let Some(ip) = self.vpn_address {
                ui.label(
                    "VPN adresi bulundu. Davet edeceğin cihazlar da aynı özel ağa bağlı olmalı.",
                );
                if self.preferences.developer_mode {
                    ui.monospace(SocketAddr::new(ip, port).to_string());
                }
            } else {
                ui.label("Her cihazda Tailscale’i aç ve aynı özel ağa katıl. Ardından bağlantıyı yenile.");
                ui.hyperlink_to("Tailscale kurulum rehberi", vpn::INSTALL_GUIDE);
            }
        } else {
            ui.label("Varsayılan bağlantı yalnızca bu bilgisayardaki hesaplar içindir.");
            let name = match selected {
                Some(addr) if addr.ip().is_loopback() => "Yalnızca bu cihaz",
                Some(addr) => self
                    .interfaces
                    .iter()
                    .find(|(_, ip)| *ip == addr.ip())
                    .map_or("Elle seçilmiş bağlantı", |(name, _)| name.as_str()),
                None => "Bağlantı seç",
            };
            egui::ComboBox::from_id_salt(id)
                .selected_text(name)
                .show_ui(ui, |ui| {
                    let localhost = std::net::Ipv4Addr::LOCALHOST.into();
                    for (label, ip) in std::iter::once(("Yalnızca bu cihaz", localhost)).chain(
                        self.interfaces
                            .iter()
                            .filter(|(name, ip)| {
                                !ip.is_loopback() && !vpn::tailscale_interface(name, *ip)
                            })
                            .map(|(name, ip)| (name.as_str(), *ip)),
                    ) {
                        if ui
                            .selectable_label(selected.is_some_and(|addr| addr.ip() == ip), label)
                            .clicked()
                        {
                            self.bind = SocketAddr::new(ip, port).to_string();
                        }
                    }
                });
        }
        if visual::action_button(ui, Outline::Refresh, "Bağlantıyı yenile").clicked()
            && let Err(error) = self.refresh_interfaces()
        {
            self.vpn_address = None;
            self.notice = format!("{error:#}");
        }
        if self.preferences.developer_mode && !self.vpn_selected {
            field(
                ui,
                "IP adresi ve port",
                &mut self.bind,
                "192.168.1.20:47821",
            );
        }
    }

    fn host(&mut self, ui: &mut Ui) {
        visual::page_heading(
            ui,
            Outline::Host,
            "Bağlantılar",
            "Sabit host adresini ve kişiye özel kayıtlı hostları yönet.",
        );
        let address = self.view.as_ref().and_then(|v| v.host.clone());
        let hosting = address.is_some();
        let saved_bind = self.view.as_ref().and_then(|view| view.local.bind);
        let on_vpn = self
            .view
            .as_ref()
            .is_some_and(|view| view.local.tailscale_only);
        let autostart = self
            .view
            .as_ref()
            .and_then(|view| view.local.host_autostart)
            .unwrap_or(true);
        visual::sheet(ui, |ui| {
            ui.heading("Bu cihazdaki sohbetler");
            if let Some(address) = &address {
                ui.horizontal_wrapped(|ui| {
                    visual::status(ui, "Çalışıyor", true);
                    ui.monospace(format!("Sabit adres · {}", address.socket));
                });
                ui.label(if on_vpn {
                    "Sohbet bu bilgisayarın sabit Tailscale adresinde çalışıyor."
                } else if address.socket.ip().is_loopback() {
                    "Yalnızca bu cihazdaki hesaplar katılabilir."
                } else {
                    "Aynı Wi-Fi veya ortak VPN’deki kişiler bu sabit adresten bağlanır."
                });
                ui.horizontal_wrapped(|ui| {
                    if visual::action_button(ui, Outline::Copy, "Sohbet bağlantısını kopyala")
                        .clicked()
                        && let Ok(code) = pack("host", address)
                    {
                        ui.ctx().copy_text(code);
                        self.notice = "Sabit sohbet bağlantısı kopyalandı.".into();
                    }
                    if visual::action_button(ui, Outline::Link, "Kişi bağlantımı kopyala")
                        .on_hover_text(
                            "Karşı taraf bu bağlantıyla seni ve sabit host adresini önceden kaydedebilir.",
                        )
                        .clicked()
                    {
                        self.command(Command::ShareContact);
                    }
                    if !self.network_editing
                        && visual::action_button(ui, Outline::Edit, "Sabit ağı değiştir").clicked()
                    {
                        self.network_editing = true;
                        self.bind = address.socket.to_string();
                        self.vpn_selected = on_vpn;
                    }
                });
                if self.network_editing {
                    self.connection_picker(ui, "change-network");
                    ui.label(
                        "Adres değişirse diğer cihazların güncel sohbet bağlantısına ihtiyacı olur.",
                    );
                    ui.horizontal_wrapped(|ui| {
                        let bind = self.connection_target();
                        if ui
                            .add_enabled_ui(bind.is_some(), |ui| {
                                visual::primary_icon(ui, Outline::Check, "Sabit adresi güncelle")
                            })
                            .inner
                            .clicked()
                            && let Some(bind) = bind
                        {
                            self.network_editing = false;
                            self.command(Command::ConnectNetwork(bind));
                        }
                        if visual::action_button(ui, Outline::Cross, "Vazgeç").clicked() {
                            self.network_editing = false;
                            self.bind = address.socket.to_string();
                            self.vpn_selected = on_vpn;
                        }
                    });
                }
                ui.collapsing("Bu cihazdaki sohbetleri durdur", |ui| {
                    ui.label(
                        "Sohbetler durur ancak sabit host adresin korunur; tekrar açtığında aynı adres kullanılır.",
                    );
                    if visual::danger_button(ui, Outline::Stop, "Sohbetleri durdur").clicked() {
                        self.command(Command::Stop);
                    }
                });
            } else {
                if let Some(saved) = saved_bind {
                    ui.horizontal_wrapped(|ui| {
                        visual::status(ui, "Durduruldu · Adres kayıtlı", false);
                        ui.monospace(format!("Sabit adres · {saved}"));
                    });
                    ui.label(
                        "Host açıldığında yeni bir ağ tanımlanmaz; kayıtlı sabit adresin doğrudan kullanılır.",
                    );
                } else {
                    ui.label("ChatOid açıkken diğer kişiler bu sohbetlere mesaj gönderebilir.");
                }
                if on_vpn && autostart {
                    let reason = self
                        .view
                        .as_ref()
                        .and_then(|view| view.local.vpn_issue.as_deref())
                        .unwrap_or("VPN bağlantısı bekleniyor. Son kullanılan adres geri gelince sohbetler açılacak.");
                    ui.label(reason);
                    if visual::action_button(ui, Outline::Stop, "Otomatik yeniden açmayı durdur")
                        .clicked()
                    {
                        self.command(Command::Stop);
                    }
                }
                if saved_bind.is_none() || self.network_editing {
                    self.connection_picker(ui, "host-network");
                }
                ui.horizontal_wrapped(|ui| {
                    let reopen_target = if saved_bind.is_some() && !self.network_editing {
                        saved_bind.map(|sock| {
                            if on_vpn {
                                BindTarget::Tailscale(sock.port())
                            } else {
                                BindTarget::Address(sock)
                            }
                        })
                    } else {
                        self.connection_target()
                    };
                    if ui
                        .add_enabled_ui(self.view.is_some() && reopen_target.is_some(), |ui| {
                            visual::primary_icon(ui, Outline::Play, "Sohbetleri aç")
                        })
                        .inner
                        .clicked()
                        && let Some(bind) = reopen_target
                    {
                        self.network_editing = false;
                        self.command(Command::ConnectNetwork(bind));
                    }
                    if let Some(saved) = saved_bind {
                        if !self.network_editing
                            && visual::action_button(ui, Outline::Edit, "Sabit ağı değiştir")
                                .clicked()
                        {
                            self.network_editing = true;
                            self.bind = saved.to_string();
                            self.vpn_selected = on_vpn;
                        } else if self.network_editing
                            && visual::action_button(ui, Outline::Cross, "Vazgeç").clicked()
                        {
                            self.network_editing = false;
                            self.bind = saved.to_string();
                            self.vpn_selected = on_vpn;
                        }
                    }
                });
            }
        });
        ui.add_space(8.);
        visual::sheet(ui, |ui| {
            ui.heading("OID dizini");
            if let Some(directory) = self
                .view
                .as_ref()
                .and_then(|view| view.local.oid_directory.clone())
            {
                ui.monospace(directory.socket.to_string());
                if ui.button("Dizin bağlantısını kaldır").clicked() {
                    self.command(Command::ConfigureDirectory(String::new()));
                }
            }
            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut self.directory_code)
                        .hint_text("OID dizini bağlantı kodu")
                        .desired_width(230.),
                );
                if ui
                    .add_enabled(
                        !self.directory_code.trim().is_empty(),
                        egui::Button::new("Bağlan"),
                    )
                    .clicked()
                {
                    self.command(Command::ConfigureDirectory(self.directory_code.clone()));
                }
            });
            if let Some(port) = self
                .view
                .as_ref()
                .and_then(|view| view.local.oid_port)
                .or_else(|| {
                    self.identity
                        .as_ref()
                        .map(|identity| identity.card.data.oid_port())
                })
            {
                ui.label(format!("Hesabın TCP portu · {port}"));
            }
            let mut background = self
                .view
                .as_ref()
                .is_some_and(|view| view.local.background_receive);
            if ui
                .checkbox(
                    &mut background,
                    "Uygulama açık değilken arka planda port kullanarak mesaj alma",
                )
                .changed()
            {
                self.command(Command::BackgroundReceive(background));
            }
        });
        ui.add_space(8.);
        ui.add_space(12.);
        visual::label_icon(
            ui,
            Outline::Link,
            RichText::new("Kişiye özel kayıtlı hostlar").heading(),
        );
        if visual::action_button(ui, Outline::Plus, "Bağlantı yapıştır").clicked() {
            self.page = Page::Contacts;
            self.showing_requests = false;
            self.adding_contact = true;
        }
        let Some(view) = &self.view else {
            ui.label("Bağlantılar yükleniyor…");
            return;
        };
        let own_pin = address
            .as_ref()
            .map(|own| own.pin.as_str())
            .or(view.local.own_pin.as_deref());
        let mut inspect = None;
        let mut refresh = None;
        let mut open_room = None;
        let mut shown_pins = std::collections::BTreeSet::new();
        for (peer_key, saved_addr) in &view.local.saved_hosts {
            if peer_key == self.id() || own_pin == Some(saved_addr.pin.as_str()) {
                continue;
            }
            shown_pins.insert(saved_addr.pin.clone());
            let peer_title = view.local.contacts.get(peer_key).map_or_else(
                || "Kayıtlı kişi".into(),
                |card| format!("{} · {}", card.data.name, card.data.address_label()),
            );
            let link = view.local.hosts.get(&saved_addr.pin);
            let online = link.is_some_and(|item| item.online);
            let dm = self.direct_chat(peer_key);
            visual::sheet(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(peer_title);
                    visual::status(ui, if online { "Bağlı" } else { "Çevrimdışı" }, online);
                });
                ui.monospace(format!("Kişiye özel host · {}", saved_addr.socket));
                ui.horizontal_wrapped(|ui| {
                    if let Some(selection) = dm.clone()
                        && visual::action_button(ui, Outline::Chat, "Sohbet aç").clicked()
                    {
                        open_room = Some(selection);
                    }
                    if !online
                        && visual::action_button(ui, Outline::Refresh, "Bağlantıyı kontrol et")
                            .clicked()
                    {
                        refresh = Some(saved_addr.pin.clone());
                    }
                    if self.preferences.developer_mode
                        && visual::action_button(ui, Outline::Terminal, "Teknik ayrıntılar")
                            .clicked()
                    {
                        inspect = Some(saved_addr.pin.clone());
                    }
                });
            });
        }
        for (pin, link) in &view.local.hosts {
            if shown_pins.contains(pin) || own_pin == Some(pin.as_str()) {
                continue;
            }
            let name = if let Some(owner) = view.local.host_owner(pin, self.id()) {
                format!("{} · {}", owner.data.name, owner.data.address_label())
            } else {
                let names = link
                    .rooms
                    .iter()
                    .take(3)
                    .map(|room| room.name.as_str())
                    .collect::<Vec<_>>();
                if names.is_empty() {
                    "Sohbet bağlantısı".into()
                } else {
                    names.join(", ")
                }
            };
            visual::sheet(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(name);
                    visual::status(
                        ui,
                        if link.online {
                            "Bağlı"
                        } else {
                            "Bağlanamıyor"
                        },
                        link.online,
                    );
                });
                ui.monospace(format!("Host adresi · {}", link.address.socket));
                if !link.online {
                    ui.label(
                        "Sohbeti açan kişinin ChatOid uygulamasının açık olduğunu kontrol et.",
                    );
                    if visual::action_button(ui, Outline::Refresh, "Bağlantıyı kontrol et")
                        .clicked()
                    {
                        refresh = Some(pin.clone());
                    }
                }
                if self.preferences.developer_mode
                    && visual::action_button(ui, Outline::Terminal, "Teknik ayrıntılar").clicked()
                {
                    inspect = Some(pin.clone());
                }
            });
        }
        if shown_pins.is_empty()
            && view
                .local
                .hosts
                .keys()
                .all(|pin| own_pin == Some(pin.as_str()))
        {
            ui.weak("Henüz başka bir kişiye ait kayıtlı host yok.");
        }
        if self.preferences.developer_mode {
            let connected = view.local.hosts.values().filter(|link| link.online).count();
            ui.collapsing("Ağ durumu", |ui| visual::host_map(ui, hosting, connected));
        }
        if let Some(selection) = open_room {
            self.open_chat(selection);
        }
        if let Some(pin) = refresh {
            self.command(Command::RefreshConnection(pin));
        }
        if let Some(pin) = inspect {
            self.open_diagnostics(pin);
        }
    }

    fn agent(&mut self, ui: &mut Ui) {
        visual::page_heading(
            ui,
            Outline::Agent,
            "Görevler",
            "Bekleyen istekleri onayla ve çalışan görevleri izle.",
        );
        let Some(view) = &self.view else {
            ui.spinner();
            ui.label("Kayıtlı ayarlar yükleniyor…");
            return;
        };
        let local = view.local.clone();
        if local.operator.is_none() || !local.settings.workspace_jobs {
            if visual::action_button(ui, Outline::Settings, "Ajan ayarlarını aç").clicked() {
                self.settings_tab = SettingsTab::Agent;
                self.page = Page::Settings;
            }
        }
        use crate::session::WorkspaceJobStatus;
        let awaiting = local
            .jobs
            .iter()
            .filter(|job| job.status == WorkspaceJobStatus::Pending)
            .count();
        let running = local
            .jobs
            .iter()
            .filter(|job| job.status == WorkspaceJobStatus::Running)
            .count()
            + usize::from(local.running_group_review.is_some());
        if !self.tasks_tab_manual {
            self.tasks_tab = if awaiting > 0 {
                TasksTab::Awaiting
            } else if running > 0 {
                TasksTab::Running
            } else if local.jobs.is_empty() {
                TasksTab::Awaiting
            } else {
                TasksTab::History
            };
        }
        if let Some(id) = self.focused_task {
            if let Some(job) = local.jobs.iter().find(|job| job.id == id) {
                self.tasks_tab = tasks_tab_for(&job.status);
            } else {
                self.focused_task = None;
            }
        }
        if local.task_approval.is_some() {
            self.tasks_tab = TasksTab::Awaiting;
            self.focused_task = None;
        }
        #[cfg(any(windows, target_os = "linux"))]
        if local.desktop_request.is_some() && local.task_approval.is_none() {
            self.tasks_tab = TasksTab::Running;
        }
        ui.horizontal_wrapped(|ui| {
            for (tab, icon, caption) in [
                (
                    TasksTab::Awaiting,
                    Outline::Bell,
                    format!("Onay bekleyen ({awaiting})"),
                ),
                (
                    TasksTab::Running,
                    Outline::Play,
                    format!("Devam eden ({running})"),
                ),
                (
                    TasksTab::History,
                    Outline::Archive,
                    "Tamamlanan ve geçmiş".into(),
                ),
            ] {
                if visual::work_tab(ui, icon, &caption, self.tasks_tab == tab).clicked() {
                    self.tasks_tab = tab;
                    self.tasks_tab_manual = true;
                    self.focused_task = None;
                }
            }
        });
        if self.focused_task.is_some()
            && visual::action_button(ui, Outline::Agent, "Tüm görevleri göster").clicked()
        {
            self.focused_task = None;
        }
        if self.focused_task.is_none() {
            self.group_reviews(ui, &local);
        }
        self.workspace_jobs(ui, &local);
    }

    fn agent_settings(&mut self, ui: &mut Ui) {
        let Some(view) = &self.view else {
            ui.spinner();
            ui.label("Kayıtlı ayarlar yükleniyor…");
            return;
        };
        let local = view.local.clone();
        let previous = self.settings.clone();
        ui.weak(if self.settings_dirty {
            "Kaydediliyor… Geçersiz alanlar düzeltilene kadar korunur."
        } else {
            "Kaydedildi · Bu cihazda otomatik kayıt açık."
        });
        if self.settings.provider == Provider::Codex
            && (local.operator.is_none() || !self.settings.workspace_jobs)
        {
            visual::profile_section(ui, Outline::Agent, "Codex görevlerini hazırla", |ui| {
                ui.label("Görev gönderecek kişiyi operatör olarak eşleştir. Kişi listede yoksa aşağıdaki alana ChatOid kişi kartını yapıştır.");
                visual::status(
                    ui,
                    if local.operator.is_some() {
                        "Operatör eşleşti"
                    } else {
                        "Operatör seçilmedi"
                    },
                    local.operator.is_some(),
                );
                if local.operator.is_none() {
                    let me = self.id().to_owned();
                    for card in local.contacts.values().filter(|card| {
                        card.data.role == Role::Human && local.friend(&me, &card.data.key).is_some()
                    }) {
                        if ui
                            .button(format!("{} · Operatör olarak eşleştir", card.data.name))
                            .clicked()
                            && let Ok(code) = pack("card", card)
                        {
                            self.command(Command::Pair(code));
                        }
                    }
                }
                if ui
                    .add_enabled(
                        local.operator.is_some(),
                        egui::Button::new("Operatör görevlerini etkinleştir"),
                    )
                    .clicked()
                {
                    self.settings.workspace_jobs = true;
                    self.settings_dirty = true;
                }
                ui.weak("Eşleşmiş operatörün bire bir istekleri Codex'te çalışır. Ayrı onay seçeneği ve çalışma klasörü aşağıdan ayarlanabilir.");
            });
            ui.add_space(12.);
        }
        visual::label_icon(
            ui,
            Outline::Agent,
            RichText::new("Kimlik ve operatör").heading(),
        );
        if let Some(identity) = self.identity.as_ref() {
            ui.label(format!(
                "{} · {}",
                identity.display_name(),
                identity.card.data.oid()
            ));
            if let Some(profile) = identity.agent_profile() {
                ui.weak(format!("Model · {}", profile.model));
                ui.label(&profile.duty);
                if let Some(parent) = &profile.parent_agent {
                    ui.weak(format!("Alt ajan · Üst ajan {parent}"));
                }
            }
        }
        if let Some(operator) = local.operator.as_ref() {
            ui.weak(format!("Operatör · {}", operator.data.name));
        }
        #[cfg(any(windows, target_os = "linux"))]
        if let Some(identity) = &self.identity {
            let parent = local
                .display_name
                .clone()
                .unwrap_or_else(|| identity.display_name());
            self.child_agent_settings(ui, &parent);
        }
        field(
            ui,
            "Operatörün insan kişi kartı",
            &mut self.pair,
            "ChatOid kişi kartını yapıştır",
        );
        if ui
            .add_enabled(
                !self.pair.trim().is_empty(),
                egui::Button::new("Operatörü eşleştir"),
            )
            .clicked()
        {
            let card = std::mem::take(&mut self.pair);
            self.command(Command::Pair(card));
        }
        ui.separator();
        visual::label_icon(
            ui,
            Outline::Link,
            RichText::new("Sohbet sağlayıcısı").heading(),
        );
        if let Some(view) = &self.view {
            ui.label(&view.codex);
        }
        let previous_provider = self.settings.provider;
        if self
            .identity
            .as_ref()
            .and_then(Identity::agent_profile)
            .is_some_and(|profile| profile.origin.is_some())
        {
            ui.strong(previous_provider.label());
        } else {
            egui::ComboBox::from_id_salt("chat-provider")
                .selected_text(previous_provider.label())
                .show_ui(ui, |ui| {
                    for provider in Provider::ALL {
                        ui.selectable_value(
                            &mut self.settings.provider,
                            provider,
                            provider.label(),
                        );
                    }
                });
            self.settings_dirty |= previous_provider != self.settings.provider;
        }
        let provider = self.settings.provider;
        self.settings_dirty |= field(
            ui,
            "CLI komutu veya dosya yolu",
            self.settings.provider_program_mut(),
            match provider {
                Provider::Codex => "codex",
                Provider::ClaudeCode => "claude",
                Provider::Antigravity => "agy",
            },
        );
        #[cfg(any(windows, target_os = "linux"))]
        if ui.button("CLI dosyası seç…").clicked()
            && let Some(path) = rfd::FileDialog::new().pick_file()
        {
            *self.settings.provider_program_mut() = path.to_string_lossy().into_owned();
            self.settings_dirty = true;
        }
        if provider != Provider::Codex {
            ui.weak(format!("ChatOid, {} CLI oturumunu kullanır. Sohbet yanıtları seçtiğin sağlayıcıya gönderilir.", provider.label()));
        }
        self.settings_dirty |= visual::toggle_card(
            ui,
            Outline::Chat,
            &mut self.settings.enabled,
            "Yeni sohbet mesajlarını değerlendir",
        )
        .changed();
        if provider == Provider::Codex
            && visual::work_tab(ui, Outline::Lock, "OpenAI ile giriş yap", true).clicked()
        {
            self.command(Command::SignInCodex(self.settings.codex.clone()));
        }
        ui.horizontal_wrapped(|ui| {
            if visual::action_button(ui, Outline::Refresh, "Bağlantıyı kontrol et").clicked() {
                self.command(Command::Settings(self.settings.clone()));
                self.command(Command::CheckProvider);
            }
            if self.preferences.developer_mode
                && visual::action_button(ui, Outline::Bolt, "Son hatayı yeniden dene").clicked()
            {
                self.command(Command::RetryCodex);
            }
        });
        ui.separator();
        visual::label_icon(
            ui,
            Outline::Archive,
            RichText::new("Codex çalışma görevleri").heading(),
        );
        if provider != Provider::Codex {
            ui.weak("Yerel çalışma görevleri, sohbet sağlayıcısı olarak Codex seçildiğinde kullanılabilir.");
        }
        if visual::work_tab(
            ui,
            Outline::Lock,
            "İsteğe bağlı ayrı görev hesabı ekle",
            false,
        )
        .clicked()
        {
            self.command(Command::SignInTaskCodex(self.settings.codex.clone()));
        }
        ui.label("Ajan hangi klasörde çalışabilir?");
        if self.settings.workspace.is_empty() {
            ui.weak("Klasör seçmezsen ajan kendi çalışma klasörünü kullanır.");
        } else if !self.preferences.developer_mode {
            ui.label(&self.settings.workspace);
            if visual::action_button(ui, Outline::Refresh, "Ajanın kendi klasörünü kullan")
                .clicked()
            {
                self.settings.workspace.clear();
                self.settings_dirty = true;
            }
        }
        if self.preferences.developer_mode {
            self.settings_dirty |= field(
                ui,
                "Çalışma klasörü yolu",
                &mut self.settings.workspace,
                "Klasörün tam yolu",
            );
        }
        if !self.settings.workspace.is_empty()
            && !std::path::Path::new(&self.settings.workspace).is_dir()
        {
            ui.colored_label(
                egui::Color32::LIGHT_RED,
                "Bu klasör bulunamadı. Son kayıtlı klasör kullanılacak.",
            );
        }
        #[cfg(any(windows, target_os = "linux"))]
        if visual::work_tab(ui, Outline::Folder, "Çalışma klasörü seç", false).clicked()
            && let Some(path) = rfd::FileDialog::new().pick_folder()
        {
            self.settings.workspace = path.to_string_lossy().into_owned();
            self.settings_dirty = true;
        }
        self.settings_dirty |= ui
            .add_enabled_ui(provider == Provider::Codex, |ui| {
                visual::toggle_card(
                    ui,
                    Outline::Bolt,
                    &mut self.settings.workspace_jobs,
                    "Onaylı Codex çalışma görevlerine izin ver",
                )
                .on_hover_text("Eşleşmiş operatörün bire bir istekleri yerel Codex'te çalışır.")
            })
            .inner
            .changed();
        self.settings_dirty |= visual::toggle_card(
            ui,
            Outline::Shield,
            &mut self.settings.manual_task_approval,
            "Her istek için ayrıca çalıştırma onayı iste",
        )
        .on_hover_text("Kapalıyken eşleşmiş operatörün normal istekleri otomatik başlar. Açıkken her istek için yerel onay gerekir.")
        .changed();
        let access = self.settings.task_access;
        task_access_picker(ui, &mut self.settings.task_access);
        self.settings_dirty |= access != self.settings.task_access;
        if self.settings.task_access == TaskAccess::Full {
            ui.weak("Tam erişimde her görev ajan cihazında çalıştırma onayı bekler.");
        }
        ui.collapsing("Gelişmiş görev ayarları", |ui| {
            ui.push_id("agent-default-task-model", |ui| {
                let previous = self.settings.task_model.clone();
                task_model_picker(
                    ui,
                    &local.task_models,
                    "Codex varsayılanı",
                    &mut self.settings.task_model,
                );
                self.settings_dirty |= previous != self.settings.task_model;
                if ui
                    .button(if local.task_models.is_empty() {
                        "Codex modellerini yükle"
                    } else {
                        "Model listesini yenile"
                    })
                    .clicked()
                {
                    self.command(Command::LoadTaskModels);
                }
            });
            ui.horizontal(|ui| {
                ui.label("Görev süre sınırı");
                self.settings_dirty |= ui
                .add(
                    egui::DragValue::new(&mut self.settings.task_timeout_minutes)
                        .range(1..=1440)
                        .suffix(" dakika"),
                )
                .on_hover_text(
                    "Yeni başlatılan görevlere uygulanır. Durdur düğmesi her zaman kullanılabilir.",
                )
                .changed();
            });
        });
        ui.weak("Grup incelemelerinin sonucu gruptaki üyelerle paylaşılır.");
        if self.preferences.developer_mode {
            ui.collapsing("Beceri kaynakları", |ui| {
            ui.weak("Kurulu Codex becerileri otomatik bulunur. Başka bir klasör ekleyebilir, görev panelinden listeyi yenileyebilirsin.");
            let mut remove = None;
            for (index, path) in self.settings.skill_roots.iter().enumerate() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(path.display().to_string());
                    if ui.small_button("Kaldır").clicked() { remove = Some(index); }
                });
            }
            if let Some(index) = remove {
                self.settings.skill_roots.remove(index);
                self.settings_dirty = true;
            }
            #[cfg(any(windows, target_os = "linux"))]
            if ui.add_enabled(self.settings.skill_roots.len() < 8, egui::Button::new("Skill klasörü ekle")).clicked()
                && let Some(path) = rfd::FileDialog::new().set_title("Skill klasörünü veya skill'leri içeren klasörü seç").pick_folder()
                && !self.settings.skill_roots.contains(&path)
            {
                self.settings.skill_roots.push(path);
                self.settings_dirty = true;
            }
        });
        }
        ui.heading("Sohbet inceleme izinleri");
        ui.label("İnceleme isteyebilecek kişileri sohbet bazında seç. Grup sonuçlarını grup üyeleri görür.");
        for (pin, link) in &local.hosts {
            for room in link.rooms.iter().filter(|room| room.active && !room.closed) {
                ui.collapsing(&room.name, |ui| {
                    for card in room.members.iter().filter(|c| c.data.role == Role::Human) {
                        let permit = FilePermit {
                            actor: card.data.key.clone(),
                            host: pin.clone(),
                            room: room.id,
                        };
                        let mut enabled = self.settings.permits.contains(&permit);
                        if ui
                            .checkbox(
                                &mut enabled,
                                format!("{} · {}", card.data.name, card.data.address_label()),
                            )
                            .changed()
                        {
                            if enabled {
                                self.settings.permits.push(permit);
                            } else {
                                self.settings.permits.retain(|p| p != &permit);
                            }
                            self.settings_dirty = true;
                        }
                    }
                });
            }
        }
        ui.separator();
        visual::label_icon(
            ui,
            Outline::Chat,
            RichText::new("Davetlere kim karar verir?").heading(),
        );
        self.settings_dirty |= visual::toggle_card(
            ui,
            Outline::People,
            &mut self.settings.allow_friend,
            "Arkadaşlık isteklerinde Codex karar verebilir",
        )
        .changed();
        self.settings_dirty |= visual::toggle_card(
            ui,
            Outline::Chat,
            &mut self.settings.allow_group,
            "Grup davetlerinde Codex karar verebilir",
        )
        .changed();
        if self.settings.allow_friend
            || self.settings.allow_group
            || self.preferences.developer_mode
        {
            self.settings_dirty |= ui
                .add(
                    egui::TextEdit::multiline(&mut self.settings.rules)
                        .hint_text("Karar kuralları")
                        .desired_width(f32::INFINITY),
                )
                .changed();
        }
        if self.preferences.developer_mode {
            egui::CollapsingHeader::new("Araç bağlantıları (MCP)").show(ui, |ui| {
                if ui
                    .button("Bağlantıları ve araçları listele")
                    .on_hover_text(
                        "Ajanın Codex görev profiline tanımlı MCP sunucularına bağlanır.",
                    )
                    .clicked()
                {
                    self.command(Command::LoadTaskMcp);
                }
                ui.weak("Bu liste ajan profilindeki Codex bağlantılarını gösterir.");
                self.mcp_setup(ui);
                if let Some(connections) = &local.task_mcp {
                    if connections.is_empty() {
                        ui.weak("Bu görev profilinde MCP bağlantısı bulunamadı.");
                    }
                    for connection in connections {
                        egui::CollapsingHeader::new(format!(
                            "{} · {} araç",
                            connection.name,
                            connection.tools.len()
                        ))
                        .id_salt(&connection.name)
                        .show(ui, |ui| {
                            ui.weak(format!("Kimlik doğrulama · {}", connection.auth_status));
                            if connection.auth_status != "unsupported"
                                && ui.button("Tarayıcıda giriş yap").clicked()
                            {
                                self.command(Command::SignInMcp(connection.name.clone()));
                            }
                            for tool in connection.tools.values() {
                                ui.label(&tool.name)
                                    .on_hover_text(tool.description.as_deref().unwrap_or_default());
                            }
                        });
                    }
                }
            });
        }
        let invalid_workspace = !self.settings.workspace.is_empty()
            && !std::path::Path::new(&self.settings.workspace).is_dir();
        if invalid_workspace {
            ui.label("Çalışma klasörü bulunamadı. Var olan bir klasör seç veya varsayılan için yolu temizle. Diğer geçerli tercihler kaydedilir.");
            if ui.button("Kayıtlı çalışma klasörüne dön").clicked() {
                self.settings.workspace = local.settings.workspace.clone();
            }
        }
        if previous != self.settings
            || (self.settings_dirty && ui.button("Kaydetmeyi yeniden dene").clicked())
        {
            let mut settings = self.settings.clone();
            if invalid_workspace {
                settings.workspace = local.settings.workspace.clone();
            }
            self.command(Command::Settings(settings));
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn child_agent_settings(&mut self, ui: &mut Ui, parent: &str) {
        ui.collapsing("Alt ajan anahtarı oluştur", |ui| {
            ui.label(format!("Üst ajan · {parent}"));
            agent_origin_fields(ui, &mut self.child_agent.profile);
            let mut profile = self.child_agent.profile.clone();
            profile.is_sub_agent = true;
            profile.parent_agent = Some(parent.to_owned());
            let ready = profile.origin.is_some() && profile.validate().is_ok();
            if ui
                .add_enabled(ready, egui::Button::new(".key dosyasını kaydet…"))
                .clicked()
                && let Some(path) = rfd::FileDialog::new()
                    .add_filter("ChatOid ajan anahtarı", &["key"])
                    .set_file_name("alt-ajan.key")
                    .save_file()
            {
                let path = path.with_extension("key");
                match Identity::enroll_agent(profile)
                    .and_then(|identity| identity.save(&path, None))
                {
                    Ok(()) => {
                        self.child_agent = ChildAgentForm::default();
                        self.notice = format!("Alt ajan anahtarı oluşturuldu · {}", path.display());
                    }
                    Err(error) => {
                        self.notice = format!("Alt ajan anahtarı kaydedilemedi. {error:#}")
                    }
                }
            }
        });
    }

    fn group_reviews(&mut self, ui: &mut Ui, local: &crate::session::Local) {
        let agent = self.id().to_owned();
        for (host, link) in &local.hosts {
            for message in link.messages.values().rev() {
                if !matches!(&message.mode, Some(MessageMode::GroupReview { agent: target }) if target == &agent)
                {
                    continue;
                }
                let selection = Selection {
                    host: host.clone(),
                    room: message.room,
                };
                let Some((room, request)) = local.group_review(&selection, message.seq, &agent)
                else {
                    continue;
                };
                let key = format!("message/{host}/{}", message.seq);
                if local.group_review_finished(&selection, message.seq) {
                    continue;
                }
                let running = local.running_group_review.as_ref() == Some(&key);
                if self.tasks_tab
                    != if running {
                        TasksTab::Running
                    } else {
                        TasksTab::Awaiting
                    }
                {
                    continue;
                }
                visual::profile_section(ui, Outline::Agent, "Ekip incelemesi", |ui| {
                    ui.strong(format!("{} · {}", request.author.data.name, room.name));
                    ui.label("Sonucu paylaşırsan bu grubun üyeleri görebilir.");
                    if let Some(quote) = &request.reply {
                        ui.label(&quote.text);
                    }
                    if let Some(text) = local.group_reviews.get(&key) {
                        ui.strong("Sohbette görünecek sonuç");
                        ui.label(text);
                        if ui.add(visual::primary(ui, "Sohbette paylaş")).clicked() {
                            self.command(Command::ShareGroupReview(selection.clone(), request.seq));
                        }
                    } else if local.running_group_review.as_ref() == Some(&key) {
                        ui.spinner();
                        ui.label("İnceleme sürüyor…");
                    } else {
                        ui.label(format!(
                            "Salt okunur · {}",
                            if local.settings.workspace.is_empty() {
                                "Önce çalışma klasörünü seç"
                            } else {
                                &local.settings.workspace
                            }
                        ));
                        ui.horizontal_wrapped(|ui| {
                            if ui
                                .add_enabled(
                                    !local.settings.workspace.is_empty(),
                                    visual::primary(ui, "İncelemeyi başlat"),
                                )
                                .clicked()
                            {
                                self.command(Command::DecideGroupReview(
                                    selection.clone(),
                                    request.seq,
                                    true,
                                ));
                            }
                            if ui.button("Reddet").clicked() {
                                self.command(Command::DecideGroupReview(
                                    selection.clone(),
                                    request.seq,
                                    false,
                                ));
                            }
                        });
                    }
                });
            }
        }
    }

    fn workspace_jobs(&mut self, ui: &mut Ui, local: &crate::session::Local) {
        use crate::session::{WorkspaceDecision, WorkspaceJobStatus};
        if !local.settings.workspace_jobs && local.jobs.is_empty() {
            ui.weak("Ajan ayarlarından Codex görevlerini etkinleştir.");
            return;
        }
        if local.jobs.is_empty() {
            ui.weak("Eşleşmiş operatör bire bir isteklerini gönderebilir; /goal kalıcı hedefleri izler.");
        }
        if self.tasks_tab == TasksTab::Awaiting
            && let Some(approval) = &local.task_approval
        {
            let (icon, title, action) = if approval.file {
                (Outline::Attachment, "Dosya paylaşımı", "Dosyayı onayla")
            } else if approval.title == "Masaüstü metin dosyası" {
                (Outline::Attachment, "Masaüstü dosyası", "Dosyayı onayla")
            } else if approval.action.starts_with("MCP araç çağrısı") {
                (Outline::Agent, "MCP araç çağrısı", "Çağrıyı onayla")
            } else if approval
                .action
                .to_lowercase()
                .contains("masaüstü görüntüsünü")
            {
                (Outline::Agent, "Ekran görüntüsü", "Görüntüyü onayla")
            } else {
                (Outline::Agent, "Pencere eylemi", "Eylemi onayla")
            };
            visual::profile_section(ui, icon, title, |ui| {
                ui.label(RichText::new(&approval.title).strong());
                ui.label(&approval.action);
                ui.horizontal_wrapped(|ui| {
                    if visual::primary_icon(ui, Outline::Check, action).clicked() {
                        self.command(Command::DecideTaskAction(approval.id, true));
                    }
                    if visual::danger_button(ui, Outline::Cross, "Reddet").clicked() {
                        self.command(Command::DecideTaskAction(approval.id, false));
                    }
                });
            });
        }
        #[cfg(any(windows, target_os = "linux"))]
        if self.tasks_tab == TasksTab::Running && local.desktop_request.is_some() {
            self.desktop_task_controls(ui, local);
            #[cfg(target_os = "linux")]
            if local
                .jobs
                .iter()
                .any(|job| job.status == WorkspaceJobStatus::Running)
            {
                ui.weak("Linux ekran görüntüleri masaüstü izin penceresi üzerinden alınır.");
            }
        }
        let jobs = local
            .jobs
            .iter()
            .rev()
            .filter(|job| {
                self.tasks_tab == tasks_tab_for(&job.status)
                    && self.focused_task.is_none_or(|id| job.id == id)
            })
            .collect::<Vec<_>>();
        if jobs.is_empty() {
            ui.label(match self.tasks_tab {
                TasksTab::Awaiting => "Onay bekleyen görev yok.",
                TasksTab::Running => "Şu anda çalışan görev yok.",
                TasksTab::History => "Görev geçmişi boş.",
            });
        }
        for job in jobs {
            ui.push_id((job.id, job.approval_round), |ui| {
                if job.continuation.is_some() {
                    ui.weak(if job.forked { "Yeni Codex görev kolu" } else { "Codex görevinin devamı" });
                }
                let requester = local.contacts.get(&job.actor)
                    .map_or("Sohbet katılımcısı", |card| card.data.name.as_str());
                ui.strong(format!("Gönderen · {requester}"));
                ui.label(&job.task);
                if job.status == WorkspaceJobStatus::Pending {
                    ui.strong(match local.settings.task_access {
                        TaskAccess::Full => "Çalıştırırsan ajan bu cihazda tam erişimle çalışabilir.",
                        _ => "Çalıştırırsan ajan bu klasörde dosyaları okuyabilir ve değiştirebilir.",
                    });
                    ui.label(job.directory.display().to_string());
                    ui.label("Sonuç, isteğin geldiği sohbete gönderilir.");
                } else if self.preferences.developer_mode {
                    ui.weak(job.directory.display().to_string());
                    ui.weak(format!("Görev kimliği · {}", job.id));
                }
                if let Some(name) = &job.attachment {
                    visual::label_icon(ui, Outline::Attachment, RichText::new(name).strong());
                    ui.weak("Görev onaylanınca ek Codex tarafından incelenebilir.");
                }
                if let Some(model) = &job.model {
                    ui.weak(format!(
                        "{} · {}",
                        model.model,
                        reasoning_label(&model.effort)
                    ));
                }
                if job.plan_only {
                    ui.weak("Salt okunur planlama");
                }
                if job.review.is_some() {
                    ui.weak("Salt okunur Git incelemesi");
                }
                if job.network {
                    ui.weak("Çalışma komutlarında ağ erişimi açık.");
                }
                if !job.skill_names.is_empty() {
                    ui.weak(format!("Beceriler · {}", job.skill_names.join(", ")));
                }
                let running = job.status == WorkspaceJobStatus::Running;
                let report = if running {
                    local.workspace_progress.as_ref()
                } else {
                    local.workspace_reports.get(&job.id).map(AsRef::as_ref)
                };
                match &job.status {
                    WorkspaceJobStatus::Pending => {
                        if job.recovery.is_some() {
                            ui.weak("Kesilen görevin geçmişi korunuyor. İzinleri yeniden seçerek devam edebilirsin.");
                        }
                        #[cfg(any(windows, target_os = "linux"))]
                        if !local.jobs.iter().any(|job| job.status == WorkspaceJobStatus::Running) {
                            ui.collapsing("Bu görevde kullanılacak pencere", |ui| {
                                self.desktop_task_controls(ui, local);
                            });
                        }
                        let advanced_id = ui.id().with("advanced-approval");
                        let mut advanced = ui.data(|data| data.get_temp::<bool>(advanced_id).unwrap_or(false));
                        if visual::work_tab(
                            ui,
                            Outline::Settings,
                            "Model, beceri ve ek izinler",
                            advanced,
                        )
                        .clicked()
                        {
                            advanced = !advanced;
                            ui.data_mut(|data| data.insert_temp(advanced_id, advanced));
                        }
                        use crate::agent::app_server::ModelChoice;
                        let model_id = ui.id().with("model-choice");
                        let mut model = ui.data(|data| data.get_temp::<Option<ModelChoice>>(model_id))
                            .unwrap_or_else(|| local.settings.task_model.clone());
                        let default_label = if job.continuation.is_some() {
                            "Önceki görev oturumunun ayarı"
                        } else {
                            "Codex varsayılanı"
                        };
                        if advanced && task_model_picker(ui, &local.task_models, default_label, &mut model) {
                            ui.data_mut(|data| data.insert_temp(model_id, model.clone()));
                        }
                        let skills = self.task_skill_picker(ui, local.task_skills.as_deref(), advanced);
                        let mcp_id = ui.id().with("task-mcp");
                        let mut mcp = ui.data(|data| data.get_temp::<bool>(mcp_id).unwrap_or_default());
                        if local.task_mcp.as_ref().is_some_and(|connections| !connections.is_empty()) {
                            if advanced && ui.checkbox(&mut mcp, "Bu görevde listedeki MCP araçlarını kullan")
                                .on_hover_text("Çalıştırma modunda her çağrı için sunucu, araç ve parametreler ayrıca onayına sunulur.")
                                .changed() {
                                ui.data_mut(|data| data.insert_temp(mcp_id, mcp));
                            }
                        } else { mcp = false; }
                        let fork_id = ui.id().with("fork-task");
                        let mut fork = false;
                        if job.can_fork() {
                            fork = ui.data(|data| data.get_temp::<bool>(fork_id).unwrap_or_default());
                            if advanced && ui.checkbox(&mut fork, "Ayrı bir kolda devam et")
                                .on_hover_text("Yeni kol alıntılanan yanıta kadarki Codex geçmişini kullanır.")
                                .changed()
                            {
                                ui.data_mut(|data| data.insert_temp(fork_id, fork));
                            }
                        }
                        let compact_id = ui.id().with("compact-before");
                        let mut compact_before = false;
                        if job.continuation.is_some() {
                            compact_before = ui.data(|data| data.get_temp::<bool>(compact_id).unwrap_or_default());
                            if advanced && ui.checkbox(&mut compact_before, "Önce Codex bağlamını sıkıştır")
                                .on_hover_text("Codex, aynı görev oturumuna devam etmeden önce önceki bağlamı özetler.")
                                .changed()
                            {
                                ui.data_mut(|data| data.insert_temp(compact_id, compact_before));
                            }
                        }
                        let search_id = ui.id().with("job-web-research");
                        let delegate_id = ui.id().with("job-delegate");
                        let mut delegate = ui.data(|data| data.get_temp::<bool>(delegate_id).unwrap_or_default());
                        if advanced && ui.checkbox(&mut delegate, "Bu görev için alt ajanlara iş devret")
                            .on_hover_text("Codex bağımsız alt işleri yerel alt ajanlara devredebilir. Aynı anda en fazla üç alt ajan çalışır. Pencere, dosya paylaşımı ve MCP işlemlerini ana ajan yürütür.")
                            .changed() { ui.data_mut(|data| data.insert_temp(delegate_id, delegate)); }
                        let network_id = ui.id().with("job-network");
                        let mut network = ui.data(|data| data.get_temp::<bool>(network_id).unwrap_or_default());
                        ui.weak(format!("Çalıştırma erişimi · {}", local.settings.task_access.label()));
                        if advanced && local.settings.task_access == TaskAccess::Workspace
                            && ui.checkbox(&mut network, "Bu görevde ağ erişimi kullan")
                            .on_hover_text("Bu görev için Codex ağ iznini açar. Ağ kısıtlamasını cihazdaki Codex sandbox'ı uygular.")
                            .changed() {
                            ui.data_mut(|data| data.insert_temp(network_id, network));
                        }
                        #[cfg(windows)]
                        if advanced && local.settings.task_access == TaskAccess::Workspace && !network {
                            ui.small("Windows'ta yerel bağlantılar erişilebilir kalabilir.");
                        }
                        let mut web_research =
                            ui.data(|data| data.get_temp::<bool>(search_id).unwrap_or(false));
                        if advanced && ui
                            .checkbox(&mut web_research, "Bu görevde web araştırmasına izin ver")
                            .on_hover_text(
                                "Arama sorguları OpenAI’nin web arama aracı tarafından işlenir.",
                            )
                            .changed()
                        {
                            ui.data_mut(|data| data.insert_temp(search_id, web_research));
                        }
                        let extras = [
                            (web_research, "web araştırması"),
                            (network || local.settings.task_access == TaskAccess::WorkspaceNetwork, "ağ erişimi"),
                            (delegate, "alt ajan"),
                            (mcp, "bağlı araçlar"),
                        ].into_iter().filter_map(|(active, label)| active.then_some(label)).collect::<Vec<_>>();
                        if !extras.is_empty() {
                            ui.label(format!("Ek izinler: {}", extras.join(", ")));
                        }
                        ui.horizontal_wrapped(|ui| {
                            for (icon, label, plan_only) in [
                                (Outline::Eye, "Yalnızca planla", true),
                                (
                                    Outline::Play,
                                    if local.settings.task_access == TaskAccess::Full {
                                        "Tam erişimle çalıştır"
                                    } else {
                                        "Bu klasörde çalıştır"
                                    },
                                    false,
                                ),
                            ] {
                                let btn = if plan_only {
                                    visual::action_button(ui, icon, label)
                                } else {
                                    visual::primary_icon(ui, icon, label)
                                };
                                if btn
                                    .on_hover_text(if plan_only {
                                        "Klasörü salt okunur incele ve plan hazırla."
                                    } else {
                                        local.settings.task_access.label()
                                    })
                                    .clicked()
                                {
                                    self.command(Command::DecideWorkspaceJob(
                                        job.id,
                                        WorkspaceDecision::Approve {
                                            web_research,
                                            network: network && !plan_only,
                                            delegate: delegate && !plan_only,
                                            model: model.clone(),
                                            plan_only,
                                            skills: skills.clone(),
                                            compact_before,
                                            fork,
                                            mcp: mcp && !plan_only,
                                        },
                                    ));
                                }
                            }
                            if visual::danger_button(ui, Outline::Cross, "Reddet").clicked() {
                                self.command(Command::DecideWorkspaceJob(
                                    job.id,
                                    WorkspaceDecision::Reject,
                                ));
                            }
                        });
                        if advanced && let Some(target) = task_review_picker(ui) {
                            self.command(Command::DecideWorkspaceJob(
                                job.id,
                                WorkspaceDecision::Review { model, target },
                            ));
                        }
                    }
                    WorkspaceJobStatus::Running => {
                        if job.web_research {
                            ui.weak("Web araştırmasına izin verildi.");
                        }
                        if let Some(progress) = report {
                            use crate::agent::app_server::StepState;
                            if !progress.message.is_empty() {
                                ui.weak(&progress.message);
                            }
                            for query in &progress.web_queries {
                                ui.weak(format!("Web araması · {query}"));
                            }
                            for step in &progress.steps {
                                let text = match step.state {
                                    StepState::Pending => "Bekliyor",
                                    StepState::Running => "Sürüyor",
                                    StepState::Complete => "Tamamlandı",
                                };
                                ui.label(format!("{text} · {}", step.title));
                            }
                        }
                        if visual::danger_button(ui, Outline::Stop, "Görevi durdur").clicked() {
                            self.command(Command::CancelWorkspaceJob(job.id));
                        }
                    }
                    WorkspaceJobStatus::Complete => {
                        let pending = local.hosts.get(&job.selection.host).and_then(|link| {
                            link.queue.iter().find(|item| item.draft.id == job.id)
                        });
                        if let Some(pending) = pending {
                            ui.weak("Sonuç gönderim kuyruğunda.");
                            if let Some(error) = &pending.error {
                                ui.label(RichText::new(error).color(visual::INVALID));
                                if ui.button("Yeniden dene").clicked() {
                                    self.command(Command::Retry(job.selection.clone(), job.id));
                                }
                            }
                            if pending.binary.is_some()
                                && let Some(session) = &self.session
                            {
                                if let Some((offset, total)) = session.transfer_progress(job.id) {
                                    ui.add(
                                        egui::ProgressBar::new(offset as f32 / total as f32)
                                            .show_percentage(),
                                    );
                                }
                                if ui.button("Dosya gönderimini iptal et").clicked() {
                                    session.cancel_transfer(job.selection.clone(), job.id);
                                }
                            }
                        } else if local.hosts.get(&job.selection.host).is_some_and(|link| {
                            link.messages
                                .values()
                                .any(|message| message.client_id == job.id)
                        }) {
                            ui.weak("Sonuç gönderildi.");
                        } else {
                            ui.weak("Gönderim sona erdi.");
                        }
                    }
                    WorkspaceJobStatus::Rejected => {
                        ui.weak("Reddedildi.");
                    }
                    WorkspaceJobStatus::Cancelled => {
                        ui.weak("Durduruldu.");
                        if ui.button(if job.recovery.is_some() { "Devamı onaya al" } else { "Yeniden onaya al" }).clicked() {
                            self.command(Command::RetryWorkspaceJob(job.id));
                        }
                    }
                    WorkspaceJobStatus::Failed(error) => {
                        ui.label(RichText::new("Görev tamamlanamadı.").color(visual::INVALID));
                        if self.preferences.developer_mode {
                            ui.collapsing("Hata ayrıntısı", |ui| { ui.monospace(error); });
                        }
                        if ui.button(if job.recovery.is_some() { "Devamı onaya al" } else { "Yeniden onaya al" }).clicked() {
                            self.command(Command::RetryWorkspaceJob(job.id));
                        }
                    }
                }
                if let Some(report) = report.filter(|report| !report.agents.is_empty()) {
                    egui::CollapsingHeader::new("Alt ajanlar").default_open(true).show(ui, |ui| {
                        for agent in &report.agents {
                            let state = match agent.state.as_str() {
                                "started" | "resumed" => if running { "Çalışıyor" } else { "Son durum alınamadı" },
                                "completed" => "Tamamlandı",
                                "interrupted" => "Kesildi",
                                "closed" => "Kapatıldı",
                                _ => "Durum güncellendi",
                            };
                            visual::label_icon(ui, Outline::Agent, RichText::new(format!("{} · {state}", agent.name)).strong());
                            if let Some(model) = &agent.model {
                                ui.weak(format!("{} · {}", model, agent.effort.as_deref().map(reasoning_label).unwrap_or("Varsayılan")));
                            }
                        }
                    });
                }
                if !self.preferences.developer_mode && report.is_some_and(|report| report.commands.iter().any(|cmd| {
                    use crate::agent::app_server::CommandState;
                    matches!(cmd.state, CommandState::Failed) || cmd.exit.is_some_and(|code| code != 0)
                })) {
                    ui.weak("Görevde en az bir adım başarısız oldu.");
                }
                if self.preferences.developer_mode
                    && let Some(report) = report.filter(|report| !report.commands.is_empty()) {
                    use crate::agent::app_server::CommandState;
                    egui::CollapsingHeader::new("Komut etkinliği").show(ui, |ui| {
                        for command in &report.commands {
                            let status = match (command.state, command.exit) {
                                (CommandState::Running, _) if running => "Çalışıyor",
                                (CommandState::Running, _) => "Sonuç alınamadı",
                                (CommandState::Complete, Some(exit)) if exit != 0 => "Başarısız",
                                (CommandState::Complete, _) => "Tamamlandı",
                                (CommandState::Failed, _) => "Başarısız",
                                (CommandState::Declined, _) => "Reddedildi",
                            };
                            let title = match command.exit {
                                Some(code) => format!("{status} · Çıkış kodu {code}"),
                                None => status.into(),
                            };
                            egui::CollapsingHeader::new(format!(
                                "{title} · {}",
                                short(&command.command, 80)
                            ))
                            .id_salt(&command.id)
                            .show(ui, |ui| {
                                ui.label(RichText::new(&command.command).monospace().strong());
                                if !command.output.is_empty() {
                                    ScrollArea::vertical().max_height(160.).show(ui, |ui| {
                                        ui.label(RichText::new(&command.output).monospace());
                                    });
                                }
                                if command.truncated {
                                    ui.weak("Çıktının ilk 4 KiB’ı gösteriliyor.");
                                }
                            });
                        }
                    });
                }
                if let Some(diff) = report.and_then(|report| report.diff.as_ref()) {
                    egui::CollapsingHeader::new("Dosya değişikliklerini incele").show(ui, |ui| {
                        if diff.truncated {
                            ui.weak("Önizleme ilk 64 KiB ile sınırlı.");
                        }
                        let lines: Vec<_> = diff.body.lines().collect();
                        let line_height = ui.text_style_height(&egui::TextStyle::Monospace);
                        ScrollArea::both()
                            .max_height(250.)
                            .auto_shrink([false, true])
                            .show_rows(ui, line_height, lines.len(), |ui, rows| {
                                for line in &lines[rows] {
                                    let text = RichText::new(*line).monospace();
                                    let text =
                                        if line.starts_with("diff ") || line.starts_with("@@") {
                                            text.strong()
                                        } else if line.starts_with('+') {
                                            text.color(Color32::from_rgb(151, 224, 172))
                                        } else if line.starts_with('-') {
                                            text.color(visual::INVALID)
                                        } else {
                                            text
                                        };
                                    ui.add(egui::Label::new(text).extend());
                                }
                            });
                    });
                }
                if report.is_some_and(|report| report.context_compacted) {
                    ui.weak("Codex bağlamı sıkıştırıldı.");
                }
                if self.preferences.developer_mode
                    && let Some(usage) = report.and_then(|report| report.usage.as_ref()) {
                    egui::CollapsingHeader::new("Token kullanımı").show(ui, |ui| {
                        ui.label(format!("Oturum toplamı · {}", usage.total.total_tokens));
                        ui.weak(format!("Girdi · {} · Önbellekten · {}", usage.total.input_tokens, usage.total.cached_input_tokens));
                        ui.weak(format!("Çıktı · {} · Düşünme · {}", usage.total.output_tokens, usage.total.reasoning_output_tokens));
                        ui.weak(format!("Son model çağrısı · {} token", usage.last.total_tokens));
                        if let Some(window) = usage.model_context_window.filter(|limit| *limit > 0) {
                            ui.weak(format!("Model bağlam kapasitesi · {window} token"));
                        }
                    });
                }
                ui.separator();
            });
        }
    }

    fn mcp_setup(&mut self, ui: &mut Ui) {
        ui.collapsing("Yeni MCP bağlantısı", |ui| {
            field(ui, "Bağlantı adı", &mut self.mcp_form.name, "ör. rea");
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.mcp_form.remote, false, "Yerel program");
                ui.selectable_value(&mut self.mcp_form.remote, true, "Sunucu adresi");
            });
            if self.mcp_form.remote {
                field(ui, "MCP adresi", &mut self.mcp_form.url, "https://sunucu.example/mcp");
                ui.weak("OAuth destekleyen bağlantılarda araç listesinden tarayıcıda giriş yapabilirsin.");
            } else {
                field(ui, "Program", &mut self.mcp_form.command, "Programın tam yolu veya komut adı");
                #[cfg(any(windows, target_os = "linux"))]
                if ui.small_button("Program seç").clicked()
                    && let Some(path) = rfd::FileDialog::new().set_title("MCP programını seç").pick_file()
                { self.mcp_form.command = path.to_string_lossy().into_owned(); }
                ui.label("Argümanlar · her satıra bir tane");
                ui.add(egui::TextEdit::multiline(&mut self.mcp_form.args).desired_rows(3).desired_width(f32::INFINITY).hint_text("--port\n8080"));
                ui.weak("Program, bağlantıları listelediğinde başlatılır. Argümanları tırnak içine alma.");
            }
            let filled = !self.mcp_form.name.trim().is_empty() && if self.mcp_form.remote { !self.mcp_form.url.trim().is_empty() } else { !self.mcp_form.command.trim().is_empty() };
            if ui.add_enabled(filled, egui::Button::new("Bağlantıyı kaydet")).clicked() {
                use crate::agent::app_server::{McpSetup, McpTransport};
                let transport = if self.mcp_form.remote {
                    McpTransport::Http { url: self.mcp_form.url.trim().to_owned() }
                } else {
                    McpTransport::Stdio {
                        command: self.mcp_form.command.trim().to_owned(),
                        args: self.mcp_form.args.lines().filter(|line| !line.is_empty()).map(str::to_owned).collect(),
                    }
                };
                self.command(Command::AddTaskMcp(McpSetup { name: self.mcp_form.name.trim().to_owned(), transport }));
            }
        });
    }

    fn task_skill_picker(
        &mut self,
        ui: &mut Ui,
        skills: Option<&[crate::agent::app_server::TaskSkill]>,
        visible: bool,
    ) -> Vec<std::path::PathBuf> {
        let id = ui.id().with("task-skills");
        let mut selected = ui
            .data(|data| data.get_temp::<Vec<std::path::PathBuf>>(id))
            .unwrap_or_default();
        selected.retain(|path| {
            skills.is_some_and(|skills| skills.iter().any(|skill| skill.path == *path))
        });
        if !visible {
            return selected;
        }
        let title = if selected.is_empty() {
            "Codex becerileri".into()
        } else {
            format!("Codex becerileri · {} seçildi", selected.len())
        };
        egui::CollapsingHeader::new(title)
            .id_salt("skill-picker")
            .show(ui, |ui| {
                if ui
                    .button(if skills.is_some() {
                        "Becerileri yenile"
                    } else {
                        "Becerileri yükle"
                    })
                    .clicked()
                {
                    self.command(Command::LoadTaskSkills);
                }
                if let Some(skills) = skills {
                    if skills.is_empty() {
                        ui.weak("Bu klasör için etkin beceri bulunamadı.");
                    }
                    for skill in skills {
                        let active = selected.iter().position(|path| *path == skill.path);
                        let mut checked = active.is_some();
                        ui.push_id(&skill.path, |ui| {
                            let scope = match skill.scope.as_str() {
                                "repo" => "Proje",
                                "user" => "Kişisel",
                                "system" => "Sistem",
                                "admin" => "Yönetici",
                                other => other,
                            };
                            if ui
                                .checkbox(&mut checked, format!("{} · {scope}", skill.name))
                                .on_hover_text(&skill.description)
                                .changed()
                            {
                                if let Some(index) = active {
                                    selected.remove(index);
                                }
                                if checked {
                                    selected.push(skill.path.clone());
                                }
                            }
                        });
                    }
                }
                ui.weak("Seçimler yalnızca bu görevin planlama veya çalıştırma adımına eklenir.");
            });
        ui.data_mut(|data| data.insert_temp(id, selected.clone()));
        selected
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn desktop_task_controls(&mut self, ui: &mut Ui, local: &crate::session::Local) {
        #[cfg(target_os = "linux")]
        if !crate::agent::window_tools::is_native_x11_session() {
            return;
        }
        ui.add_space(8.);
        visual::profile_section(ui, Outline::Agent, "Pencere araçları", |ui| {
            let running = local
                .jobs
                .iter()
                .any(|job| job.status == crate::session::WorkspaceJobStatus::Running);
            let request = local.desktop_request.as_ref();
            let target = if running {
                local.desktop_active.as_ref()
            } else {
                local.desktop_target.as_ref()
            };
            if let Some(request) = request {
                ui.label(RichText::new("Codex pencere seçmeni istiyor").strong());
                ui.label(&request.reason);
            } else if running {
                if let Some(target) = target {
                    ui.label(&target.title);
                }
                ui.weak("Pencere eylemi istenirse burada onay isteyecek.");
                return;
            }
            let title =
                target.map_or_else(|| "Pencere seç…".into(), |target| short(&target.title, 31));
            egui::ComboBox::from_id_salt("desktop-task-target")
                .selected_text(title)
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    if request.is_none()
                        && ui
                            .selectable_label(target.is_none(), "Pencere kullanma")
                            .clicked()
                    {
                        self.command(Command::SetDesktopTarget(None));
                    }
                    let windows = crate::agent::window_tools::windows();
                    if windows.is_empty() {
                        ui.weak("Uygun, açık pencere bulunamadı.");
                    }
                    for window in windows {
                        if ui
                            .selectable_label(target == Some(&window), short(&window.title, 55))
                            .on_hover_text(&window.title)
                            .clicked()
                        {
                            self.command(match request {
                                Some(request) => {
                                    Command::DecideDesktopTarget(request.id, Some(window))
                                }
                                None => Command::SetDesktopTarget(Some(window)),
                            });
                        }
                    }
                });
            if let Some(request) = request {
                ui.weak("Ekran görüntüsü ve giriş işlemleri ayrıca onay ister.");
                if ui.button("Pencere isteğini reddet").clicked() {
                    self.command(Command::DecideDesktopTarget(request.id, None));
                }
            } else {
                ui.weak("Seçim sıradaki görev içindir. Her pencere eylemi ayrı onay ister.");
                ui.weak("Onaylanan görüntüler Codex görev geçmişine girebilir.");
            }
        });
        ui.add_space(8.);
    }
}

fn right_drawer(
    ctx: &UiContext,
    role: Role,
    id: &'static str,
    icon: Outline,
    title: &str,
    contents: impl FnOnce(&mut Ui),
) -> bool {
    let width = (ctx.available_rect().width() * 0.42).min(306.);
    egui::SidePanel::right(id)
        .exact_width(width)
        .resizable(false)
        .frame(
            Frame::new()
                .fill(visual::palette(role).panel)
                .inner_margin(14),
        )
        .show(ctx, |ui| {
            let mut close = false;
            ui.horizontal(|ui| {
                visual::label_icon(ui, icon, RichText::new(title).size(16.).strong());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = visual::rail_button(ui, Outline::Cross, "Kapat", false).clicked();
                });
            });
            ui.separator();
            ui.add_space(10.);
            ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, contents);
            close
        })
        .inner
}

impl eframe::App for App {
    fn update(&mut self, ctx: &UiContext, _frame: &mut eframe::Frame) {
        #[cfg(windows)]
        {
            if self.paste_hook.is_none() {
                self.paste_hook = paste::NativePaste::install(_frame);
            }
            self.paste_pressed = self
                .paste_hook
                .as_ref()
                .is_some_and(paste::NativePaste::take);
        }
        self.update_view(ctx);
        if ctx.input(|input| input.viewport().close_requested()) {
            self.save_preferences();
            if self.settings_dirty {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.notice =
                    "Kaydedilmemiş ayarlar var. Ayarları kontrol edip yeniden kapat.".into();
            } else if let Err(error) = self.launch_background() {
                ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
                self.notice = format!("Arka plan alımı başlatılamadı. {error:#}");
                self.notice_until = None;
            } else {
                return;
            }
        }
        self.show_notice(ctx);
        if self.identity.is_none() {
            self.viewer.close();
            self.viewer_source = None;
            self.login(ctx);
            #[cfg(windows)]
            taskbar::update(&mut self.taskbar_icon, _frame, self.role);
            return;
        }
        #[cfg(windows)]
        taskbar::update(&mut self.taskbar_icon, _frame, self.role);
        self.navigation(ctx);
        if self.identity.is_none() {
            ctx.request_repaint();
            return;
        }
        self.chat_dialogs(ctx);
        if self.identity.is_none() {
            ctx.request_repaint();
            return;
        }
        self.chat_profile_panel(ctx);
        self.workspace(ctx);
        self.close_offline_overlays();
        if self.viewer.is_open() {
            self.viewer.show(ctx);
            if !self.viewer.is_open() {
                self.viewer_source = None;
            }
        }
        self.save_preferences();
        ctx.request_repaint_after(Duration::from_millis(180));
    }
}

fn local_invitations() -> Option<PathBuf> {
    ProjectDirs::from("org", "ChatOid", "ChatOid")
        .map(|dirs| dirs.data_local_dir().join("local-invitations"))
}

fn machine_name() -> String {
    #[cfg(windows)]
    return std::env::var("COMPUTERNAME").unwrap_or_default();
    #[cfg(not(windows))]
    return std::process::Command::new("hostname")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default();
}

fn default_origin(provider: AgentProvider) -> AgentOrigin {
    let mut device = crate::session::device_summary();
    for value in [
        &mut device.system,
        &mut device.architecture,
        &mut device.processor,
        &mut device.memory,
    ] {
        if value == "Belirtilmedi" {
            value.clear();
        }
    }
    AgentOrigin {
        provider,
        machine: machine_name(),
        device,
    }
}

fn agent_origin_fields(ui: &mut Ui, profile: &mut AgentProfile) -> Vec<egui::Response> {
    let origin = profile
        .origin
        .get_or_insert_with(|| default_origin(AgentProvider::Codex));
    let previous = origin.provider;
    egui::ComboBox::from_id_salt("agent-provider")
        .selected_text(origin.provider.name())
        .show_ui(ui, |ui| {
            for provider in [
                AgentProvider::Codex,
                AgentProvider::Antigravity,
                AgentProvider::ClaudeCode,
            ] {
                ui.selectable_value(&mut origin.provider, provider, provider.name());
            }
        });
    if previous != origin.provider || profile.model.is_empty() {
        profile.model = origin.provider.name().into();
    }
    ui.strong(origin.name());
    let mut fields = Vec::new();
    ui.columns(2, |columns| {
        let [left, right] = columns else {
            unreachable!()
        };
        fields.push(required_agent_input(
            left,
            "Model adı",
            "ör. GPT-6.2 Sol",
            &mut profile.model,
        ));
        fields.push(required_agent_input(
            left,
            "İşletim sistemi",
            "ör. Windows 11",
            &mut origin.device.system,
        ));
        fields.push(required_agent_input(
            left,
            "İşlemci",
            "İşlemci bilgisi",
            &mut origin.device.processor,
        ));
        fields.push(required_agent_input(
            right,
            "Cihaz adı",
            "ör. Y",
            &mut origin.machine,
        ));
        fields.push(required_agent_input(
            right,
            "Mimari",
            "ör. x86_64",
            &mut origin.device.architecture,
        ));
        fields.push(required_agent_input(
            right,
            "Bellek",
            "ör. 32 GiB",
            &mut origin.device.memory,
        ));
    });
    fields.push(required_agent_input(
        ui,
        "Ajan ne yapacak?",
        "ör. Kurulumu doğrula",
        &mut profile.duty,
    ));
    fields
}

fn profile_value(ui: &mut Ui, label: &str, value: &str) {
    ui.label(RichText::new(label).size(11.).color(MUTED));
    ui.add(egui::Label::new(RichText::new(value).size(13.).color(INK)).wrap());
    ui.add_space(3.);
}

fn tasks_tab_for(status: &crate::session::WorkspaceJobStatus) -> TasksTab {
    use crate::session::WorkspaceJobStatus;
    match status {
        WorkspaceJobStatus::Pending => TasksTab::Awaiting,
        WorkspaceJobStatus::Running => TasksTab::Running,
        _ => TasksTab::History,
    }
}

fn connection_help(link: &Link) -> &'static str {
    if link.certificate_rejected {
        "Bağlantıyı doğrulayamadık. Sohbeti açan kişiden yeni bir bağlantı iste."
    } else {
        "Şu anda bağlanamıyoruz. Sohbeti açan kişinin ChatOid uygulaması açık mı?"
    }
}

fn show_device(ui: &mut Ui, device: &crate::protocol::DeviceSummary) {
    ui.heading("Cihaz özeti");
    ui.label(format!("{} · {}", device.system, device.architecture));
    ui.label(format!("{} · {}", device.processor, device.memory));
}

fn auth_input(ui: &mut Ui, label: &str, placeholder: &str, value: &mut String) -> egui::Response {
    let icon = match label {
        ".key dosyası (isteğe bağlı)" => Outline::Lock,
        "Model adı" => Outline::Agent,
        "Ajan ne yapacak?" => Outline::Chat,
        _ => Outline::People,
    };
    visual::label_icon(ui, icon, RichText::new(label).strong());
    ui.add_sized(
        [ui.available_width(), 41.],
        visual::auth_text(ui, value, placeholder),
    )
}

fn required_agent_input(
    ui: &mut Ui,
    label: &str,
    hint: &str,
    value: &mut String,
) -> egui::Response {
    ui.horizontal(|ui| {
        ui.label(RichText::new(label).strong());
        ui.label(RichText::new("*").color(visual::palette(Role::Agent).accent));
    });
    ui.add_sized(
        [ui.available_width(), 36.],
        visual::auth_text(ui, value, hint)
            .horizontal_align(Align::Min)
            .margin(egui::Margin::symmetric(10, 4)),
    )
}

fn field(ui: &mut Ui, label: &str, value: &mut String, placeholder: &str) -> bool {
    let icon = match label {
        "Kullanıcı adıyla ara" => Outline::Search,
        "IP adresi ve port" => Outline::Host,
        "Grup adı" => Outline::People,
        _ => Outline::Link,
    };
    visual::label_icon(ui, icon, RichText::new(label).size(13.).strong());
    ui.add_sized(
        [ui.available_width(), 36.],
        egui::TextEdit::singleline(value)
            .hint_text(RichText::new(placeholder).color(MUTED))
            .vertical_align(Align::Center)
            .margin(egui::Margin::symmetric(10, 5)),
    )
    .changed()
}
fn task_review_picker(ui: &mut Ui) -> Option<crate::agent::app_server::ReviewTarget> {
    use crate::agent::app_server::ReviewTarget;
    egui::CollapsingHeader::new("Kod incelemesi")
        .show(ui, |ui| {
            const TARGETS: [&str; 3] = [
                "Kaydedilmemiş değişiklikler",
                "Temel dalla karşılaştır",
                "Bir commit seç",
            ];
            let state = ui.id().with("git-review-target");
            let (mut kind, mut reference) = ui
                .data(|data| data.get_temp::<(usize, String)>(state))
                .unwrap_or_default();
            egui::ComboBox::from_id_salt("git-target")
                .selected_text(TARGETS[kind])
                .show_ui(ui, |ui| {
                    for (index, label) in TARGETS.iter().enumerate() {
                        if ui.selectable_value(&mut kind, index, *label).clicked() {
                            reference.clear();
                        }
                    }
                });
            if kind != 0 {
                ui.add(
                    egui::TextEdit::singleline(&mut reference).hint_text(if kind == 1 {
                        "ör. main"
                    } else {
                        "Commit kimliği"
                    }),
                );
            }
            let target = match kind {
                1 => ReviewTarget::BaseBranch {
                    branch: reference.trim().into(),
                },
                2 => ReviewTarget::Commit {
                    sha: reference.trim().into(),
                },
                _ => ReviewTarget::UncommittedChanges,
            };
            ui.data_mut(|data| data.insert_temp(state, (kind, reference)));
            ui.add_enabled(target.valid(), egui::Button::new("İncelemeyi başlat"))
                .clicked()
                .then_some(target)
        })
        .body_returned
        .flatten()
}

fn task_access_picker(ui: &mut Ui, access: &mut TaskAccess) {
    ui.label("Görev erişimi");
    egui::ComboBox::from_id_salt("task-access")
        .selected_text(access.label())
        .show_ui(ui, |ui| {
            for (level, description) in [
                (
                    TaskAccess::Workspace,
                    "Yazma işlemleri çalışma klasörüyle sınırlı.",
                ),
                (
                    TaskAccess::WorkspaceNetwork,
                    "Ağ açık, yazma işlemleri çalışma klasörüyle sınırlı.",
                ),
                (
                    TaskAccess::Full,
                    "Uygulamanın Windows hesabıyla erişebildiği dosyalar ve ağ.",
                ),
            ] {
                ui.selectable_value(access, level, level.label())
                    .on_hover_text(description);
            }
        });
}

fn task_model_picker(
    ui: &mut Ui,
    models: &[crate::agent::app_server::CatalogModel],
    default_label: &str,
    selected: &mut Option<crate::agent::app_server::ModelChoice>,
) -> bool {
    use crate::agent::app_server::ModelChoice;
    let original = selected.clone();
    let selected_name = selected.as_ref().and_then(|choice| {
        models
            .iter()
            .find(|model| model.model == choice.model)
            .map(|model| model.display_name.as_str())
    });
    ui.label("Görev modeli");
    egui::ComboBox::from_id_salt("task-model")
        .selected_text(
            selected_name
                .or_else(|| selected.as_ref().map(|choice| choice.model.as_str()))
                .unwrap_or(default_label),
        )
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(selected.is_none(), default_label)
                .clicked()
            {
                *selected = None;
            }
            for model in models {
                let active = selected
                    .as_ref()
                    .is_some_and(|choice| choice.model == model.model);
                if ui.selectable_label(active, &model.display_name).clicked() && !active {
                    *selected = Some(ModelChoice {
                        model: model.model.clone(),
                        effort: model.default_reasoning_effort.clone(),
                    });
                }
            }
        });
    if let Some(choice) = selected {
        ui.label("Düşünme düzeyi");
        egui::ComboBox::from_id_salt("task-effort")
            .selected_text(reasoning_label(&choice.effort))
            .show_ui(ui, |ui| {
                if let Some(model) = models.iter().find(|model| model.model == choice.model) {
                    for effort in &model.supported_reasoning_efforts {
                        let value = &effort.reasoning_effort;
                        ui.selectable_value(
                            &mut choice.effort,
                            value.clone(),
                            reasoning_label(value),
                        );
                    }
                } else {
                    ui.weak("Düzeyi değiştirmek için model listesini yükle.");
                }
            });
    }
    *selected != original
}

fn reasoning_label(effort: &str) -> &str {
    match effort {
        "none" => "Kapalı",
        "minimal" => "En düşük",
        "low" => "Düşük",
        "medium" => "Orta",
        "high" => "Yüksek",
        "xhigh" => "Çok yüksek",
        "max" => "Azami",
        value => value,
    }
}

fn short(text: &str, limit: usize) -> String {
    let line = text.lines().next().unwrap_or_default();
    let mut preview: String = line.chars().take(limit).collect();
    if preview.len() < line.len() || line.len() < text.len() {
        preview.push('…');
    }
    preview
}
fn time(epoch: i64) -> String {
    let date = local_time(epoch);
    format!("{:02}:{:02}", date.hour(), date.minute())
}

fn local_time(epoch: i64) -> ::time::OffsetDateTime {
    let date = ::time::OffsetDateTime::from_unix_timestamp(epoch)
        .unwrap_or(::time::OffsetDateTime::UNIX_EPOCH);
    match ::time::UtcOffset::local_offset_at(date) {
        Ok(offset) => date.to_offset(offset),
        Err(_) => date,
    }
}

fn calendar_date(epoch: i64) -> String {
    let date = local_time(epoch);
    format!(
        "{:02}.{:02}.{:04}",
        date.day(),
        u8::from(date.month()),
        date.year()
    )
}

fn day_label(epoch: i64) -> String {
    match (local_time(crate::protocol::now()).date() - local_time(epoch).date()).whole_days() {
        0 => "Bugün".into(),
        1 => "Dün".into(),
        _ => calendar_date(epoch),
    }
}

fn file_size(bytes: usize) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    }
}

fn message_web_links(text: &str) -> Vec<reqwest::Url> {
    let mut urls = Vec::new();
    for (start, _) in text.match_indices("https://") {
        let value = text[start..]
            .split(|ch: char| ch.is_whitespace() || matches!(ch, ')' | ']' | '>' | '"' | '`'))
            .next()
            .unwrap_or_default();
        let value = value.trim_end_matches(['.', ',', ';']);
        if value.len() <= 400
            && let Ok(url) = reqwest::Url::parse(value)
            && url.host_str().is_some()
            && url.username().is_empty()
            && url.password().is_none()
            && !urls.contains(&url)
        {
            urls.push(url);
            if urls.len() == 5 {
                break;
            }
        }
    }
    urls
}

fn mention_query(text: &str) -> Option<(usize, &str)> {
    let start = text.rfind('@')?;
    let query = &text[start + 1..];
    if !text[..start]
        .chars()
        .next_back()
        .is_some_and(|c| c.is_alphanumeric() || c == '_')
        && query.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
    {
        Some((start, query))
    } else {
        None
    }
}

struct SlashCommandSuggestion {
    command: &'static str,
    description: &'static str,
    icon: Outline,
}

fn slash_command_token(draft: &str, cursor: usize) -> Option<(usize, usize, String)> {
    let chars = draft.chars().collect::<Vec<_>>();
    let cursor = cursor.min(chars.len());
    let start = chars[..cursor].iter().rposition(|ch| *ch == '/')?;
    if start > 0 && !chars[start - 1].is_whitespace() {
        return None;
    }
    if chars[start..cursor].iter().any(|ch| ch.is_whitespace()) {
        return None;
    }
    let end = start
        + chars[start..]
            .iter()
            .position(|ch| ch.is_whitespace())
            .unwrap_or(chars.len() - start);
    Some((start, end, chars[start..cursor].iter().collect()))
}

fn replace_slash_token(draft: &str, start: usize, end: usize, command: &str) -> (String, usize) {
    let byte_at = |char_index: usize| {
        draft
            .char_indices()
            .nth(char_index)
            .map_or(draft.len(), |(byte, _)| byte)
    };
    let start_byte = byte_at(start);
    let end_byte = byte_at(end);
    let add_space = end == draft.chars().count();
    let insertion = if add_space {
        format!("{command} ")
    } else {
        command.to_owned()
    };
    let caret = start + insertion.chars().count();
    let mut result = String::with_capacity(draft.len() + insertion.len());
    result.push_str(&draft[..start_byte]);
    result.push_str(&insertion);
    result.push_str(&draft[end_byte..]);
    (result, caret)
}

fn consume_mode_slash_token(draft: &str, start: usize, end: usize) -> (String, usize) {
    let byte_at = |char_index: usize| {
        draft
            .char_indices()
            .nth(char_index)
            .map_or(draft.len(), |(byte, _)| byte)
    };
    let start_byte = byte_at(start);
    let mut end_byte = byte_at(end);
    // Remove the command's separator too, preserving surrounding prose.
    if draft[end_byte..].starts_with(' ') {
        end_byte += 1;
    }
    let mut result = String::with_capacity(draft.len());
    result.push_str(&draft[..start_byte]);
    result.push_str(&draft[end_byte..]);
    let caret = start.min(result.chars().count());
    (result, caret)
}

fn loop_interval_label(seconds: u64) -> String {
    match seconds {
        10 => "10 sn".into(),
        1800 => "30 dk".into(),
        3600 => "1 saat".into(),
        86400 => "1 gün".into(),
        _ => format!("{seconds} sn"),
    }
}

fn slash_mode(query: &str) -> Option<crate::protocol::MessageMode> {
    match query {
        "/goal" => Some(crate::protocol::MessageMode::Goal),
        "/loop" => Some(crate::protocol::MessageMode::Loop {
            interval_seconds: 60 * 60,
        }),
        _ => None,
    }
}

// A complete command at the start of the draft still selects its mode even
// after the caret has moved into the task text (including pasted drafts).
fn leading_slash_mode(draft: &str) -> Option<(usize, usize, MessageMode)> {
    use crate::session::automation::parse_interval;
    let trimmed = draft.trim_start();
    let token = trimmed.split_whitespace().next()?;
    let mut mode = slash_mode(token)?;
    let start = draft[..draft.len() - trimmed.len()].chars().count();
    let mut end = start + token.chars().count();
    if matches!(mode, MessageMode::Loop { .. }) {
        let suffix = &trimmed[token.len()..];
        let interval = suffix.trim_start();
        if let Some(value) = interval.split_whitespace().next()
            && let Ok(interval_seconds) = parse_interval(value)
        {
            end += suffix[..suffix.len() - interval.len()].chars().count() + value.chars().count();
            mode = MessageMode::Loop { interval_seconds };
        }
    }
    Some((start, end, mode))
}

fn is_automation_management(draft: &str) -> bool {
    use crate::session::automation::{AutomationCommand, parse};
    if !draft.trim_start().starts_with('/') || draft.trim() == "/loop" {
        return false;
    }
    matches!(
        parse(draft),
        Ok(Some(
            AutomationCommand::GoalStatus
                | AutomationCommand::GoalStop
                | AutomationCommand::GoalResume
                | AutomationCommand::LoopList
                | AutomationCommand::LoopStop { .. }
        ))
    )
}

fn set_composer_cursor(ctx: &UiContext, id: egui::Id, cursor: usize) {
    let mut state = egui::TextEdit::load_state(ctx, id).unwrap_or_default();
    state
        .cursor
        .set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(cursor),
        )));
    state.store(ctx, id);
}

fn slash_command_suggestions(query: &str) -> Vec<&'static SlashCommandSuggestion> {
    static COMMANDS: [SlashCommandSuggestion; 2] = [
        SlashCommandSuggestion {
            command: "/loop",
            description: "Tekrarlanan bir çalışma planla",
            icon: Outline::Loop,
        },
        SlashCommandSuggestion {
            command: "/goal",
            description: "Kalıcı bir hedefi izle",
            icon: Outline::Goal,
        },
    ];
    if !query.starts_with('/') || query.chars().any(char::is_whitespace) {
        return Vec::new();
    }
    COMMANDS
        .iter()
        .filter(|command| command.command.starts_with(query))
        .collect()
}

fn mention_body<'a>(
    body: &str,
    room: &'a Room,
    accent: Color32,
) -> (
    egui::text::LayoutJob,
    Vec<(std::ops::Range<usize>, &'a Card)>,
) {
    let mut job = egui::text::LayoutJob::default();
    let mut tags = Vec::new();
    let plain = egui::TextFormat::simple(egui::FontId::proportional(14.), INK);
    let tagged = egui::TextFormat::simple(egui::FontId::proportional(14.), accent);
    let mut previous = 0;
    for range in mention_ranges(body) {
        let handle = &body[range.start + 1..range.end];
        if let Some(member) = room
            .members
            .iter()
            .find(|member| member.data.handle.eq_ignore_ascii_case(handle))
        {
            job.append(&body[previous..range.start], 0., plain.clone());
            let start = job.text.chars().count();
            let label = if member.data.role == Role::Agent {
                member.data.name.clone()
            } else {
                format!("@{}", member.data.name)
            };
            job.append(&label, 0., tagged.clone());
            tags.push((start..job.text.chars().count(), member));
            previous = range.end;
        }
    }
    job.append(&body[previous..], 0., plain);
    (job, tags)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DeliveryStatus {
    Sent,
    Delivered,
    Read,
}

impl DeliveryStatus {
    fn label(self) -> &'static str {
        match self {
            Self::Sent => "Gönderildi",
            Self::Delivered => "Teslim edildi",
            Self::Read => "Okundu",
        }
    }

    fn checks(self) -> u8 {
        if self == Self::Sent { 1 } else { 2 }
    }
}

fn delivery_status(message: &Message, receipts: &[Receipt]) -> DeliveryStatus {
    let mut matching = receipts
        .iter()
        .filter(|receipt| receipt.room == message.room && receipt.joined_after < message.seq)
        .peekable();
    if matching.peek().is_none() {
        return DeliveryStatus::Sent;
    }
    let mut all_read = true;
    for receipt in matching {
        if receipt.delivered < message.seq && receipt.read < message.seq {
            return DeliveryStatus::Sent;
        }
        all_read &= receipt.read >= message.seq;
    }
    if all_read {
        DeliveryStatus::Read
    } else {
        DeliveryStatus::Delivered
    }
}

#[cfg(test)]
mod visual_tests {
    use super::*;

    #[test]
    fn notice_duration_scales_and_is_bounded() {
        assert_eq!(notice_duration("ok"), Duration::from_secs(2));
        assert!(notice_duration(&"uzun ".repeat(20)) > notice_duration("ok"));
        assert_eq!(
            notice_duration(&"uzun ".repeat(100)),
            Duration::from_secs(9)
        );
    }

    #[test]
    fn notice_progress_fills_at_start_and_narrows_to_expiry() {
        let duration = Duration::from_secs(8);
        assert_eq!(notice_remaining_fraction(duration, duration), 1.);
        assert_eq!(
            notice_remaining_fraction(Duration::from_secs(4), duration),
            0.5
        );
        assert_eq!(notice_remaining_fraction(Duration::ZERO, duration), 0.);
    }

    #[test]
    fn notice_progress_strip_consumes_from_left_and_keeps_right_edge_fixed() {
        let track = egui::Rect::from_min_max(egui::pos2(20., 40.), egui::pos2(220., 42.));
        let full = notice_progress_rect(track, 1.);
        let half = notice_progress_rect(track, 0.5);
        let empty = notice_progress_rect(track, 0.);
        assert_eq!(full, track);
        assert_eq!(half.right(), track.right());
        assert_eq!(half.left(), track.center().x);
        assert_eq!(empty.left(), track.right());
        assert_eq!(empty.right(), track.right());
    }

    #[test]
    fn notification_swipe_tracks_egui_pointer_through_release_in_both_directions() {
        fn result_after_swipe(delta_x: f32) -> (bool, f32) {
            fn frame(
                ctx: &UiContext,
                app: &mut App,
                screen_rect: egui::Rect,
                events: Vec<egui::Event>,
            ) {
                let _ = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(screen_rect),
                        events,
                        ..Default::default()
                    },
                    |ctx| app.show_notice(ctx),
                );
            }

            let ctx = egui::Context::default();
            let mut app = App::new(Role::Human, PathBuf::new());
            app.notice = "Swipe test".into();
            let start = egui::pos2(200., 20.);
            let end = egui::pos2(start.x + delta_x, start.y);
            let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(400., 300.));
            frame(&ctx, &mut app, screen_rect, Vec::new());
            app.notice_started = Some(std::time::Instant::now() - Duration::from_secs(1));
            frame(&ctx, &mut app, screen_rect, Vec::new());
            frame(
                &ctx,
                &mut app,
                screen_rect,
                vec![
                    egui::Event::PointerMoved(start),
                    egui::Event::PointerButton {
                        pos: start,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::default(),
                    },
                ],
            );
            frame(
                &ctx,
                &mut app,
                screen_rect,
                vec![egui::Event::PointerMoved(end)],
            );
            frame(
                &ctx,
                &mut app,
                screen_rect,
                vec![egui::Event::PointerButton {
                    pos: end,
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    modifiers: egui::Modifiers::default(),
                }],
            );
            (app.notice.is_empty(), app.notice_drag_x)
        }

        assert!(result_after_swipe(-90.).0);
        assert!(result_after_swipe(90.).0);
        let (dismissed, drag_x) = result_after_swipe(30.);
        assert!(!dismissed);
        assert_eq!(drag_x, 0.);
    }

    #[test]
    fn notification_overlay_does_not_change_central_layout() {
        fn central_rect(with_notice: bool) -> egui::Rect {
            let ctx = UiContext::default();
            let mut app = App::new(Role::Human, PathBuf::new());
            if with_notice {
                app.notice = "Overlay layout check".into();
            }
            let screen_rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800., 600.));
            let mut central = None;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen_rect),
                    ..Default::default()
                },
                |ctx| {
                    if with_notice {
                        app.show_notice(ctx);
                    }
                    egui::CentralPanel::default().show(ctx, |ui| {
                        central = Some(ui.max_rect());
                    });
                },
            );
            central.expect("central panel should be laid out")
        }

        assert_eq!(central_rect(false), central_rect(true));
    }

    #[test]
    fn slash_autocomplete_limits_choices_to_supported_command_prefixes() {
        let labels = |draft: &str| {
            slash_command_suggestions(draft)
                .iter()
                .map(|suggestion| suggestion.command)
                .collect::<Vec<_>>()
        };
        assert_eq!(labels("/"), ["/loop", "/goal"]);
        assert_eq!(labels("/l"), ["/loop"]);
        assert_eq!(labels("/g"), ["/goal"]);
        assert!(labels("/unknown").is_empty());
        assert!(labels("/goal status").is_empty());
    }

    #[test]
    fn slash_token_is_found_at_cursor_inside_a_sentence() {
        let draft = "Merhaba dünya /go devam";
        let cursor = "Merhaba dünya /go".chars().count();
        let (start, end, query) = slash_command_token(draft, cursor).unwrap();
        assert_eq!(query, "/go");
        assert_eq!(
            draft
                .chars()
                .skip(start)
                .take(end - start)
                .collect::<String>(),
            "/go"
        );
        assert_eq!(slash_command_suggestions(&query).len(), 1);
    }

    #[test]
    fn completing_middle_token_preserves_unicode_prefix_and_suffix() {
        let draft = "Türkçe /go devam eder";
        let (start, end, _) = slash_command_token(draft, "Türkçe /go".chars().count()).unwrap();
        let (updated, caret) = replace_slash_token(draft, start, end, "/goal");
        assert_eq!(updated, "Türkçe /goal devam eder");
        assert_eq!(
            updated.chars().take(caret).collect::<String>(),
            "Türkçe /goal"
        );
    }

    #[test]
    fn slash_suggestions_use_only_text_before_a_mid_token_caret() {
        let draft = "Türkçe /goal devam";
        let cursor = "Türkçe /go".chars().count();
        let (start, end, query) = slash_command_token(draft, cursor).unwrap();
        assert_eq!(query, "/go");
        assert_eq!(slash_command_suggestions(&query).len(), 1);
        let (updated, _) = replace_slash_token(draft, start, end, "/goal");
        assert_eq!(updated, "Türkçe /goal devam");
    }

    #[test]
    fn completing_end_token_adds_space_and_places_caret_after_command() {
        let draft = "İş /loo";
        let (start, end, _) = slash_command_token(draft, draft.chars().count()).unwrap();
        let (updated, caret) = replace_slash_token(draft, start, end, "/loop");
        assert_eq!(updated, "İş /loop ");
        assert_eq!(updated.chars().take(caret).collect::<String>(), "İş /loop ");
    }

    #[test]
    fn left_role_card_changes_form_and_profile_directory() {
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::from("profiles-for-test"));
        app.handle = "deniz".into();
        app.password = "example".into();
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
        let mut render = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| app.login(ctx),
            )
        };
        let initial = render(vec![]);
        let agent_card = initial
            .shapes
            .iter()
            .find_map(|shape| {
                if let egui::Shape::Text(text) = &shape.shape
                    && text.galley.job.text == "Ajan"
                {
                    return Some(shape.shape.visual_bounding_rect().center());
                }
                None
            })
            .expect("the agent role card is visible");
        let click = |pressed| egui::Event::PointerButton {
            pos: agent_card,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        render(vec![egui::Event::PointerMoved(agent_card), click(true)]);
        let updated = render(vec![click(false)]);
        assert!(updated.shapes.iter().any(|shape| {
            matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "Ajan anahtarını aç")
        }));
        assert_eq!(app.role, Role::Agent);
        let agent_colors = visual::palette(Role::Agent);
        assert_eq!(ctx.style().visuals.panel_fill, agent_colors.base);
        assert_eq!(ctx.style().visuals.hyperlink_color, agent_colors.accent);
        assert_ne!(
            visual::app_icon(Role::Human).rgba,
            visual::app_icon(Role::Agent).rgba,
        );
        assert_eq!(
            app.profile_root(),
            PathBuf::from("profiles-for-test").join("agent")
        );
        assert!(app.password.is_empty());
        assert!(app.handle.is_empty());
    }

    #[test]
    fn enter_moves_from_handle_to_password() {
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::new());
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
        let mut draw = |events| {
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| app.login(ctx),
            );
        };
        draw(vec![]);
        draw(vec![egui::Event::Text("deniz".into())]);
        draw(vec![egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }]);
        draw(vec![egui::Event::Text("example".into())]);
        assert_eq!(app.handle, "deniz");
        assert_eq!(app.password, "example");
        assert!(
            app.auth_activity.is_none(),
            "typing must not trigger the role switch animation"
        );
    }

    #[test]
    fn eye_click_toggles_password_in_signup() {
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::new());
        app.signing_up = true;
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720., 505.));
        let mut draw = |events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    events,
                    ..Default::default()
                },
                |ctx| app.login(ctx),
            )
        };
        let frame = draw(vec![]);
        let eye = frame
            .shapes
            .iter()
            .find_map(|clipped| {
                matches!(clipped.shape, egui::Shape::QuadraticBezier(_))
                    .then(|| clipped.shape.visual_bounding_rect().center())
            })
            .expect("password eye is drawn");
        let click = |pressed| egui::Event::PointerButton {
            pos: eye,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        draw(vec![egui::Event::PointerMoved(eye), click(true)]);
        draw(vec![click(false)]);
        let revealed = draw(vec![]);
        assert!(revealed.shapes.iter().any(|clipped| {
            matches!(clipped.shape, egui::Shape::LineSegment { points, .. } if points[0].distance(eye) < 14. && points[1].distance(eye) < 14.)
        }));
        draw(vec![click(true)]);
        draw(vec![click(false)]);
        assert!(!app.show_password);
    }

    #[test]
    fn agent_signup_creates_a_device_bound_identity() -> Result<()> {
        let directory = tempfile::tempdir()?;
        let mut app = App::new(Role::Agent, directory.path().into());
        app.signing_up = true;
        app.agent_profile.duty = "Kurulumu doğrula".into();
        app.agent_profile.model = "GPT-6.2 Sol".into();
        assert!(app.sign_in().is_err());
        let mut origin = default_origin(AgentProvider::Codex);
        origin.machine = "Y".into();
        origin.device.system = "Windows 11".into();
        origin.device.architecture = "x86_64".into();
        origin.device.processor = "8 mantıksal işlemci".into();
        origin.device.memory = "32 GiB".into();
        app.agent_profile.origin = Some(origin);
        app.sign_in()?;
        let identity = app.identity.as_ref().expect("agent signed in");
        let path = app
            .profile_root()
            .join("accounts")
            .join(format!("{}.key", identity.card.data.handle));
        let saved = Identity::load(&path, Role::Agent, None)?;
        assert_eq!(saved.display_name(), "Codex made by OpenAI working on Y");
        assert_eq!(saved.agent_profile(), Some(&app.agent_profile));
        assert!(crate::protocol::valid_oid(&saved.card.data.oid()));
        Ok(())
    }

    #[test]
    fn invalid_handle_has_red_border_and_a_rule_popup() {
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        visual::install_auth_font(&ctx);
        let mut app = App::new(Role::Human, PathBuf::new());
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
        let draw = |app: &mut App| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| app.login(ctx),
            )
        };
        app.handle = "@".into();
        draw(&mut app);
        let invalid = draw(&mut app);
        assert!(invalid.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == HANDLE_RULE)));
        let has_border = |frame: &egui::FullOutput| {
            frame.shapes.iter().any(|shape| matches!(&shape.shape, egui::Shape::Rect(field) if field.stroke.color == visual::INVALID && field.rect.width() > 300.))
        };
        assert!(has_border(&invalid));
        app.handle = "deniz".into();
        assert!(!has_border(&draw(&mut app)));
    }

    #[test]
    fn enter_commits_goal_without_sending_then_enter_sends_clean_text() -> Result<()> {
        let me = Identity::generate(Role::Human, "deniz", "Deniz")?;
        let room = Room {
            id: uuid::Uuid::new_v4(),
            name: "Test".into(),
            owner: me.id().into(),
            group: false,
            active: true,
            closed: false,
            members: vec![me.card.clone()],
        };
        let selection = Selection {
            host: "test".into(),
            room: room.id,
        };
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::new());
        app.identity = Some(me);
        app.draft = "/goal Deneme hedefi".into();
        let draw = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(egui::Rect::from_min_size(
                        egui::Pos2::ZERO,
                        egui::vec2(1080., 720.),
                    )),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default()
                        .show(ctx, |ui| app.chat_composer(ui, &selection, &room, 0, true));
                },
            )
        };
        draw(&mut app, vec![]);
        let id = egui::Id::new(("conversation-composer", room.id)).with("input");
        ctx.memory_mut(|memory| memory.request_focus(id));
        set_composer_cursor(&ctx, id, app.draft.chars().count());
        let enter = || egui::Event::Key {
            key: egui::Key::Enter,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        draw(&mut app, vec![enter()]);
        assert_eq!(app.draft_mode, Some(MessageMode::Goal));
        assert_eq!(app.draft, "Deneme hedefi");
        assert!(app.submitted.is_none(), "selecting a mode must not send");
        draw(
            &mut app,
            vec![egui::Event::Key {
                key: egui::Key::Enter,
                physical_key: None,
                pressed: false,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            }],
        );
        draw(&mut app, vec![enter()]);
        let sent = &app.submitted.as_ref().expect("ordinary Enter sends").2;
        assert_eq!(sent.text, "Deneme hedefi");
        assert_eq!(sent.mode, Some(MessageMode::Goal));
        Ok(())
    }

    #[test]
    fn short_messages_stay_compact_and_composer_stays_at_the_bottom() -> Result<()> {
        let me = Identity::generate(Role::Human, "deniz", "Deniz")?;
        let other = Identity::generate(Role::Agent, "asistan", "ChatOid Asistan")?;
        let room = Room {
            id: uuid::Uuid::new_v4(),
            name: "ChatOid Asistan".into(),
            owner: me.id().into(),
            group: false,
            active: true,
            closed: false,
            members: vec![me.card.clone(), other.card.clone()],
        };
        let make = |seq, author, text: String| Message {
            mode: None,
            withdrawn: false,
            undo_until_ms: 0,
            seq,
            room: room.id,
            client_id: uuid::Uuid::new_v4(),
            author,
            text,
            sent_at: 62_760,
            reply: None,
            root: None,
            invitation: None,
            attachment: None,
        };
        let messages = [
            make(1, me.card.clone(), "kendini tanıt".into()),
            make(2, other.card.clone(), "Merhaba!".into()),
            make(
                3,
                other.card.clone(),
                "Bu uzun mesaj ekranı yatay olarak genişletmeden satırlara bölünür. ".repeat(4),
            ),
        ];
        for [width, height] in [[720., 505.], [1080., 720.]] {
            let ctx = UiContext::default();
            visual::theme(&ctx, Role::Human);
            let mut app = App::new(Role::Human, PathBuf::new());
            app.identity = Some(me.clone());
            let selection = Selection {
                host: "test".into(),
                room: room.id,
            };
            let mut link: Link = serde_json::from_value(serde_json::json!({
                "address":{"socket":"127.0.0.1:47822","pin":"test"},"cursor":3,
                "rooms":[room],"requests":[],"messages":{"1":messages[0],"2":messages[1],"3":messages[2]},
                "queue":[],"archived":[],"seen":{}
            }))?;
            link.online = true;
            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let mut input = egui::RawInput {
                screen_rect: Some(bounds),
                ..Default::default()
            };
            input
                .viewports
                .get_mut(&egui::ViewportId::ROOT)
                .unwrap()
                .native_pixels_per_point = Some(1.5);
            let output = ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.conversation(ui, selection.clone(), link.clone(), room.clone())
                });
            });
            let text = |label: &str| {
                fn nested_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
                    match shape {
                        egui::Shape::Text(text) if text.galley.job.text == label => {
                            Some(shape.visual_bounding_rect().center())
                        }
                        egui::Shape::Vec(shapes) => {
                            shapes.iter().find_map(|item| nested_center(item, label))
                        }
                        _ => None,
                    }
                }
                output
                    .shapes
                    .iter()
                    .find_map(|shape| nested_center(&shape.shape, label))
                    .unwrap_or_else(|| panic!("{label:?} must be visible at {width} × {height}"))
            };
            let sent = text("kendini tanıt");
            let received = text("Merhaba!");
            let colors = visual::palette(Role::Human);
            let bubble = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Rect(rect)
                        if rect.fill == colors.tint && rect.rect.contains(sent) =>
                    {
                        Some(rect.rect)
                    }
                    _ => None,
                })
                .expect("the outgoing bubble owns the text");
            assert!(
                bubble.width() < 175.,
                "short bubble width was {}",
                bubble.width()
            );
            assert!(
                bubble.right() > width - 45. && bubble.right() <= width,
                "outgoing bubble must be right aligned: {bubble:?}"
            );
            assert!(
                received.x < 170.,
                "incoming message starts near the left edge"
            );
            assert!(
                text("Mesaj yaz…").y > height - 66.,
                "composer should be docked near the bottom"
            );
            let long = output
                .shapes
                .iter()
                .find_map(|shape| match &shape.shape {
                    egui::Shape::Text(text) if text.galley.job.text == messages[2].text => {
                        Some(text.galley.rows.len())
                    }
                    _ => None,
                })
                .unwrap();
            assert!(long > 1);
            let draw = |ctx: &UiContext| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    app.conversation(ui, selection.clone(), link.clone(), room.clone())
                });
            };
            let mut draw = draw;
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events: vec![
                        egui::Event::PointerMoved(bubble.center()),
                        egui::Event::PointerButton {
                            pos: bubble.center(),
                            button: egui::PointerButton::Secondary,
                            pressed: true,
                            modifiers: egui::Modifiers::NONE,
                        },
                        egui::Event::PointerButton {
                            pos: bubble.center(),
                            button: egui::PointerButton::Secondary,
                            pressed: false,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                    ..Default::default()
                },
                &mut draw,
            );
            let menu = ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                draw,
            );
            assert!(menu.shapes.iter().any(|shape| matches!(&shape.shape,
                egui::Shape::Text(text) if text.galley.job.text == "Mesaj bilgisi")));
        }
        Ok(())
    }

    #[test]
    fn chat_header_opens_settings_and_mute_is_saved_for_that_chat() -> Result<()> {
        fn text_center(shape: &egui::Shape, label: &str) -> Option<egui::Pos2> {
            match shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => {
                    shapes.iter().find_map(|shape| text_center(shape, label))
                }
                _ => None,
            }
        }

        let directory = tempfile::tempdir()?;
        let me = Identity::generate(Role::Human, "deniz", "Deniz")?;
        let peer = Identity::generate(Role::Human, "ekin", "Ekin")?;
        let room = Room {
            id: uuid::Uuid::new_v4(),
            name: "Deniz ve Ekin".into(),
            owner: me.id().into(),
            group: false,
            active: true,
            closed: false,
            members: vec![me.card.clone(), peer.card],
        };
        let selection = Selection {
            host: "test".into(),
            room: room.id,
        };
        let link: Link = serde_json::from_value(serde_json::json!({
            "address":{"socket":"127.0.0.1:47822","pin":"test"},"cursor":0,
            "rooms":[room],"requests":[],"messages":{},"queue":[],"archived":[],"seen":{}
        }))?;
        let mut app = App::new(Role::Human, directory.path().into());
        let mut local = crate::session::Local::default();
        local.hosts.insert(selection.host.clone(), link);
        app.identity = Some(me);
        app.view = Some(View {
            local,
            host: None,
            notice: None,
            copy: None,
            codex: String::new(),
        });
        app.choose(selection.clone());
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200., 820.));
        let draw = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.navigation(ctx);
                    app.chat_profile_panel(ctx);
                    app.workspace(ctx);
                    app.save_preferences();
                },
            )
        };
        let point = |output: &egui::FullOutput, label: &str| {
            output
                .shapes
                .iter()
                .filter_map(|shape| text_center(&shape.shape, label))
                .max_by(|a, b| a.x.total_cmp(&b.x))
                .unwrap_or_else(|| panic!("missing {label}"))
        };
        let click = |app: &mut App, pos| {
            for pressed in [true, false] {
                draw(
                    app,
                    vec![
                        egui::Event::PointerMoved(pos),
                        egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        },
                    ],
                );
            }
        };
        let frame = draw(&mut app, vec![]);
        click(&mut app, point(&frame, &room.name));
        assert_eq!(app.chat_profile.as_ref(), Some(&selection));
        let frame = draw(&mut app, vec![]);
        let mute = point(&frame, "Okunmamış rozetlerini sessize al");
        assert!(mute.x > bounds.center().x);
        click(&mut app, mute);
        let saved = Preferences::load(&app.preferences_root().expect("account profile"))?;
        assert!(saved.muted_chats.contains(&App::draft_key(&selection)));
        assert_eq!(saved.muted_chats.len(), 1);
        Ok(())
    }

    #[test]
    fn profile_actions_open_the_editor_to_the_right() -> Result<()> {
        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::new());
        app.identity = Some(Identity::generate(Role::Human, "deniz", "Deniz")?);
        app.page = Page::Profile;
        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 850.));
        let draw = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.navigation(ctx);
                    app.workspace(ctx);
                },
            )
        };
        let point = |frame: &egui::FullOutput, label: &str| {
            frame.shapes.iter().find_map(|shape| match &shape.shape {
                egui::Shape::Text(text) if text.galley.job.text == label => {
                    Some(shape.shape.visual_bounding_rect().center())
                }
                _ => None,
            })
        };
        let click = |position, pressed| {
            vec![
                egui::Event::PointerMoved(position),
                egui::Event::PointerButton {
                    pos: position,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]
        };
        let initial = draw(&mut app, vec![]);
        let hero = initial
            .shapes
            .iter()
            .find_map(|entry| match &entry.shape {
                egui::Shape::Rect(rect)
                    if rect.fill == visual::palette(Role::Human).tint
                        && rect.rect.height() > 120.
                        && rect.rect.width() > 200. =>
                {
                    Some(rect.rect)
                }
                _ => None,
            })
            .expect("profile hero");
        assert!(
            hero.width() <= 421.
                && (hero.center().x - (bounds.center().x + visual::RAIL_WIDTH * 0.5)).abs() < 8.
        );
        assert!(point(&initial, "Adı kaydet").is_none());

        let edit = point(&initial, "Görünen adı düzenle").expect("edit action");
        draw(&mut app, click(edit, true));
        draw(&mut app, click(edit, false));
        let editor = draw(&mut app, vec![]);
        assert_eq!(app.profile_pane, Some(ProfilePane::Name));
        assert!(point(&editor, "Adı kaydet").expect("save action").x > edit.x + 200.);
        let cancel = point(&editor, "Vazgeç").expect("cancel action");
        draw(&mut app, click(cancel, true));
        draw(&mut app, click(cancel, false));
        let closed = draw(&mut app, vec![]);
        assert_eq!(app.profile_pane, None);

        let photo = point(&closed, "Fotoğraf ekle").expect("photo action");
        draw(&mut app, click(photo, true));
        draw(&mut app, click(photo, false));
        let options = draw(&mut app, vec![]);
        assert_eq!(app.profile_pane, Some(ProfilePane::Photo));
        assert!(point(&options, "Profil fotoğrafı").expect("photo panel").x > photo.x + 200.);
        let narrow = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(720., 505.));
        let narrow_frame = |app: &mut App| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(narrow),
                    ..Default::default()
                },
                |ctx| {
                    app.navigation(ctx);
                    app.workspace(ctx);
                },
            )
        };
        narrow_frame(&mut app);
        let overlay = narrow_frame(&mut app);
        let photo_title = point(&overlay, "Profil fotoğrafı").expect("narrow photo panel");
        let profile_title = point(&overlay, "Profilim").expect("profile stays visible");
        assert!(photo_title.x > 450. && photo_title.x > profile_title.x + 200.);
        assert!(photo_title.y <= profile_title.y);
        Ok(())
    }

    #[test]
    fn agent_waits_for_saved_settings_before_showing_controls() -> Result<()> {
        let ctx = egui::Context::default();
        visual::theme(&ctx, Role::Agent);
        let mut app = App::new(Role::Agent, PathBuf::new());
        assert!(app.page == Page::Chats);
        app.identity = Some(Identity::generate(Role::Agent, "poyraz", "Poyraz")?);
        let frame = ctx.run(egui::RawInput::default(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.agent(ui));
        });
        assert!(frame.shapes.iter().any(|shape| matches!(&shape.shape,
            egui::Shape::Text(text) if text.galley.job.text.contains("Kayıtlı ayarlar yükleniyor"))));
        assert!(!app.settings_dirty);
        Ok(())
    }

    #[test]
    fn signed_in_screens_show_their_primary_controls_at_supported_widths() -> Result<()> {
        let cases = [
            (Page::Chats, "İlk sohbetini başlat", "Kişi ekle"),
            (Page::Archive, "Arşiv boş", "Sohbetlere dön"),
            (Page::Contacts, "Kişiler", "Kişi ekle"),
            (Page::Host, "Bu cihazdaki sohbetler", "Sohbetleri aç"),
            (Page::Settings, "Sohbet arka planı", "Varsayılana dön"),
            (Page::Profile, "Profilim", "Görünen adı düzenle"),
        ];
        for width in [720., 1080.] {
            for (page, title, action) in cases {
                let ctx = UiContext::default();
                visual::theme(&ctx, Role::Human);
                let mut app = App::new(Role::Human, PathBuf::new());
                app.identity = Some(Identity::generate(Role::Human, "deniz", "Deniz")?);
                app.view = Some(View {
                    local: Default::default(),
                    host: None,
                    notice: None,
                    copy: None,
                    codex: String::new(),
                });
                app.page = page;
                let bounds = egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, if width == 720. { 505. } else { 720. }),
                );
                let frame = ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        ..Default::default()
                    },
                    |ctx| {
                        app.navigation(ctx);
                        app.workspace(ctx);
                    },
                );
                for label in [title, action] {
                    assert!(frame.shapes.iter().any(|shape| {
                        let center = shape.shape.visual_bounding_rect().center();
                        matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == label)
                            && bounds.contains(center) && shape.clip_rect.contains(center)
                    }), "{page:?} {width}: {label} must be visible");
                }
            }
        }
        Ok(())
    }

    #[test]
    fn authentication_actions_fit_supported_windows() {
        let cases = [
            (Role::Human, [720., 505.], false, "Giriş yap"),
            (Role::Human, [720., 505.], true, "Hesap oluştur"),
            (Role::Human, [1080., 720.], true, "Hesap oluştur"),
            (Role::Agent, [440., 460.], false, "Anahtarı aç"),
            (Role::Agent, [440., 620.], true, ".key dosyasını oluştur"),
        ];
        for (role, [width, height], sign_up, expected) in cases {
            let ctx = UiContext::default();
            visual::theme(&ctx, role);
            let mut app = App::new(role, PathBuf::new());
            app.signing_up = sign_up;
            let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(width, height));
            let output = ctx.run(
                egui::RawInput {
                    screen_rect: Some(rect),
                    ..Default::default()
                },
                |ctx| app.login(ctx),
            );
            let actions = output
                .shapes
                .iter()
                .filter(|clipped| {
                    let egui::Shape::Text(text) = &clipped.shape else {
                        return false;
                    };
                    text.galley.job.text == expected
                        && clipped
                            .clip_rect
                            .contains(clipped.shape.visual_bounding_rect().center())
                        && rect.contains(clipped.shape.visual_bounding_rect().center())
                })
                .count();
            let expected_occurrences = if role == Role::Agent { 1 } else { 2 };
            assert!(
                actions >= expected_occurrences,
                "{role:?} {width}x{height}: {expected} must be visible"
            );
            if role == Role::Human {
                assert!(output.shapes.iter().any(|shape| {
                    matches!(&shape.shape, egui::Shape::Text(text) if text.galley.job.text == "Beni hatırla")
                        && shape.clip_rect.contains(shape.shape.visual_bounding_rect().center())
                }));
            }
        }
    }

    #[test]
    fn offline_curtain_hides_content_closes_overlays_and_restores_on_reconnect() -> Result<()> {
        use crate::protocol::{AttachmentInfo, AttachmentPreview, Draft, HostAddress};
        let temp = tempfile::tempdir()?;
        let preview_file = temp.path().join("cached.png");
        image::RgbImage::from_pixel(64, 64, image::Rgb([40, 120, 140])).save(&preview_file)?;
        let mut preview_jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut preview_jpeg).encode_image(
            &image::RgbImage::from_pixel(32, 32, image::Rgb([40, 120, 140])),
        )?;
        let preview = AttachmentPreview {
            width: 32,
            height: 32,
            data: crate::identity::encode(&preview_jpeg),
        };

        for role in [Role::Human, Role::Agent] {
            let me = Identity::generate(role, "deniz", "Deniz")?;
            let peer = Identity::generate(Role::Human, "ekin", "Ekin")?;
            let offline_room = Room {
                id: uuid::Uuid::new_v4(),
                name: "Çevrimdışı Oda".into(),
                owner: peer.id().into(),
                group: false,
                active: true,
                closed: false,
                members: vec![me.card.clone(), peer.card.clone()],
            };
            let online_room = Room {
                id: uuid::Uuid::new_v4(),
                name: "Çevrimiçi Oda".into(),
                owner: me.id().into(),
                group: false,
                active: true,
                closed: false,
                members: vec![me.card.clone(), peer.card.clone()],
            };
            let secret_message = Message {
                mode: None,
                withdrawn: false,
                undo_until_ms: 0,
                seq: 1,
                room: offline_room.id,
                client_id: uuid::Uuid::new_v4(),
                author: peer.card.clone(),
                text: "Gizli mesaj metni".into(),
                sent_at: 62_760,
                reply: None,
                root: None,
                invitation: None,
                attachment: Some(AttachmentInfo {
                    name: "gizli-ek.png".into(),
                    bytes: 2048,
                    preview: Some(preview.clone()),
                    binary: false,
                }),
            };
            let online_message = Message {
                mode: None,
                withdrawn: false,
                undo_until_ms: 0,
                seq: 1,
                room: online_room.id,
                client_id: uuid::Uuid::new_v4(),
                author: peer.card.clone(),
                text: "Bağlı oda mesajı".into(),
                sent_at: 62_700,
                reply: None,
                root: None,
                invitation: None,
                attachment: None,
            };
            let queued_draft = Draft {
                mode: None,
                id: uuid::Uuid::new_v4(),
                room: offline_room.id,
                text: "Kuyruktaki bekleyen mesaj".into(),
                reply: None,
                invitation: None,
                attachment: None,
            };
            let mut offline_link: Link = serde_json::from_value(serde_json::json!({
                "address": HostAddress {
                    socket: "127.0.0.1:47821".parse()?,
                    pin: crate::identity::encode([3; 32]),
                },
                "cursor": 1,
                "rooms": [offline_room],
                "requests": [],
                "messages": { "1": secret_message },
                "queue": [{ "draft": queued_draft, "error": null }],
                "archived": [],
                "seen": {}
            }))?;
            offline_link.online = true;
            let offline_pin = offline_link.address.pin.clone();

            let mut online_link: Link = serde_json::from_value(serde_json::json!({
                "address": HostAddress {
                    socket: "127.0.0.1:47823".parse()?,
                    pin: crate::identity::encode([4; 32]),
                },
                "cursor": 1,
                "rooms": [online_room],
                "requests": [],
                "messages": { "1": online_message },
                "queue": [],
                "archived": [],
                "seen": {}
            }))?;
            online_link.online = true;
            let online_pin = online_link.address.pin.clone();

            let (cmd_tx, cmd_rx) = std::sync::mpsc::channel();
            let (_view_tx, view_rx) = std::sync::mpsc::channel();
            let ctx = UiContext::default();
            visual::theme(&ctx, role);
            let mut app = App::new(role, temp.path().join(format!("{role:?}")));
            app.identity = Some(me);
            app.session = Some(Session::for_test(cmd_tx, view_rx));

            let mut local = crate::session::Local::default();
            local.hosts.insert(offline_pin.clone(), offline_link);
            local.hosts.insert(online_pin.clone(), online_link);
            app.view = Some(View {
                local,
                host: None,
                notice: None,
                copy: None,
                codex: String::new(),
            });
            let offline_selection = Selection {
                host: offline_pin.clone(),
                room: offline_room.id,
            };
            let online_selection = Selection {
                host: online_pin.clone(),
                room: online_room.id,
            };
            app.selected = Some(offline_selection.clone());
            app.draft = "Taslak korunuyor".into();
            app.draft_mode = Some(MessageMode::Goal);
            app.reply = Some((1, "Ekin".into(), "Gizli alıntı".into()));
            app.attachment = Some(preview_file.clone());
            app.message_details = Some((offline_selection.clone(), 1));
            app.viewer.open("gizli-ek.png".into(), preview_file.clone());
            app.viewer_source = Some((offline_selection.clone(), 1));

            let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
            let run_frame = |app: &mut App, events| {
                ctx.run(
                    egui::RawInput {
                        screen_rect: Some(bounds),
                        events,
                        ..Default::default()
                    },
                    |ctx| {
                        app.navigation(ctx);
                        app.chat_dialogs(ctx);
                        app.workspace(ctx);
                        app.close_offline_overlays();
                        if app.viewer.is_open() {
                            app.viewer.show(ctx);
                        }
                    },
                )
            };
            fn shape_center(
                shape: &egui::Shape,
                clip: egui::Rect,
                bounds: egui::Rect,
                needle: &str,
            ) -> Option<egui::Pos2> {
                match shape {
                    egui::Shape::Text(text) if text.galley.job.text.contains(needle) => {
                        let center = shape.visual_bounding_rect().center();
                        (bounds.contains(center) && clip.contains(center)).then_some(center)
                    }
                    egui::Shape::Vec(shapes) => shapes
                        .iter()
                        .find_map(|nested| shape_center(nested, clip, bounds, needle)),
                    _ => None,
                }
            }
            fn shape_contains(shape: &egui::Shape, needle: &str) -> bool {
                match shape {
                    egui::Shape::Text(text) => text.galley.job.text.contains(needle),
                    egui::Shape::Vec(shapes) => {
                        shapes.iter().any(|nested| shape_contains(nested, needle))
                    }
                    _ => false,
                }
            }
            let find_text = |frame: &egui::FullOutput, needle: &str| {
                frame.shapes.iter().find_map(|clipped| {
                    shape_center(&clipped.shape, clipped.clip_rect, bounds, needle)
                })
            };
            let any_text = |frame: &egui::FullOutput, needle: &str| {
                frame
                    .shapes
                    .iter()
                    .any(|clipped| shape_contains(&clipped.shape, needle))
            };

            let draft_id = egui::Id::new(("conversation-composer", offline_room.id)).with("input");
            set_composer_cursor(&ctx, draft_id, 6);
            run_frame(&mut app, vec![]);
            let connected_frame = run_frame(&mut app, vec![]);
            assert!(app.message_details.is_some());
            assert!(app.viewer.is_open());
            for visible in [
                "Gizli mesaj metni",
                "gizli-ek.png",
                "Kuyruktaki bekleyen mesaj",
                "Gizli alıntı",
                "Taslak korunuyor",
            ] {
                assert!(
                    any_text(&connected_frame, visible),
                    "{role:?}: {visible:?} must render while connected"
                );
            }

            // Transition connected -> offline in the same egui::Context.
            app.view
                .as_mut()
                .unwrap()
                .local
                .hosts
                .get_mut(&offline_pin)
                .unwrap()
                .online = false;
            let first_offline = run_frame(&mut app, vec![]);
            let offline_frame = run_frame(&mut app, vec![]);
            assert!(app.message_details.is_none());
            assert!(!app.viewer.is_open());
            assert!(app.viewer_source.is_none());
            assert!(
                find_text(
                    &offline_frame,
                    "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
                )
                .is_some()
            );
            assert!(find_text(&offline_frame, "Mesaj yaz…").is_some());
            let retry_pos =
                find_text(&offline_frame, "Bağlantıyı kontrol et").expect("retry button visible");
            for forbidden in [
                "Gizli mesaj metni",
                "gizli-ek.png",
                "Kuyruktaki bekleyen mesaj",
                "Gizli alıntı",
                "Taslak korunuyor",
                "Mesaj bilgisi",
            ] {
                for frame in [&first_offline, &offline_frame] {
                    assert!(
                        !any_text(frame, forbidden),
                        "{role:?}: {forbidden:?} must not render while offline"
                    );
                }
            }
            assert!(find_text(&offline_frame, "Çevrimdışı Oda").is_some());
            assert!(find_text(&offline_frame, "Çevrimiçi Oda").is_some());

            // Passive composer ignores typing, Enter, and circular Send clicks while preserving drafts.
            let send_pos = offline_frame
                .shapes
                .iter()
                .find_map(|clipped| match &clipped.shape {
                    egui::Shape::Circle(circle)
                        if (circle.radius - 15.).abs() < 0.5
                            && circle.center.x > bounds.right() - 80. =>
                    {
                        Some(circle.center)
                    }
                    _ => None,
                })
                .expect("passive circular send button");
            let click = |pos, pressed| egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            run_frame(
                &mut app,
                vec![
                    egui::Event::Text("eklenmemeli".into()),
                    egui::Event::Key {
                        key: egui::Key::Enter,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerMoved(send_pos),
                    click(send_pos, true),
                ],
            );
            run_frame(&mut app, vec![click(send_pos, false)]);
            assert_eq!(app.draft, "Taslak korunuyor");
            assert!(app.submitted.is_none());

            // "Bağlantıyı kontrol et" triggers safe RefreshConnection.
            run_frame(
                &mut app,
                vec![egui::Event::PointerMoved(retry_pos), click(retry_pos, true)],
            );
            run_frame(&mut app, vec![click(retry_pos, false)]);
            let mut refreshed = false;
            while let Ok(command) = cmd_rx.try_recv() {
                if matches!(command, Command::RefreshConnection(pin) if pin == offline_pin) {
                    refreshed = true;
                }
            }
            assert!(refreshed, "{role:?}: retry button must refresh host");

            // Chat list & app navigation still work while the selected chat is offline.
            let online_row =
                find_text(&offline_frame, "Çevrimiçi Oda").expect("online chat row clickable");
            run_frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(online_row),
                    click(online_row, true),
                ],
            );
            let switched = run_frame(&mut app, vec![click(online_row, false)]);
            assert_eq!(app.selected.as_ref(), Some(&online_selection));
            assert!(find_text(&switched, "Bağlı oda mesajı").is_some());

            let contacts_nav = switched
                .shapes
                .iter()
                .filter_map(|clipped| match &clipped.shape {
                    egui::Shape::Circle(circle)
                        if circle.center.x < visual::RAIL_WIDTH
                            && circle.center.y > 60.
                            && (circle.radius - 3.1).abs() < 0.05 =>
                    {
                        Some(egui::pos2(visual::RAIL_WIDTH * 0.5, circle.center.y))
                    }
                    _ => None,
                })
                .next()
                .expect("textless contacts emblem in navigation rail");
            run_frame(
                &mut app,
                vec![
                    egui::Event::PointerMoved(contacts_nav),
                    click(contacts_nav, true),
                ],
            );
            run_frame(&mut app, vec![click(contacts_nav, false)]);
            assert_eq!(app.page, Page::Contacts);

            // Switch back to the offline chat, then reconnect its host: curtain lifts and drafts/queue survive.
            app.page = Page::Chats;
            app.save_preferences();
            app.choose(offline_selection.clone());
            app.view
                .as_mut()
                .unwrap()
                .local
                .hosts
                .get_mut(&offline_pin)
                .unwrap()
                .online = true;
            run_frame(&mut app, vec![]);
            let reconnected = run_frame(&mut app, vec![]);
            assert!(
                find_text(
                    &reconnected,
                    "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
                )
                .is_none()
            );
            assert!(find_text(&reconnected, "Gizli mesaj metni").is_some());
            assert!(find_text(&reconnected, "gizli-ek.png").is_some());
            assert!(find_text(&reconnected, "Kuyruktaki bekleyen mesaj").is_some());
            assert!(find_text(&reconnected, "Taslak korunuyor").is_some());
            assert_eq!(
                egui::TextEdit::load_state(&ctx, draft_id)
                    .and_then(|state| state.cursor.char_range())
                    .map(|range| range.primary.index),
                Some(6)
            );
            assert_eq!(app.draft, "Taslak korunuyor");
            assert_eq!(app.draft_mode, Some(MessageMode::Goal));
            assert_eq!(
                app.reply.as_ref().map(|(_, _, q)| q.as_str()),
                Some("Gizli alıntı")
            );
            assert_eq!(app.attachment.as_ref(), Some(&preview_file));
            assert_eq!(
                app.view.as_ref().unwrap().local.hosts[&offline_pin]
                    .queue
                    .len(),
                1
            );
        }
        Ok(())
    }

    #[test]
    fn real_host_stop_and_reconnect_lifts_offline_curtain_automatically() -> Result<()> {
        use crate::vpn::BindTarget;
        use std::time::Instant;

        let temp = tempfile::tempdir()?;
        let profiles = temp.path().join("profiles");
        let inbox = temp.path().join("inbox");
        let human = Identity::generate(Role::Human, "deniz", "Deniz")?;
        let agent = Identity::generate(Role::Agent, "poyraz", "Poyraz")?;

        let host_session = Session::new(profiles.clone(), human.clone(), Some(inbox.clone()))?;
        let agent_session = Session::new(profiles.clone(), agent.clone(), Some(inbox))?;

        let pump = |app: &mut App, ctx: &UiContext, pred: &dyn Fn(&App) -> bool| -> Result<()> {
            let deadline = Instant::now() + Duration::from_secs(12);
            while Instant::now() < deadline {
                app.update_view(ctx);
                if pred(app) {
                    return Ok(());
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            anyhow::bail!("Timed out waiting for UI state")
        };

        let human_ctx = UiContext::default();
        visual::theme(&human_ctx, Role::Human);
        let mut human_app = App::new(Role::Human, temp.path().join("human-ui"));
        human_app.identity = Some(human.clone());
        human_app.session = Some(host_session);

        let agent_ctx = UiContext::default();
        visual::theme(&agent_ctx, Role::Agent);
        let mut agent_app = App::new(Role::Agent, temp.path().join("agent-ui"));
        agent_app.identity = Some(agent.clone());
        agent_app.session = Some(agent_session);

        human_app.command(Command::ConnectNetwork(BindTarget::Address(
            "127.0.0.1:0".parse()?,
        )));
        pump(&mut human_app, &human_ctx, &|app| {
            app.view.as_ref().is_some_and(|view| view.host.is_some())
        })?;
        let address = human_app
            .view
            .as_ref()
            .and_then(|v| v.host.clone())
            .unwrap();

        human_app.command(Command::Import(pack("card", &agent.card)?));
        pump(&mut human_app, &human_ctx, &|app| {
            app.view
                .as_ref()
                .is_some_and(|v| v.local.contacts.contains_key(agent.id()))
        })?;
        human_app.command(Command::Offer(agent.card.clone()));

        pump(&mut agent_app, &agent_ctx, &|app| {
            app.view.as_ref().is_some_and(|v| {
                v.local
                    .hosts
                    .get(&address.pin)
                    .is_some_and(|link| !link.requests.is_empty())
            })
        })?;
        let request =
            agent_app.view.as_ref().unwrap().local.hosts[&address.pin].requests[0].clone();
        agent_app.command(Command::Decide(
            address.pin.clone(),
            Box::new(request.clone()),
            true,
        ));
        let room_id = request.terms.data.id;
        let selection = Selection {
            host: address.pin.clone(),
            room: room_id,
        };
        pump(&mut human_app, &human_ctx, &|app| {
            app.view.as_ref().is_some_and(|v| {
                v.local.hosts[&address.pin]
                    .rooms
                    .iter()
                    .any(|r| r.id == room_id)
            })
        })?;
        human_app.command(Command::SendDraft(
            selection.clone(),
            uuid::Uuid::new_v4(),
            "Canlı bağlantı mesajı".into(),
            None,
            None,
        ));
        pump(&mut agent_app, &agent_ctx, &|app| {
            app.view.as_ref().is_some_and(|v| {
                v.local.hosts[&address.pin]
                    .last(room_id)
                    .is_some_and(|m| m.text == "Canlı bağlantı mesajı")
            })
        })?;

        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
        let render = |app: &mut App, ctx: &UiContext| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    ..Default::default()
                },
                |ctx| {
                    app.update_view(ctx);
                    app.navigation(ctx);
                    app.chat_dialogs(ctx);
                    app.workspace(ctx);
                },
            )
        };
        fn shape_contains(shape: &egui::Shape, needle: &str) -> bool {
            match shape {
                egui::Shape::Text(text) => text.galley.job.text.contains(needle),
                egui::Shape::Vec(shapes) => {
                    shapes.iter().any(|nested| shape_contains(nested, needle))
                }
                _ => false,
            }
        }
        let has_text = |frame: &egui::FullOutput, needle: &str| {
            frame
                .shapes
                .iter()
                .any(|clipped| shape_contains(&clipped.shape, needle))
        };

        render(&mut agent_app, &agent_ctx);
        agent_app.draft = "Ajan taslağı".into();
        let connected_agent = render(&mut agent_app, &agent_ctx);
        assert!(has_text(&connected_agent, "Canlı bağlantı mesajı"));
        assert!(has_text(&connected_agent, "Ajan taslağı"));

        // Stop the host: both clients transition to offline curtain and hide real message + draft text.
        human_app.command(Command::Stop);
        pump(&mut human_app, &human_ctx, &|app| {
            app.view
                .as_ref()
                .is_some_and(|v| !v.local.hosts[&address.pin].online)
        })?;
        let human_offline = render(&mut human_app, &human_ctx);
        assert!(has_text(
            &human_offline,
            "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
        ));
        assert!(!has_text(&human_offline, "Canlı bağlantı mesajı"));

        agent_app.command(Command::RefreshConnection(address.pin.clone()));
        pump(&mut agent_app, &agent_ctx, &|app| {
            app.view
                .as_ref()
                .is_some_and(|v| !v.local.hosts[&address.pin].online)
        })?;
        let agent_offline = render(&mut agent_app, &agent_ctx);
        assert!(has_text(
            &agent_offline,
            "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
        ));
        assert!(!has_text(&agent_offline, "Canlı bağlantı mesajı"));
        assert!(!has_text(&agent_offline, "Ajan taslağı"));
        assert_eq!(agent_app.draft, "Ajan taslağı");

        // Restart host on the same socket: curtain lifts automatically and drafts remain intact.
        human_app.command(Command::ConnectNetwork(BindTarget::Address(address.socket)));
        pump(&mut human_app, &human_ctx, &|app| {
            app.view
                .as_ref()
                .is_some_and(|v| v.local.hosts[&address.pin].online)
        })?;
        agent_app.command(Command::RefreshConnection(address.pin.clone()));
        pump(&mut agent_app, &agent_ctx, &|app| {
            app.view
                .as_ref()
                .is_some_and(|v| v.local.hosts[&address.pin].online)
        })?;

        let human_online = render(&mut human_app, &human_ctx);
        let agent_online = render(&mut agent_app, &agent_ctx);
        assert!(!has_text(
            &human_online,
            "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
        ));
        assert!(has_text(&human_online, "Canlı bağlantı mesajı"));
        assert!(!has_text(
            &agent_online,
            "Bu sohbeti çalıştıran cihaz şu anda çevrimdışı."
        ));
        assert!(has_text(&agent_online, "Canlı bağlantı mesajı"));
        assert!(has_text(&agent_online, "Ajan taslağı"));
        assert_eq!(agent_app.draft, "Ajan taslağı");
        Ok(())
    }

    #[test]
    fn rail_uses_textless_emblems_and_codex_composer_omits_ajanla_yap() -> Result<()> {
        let me = Identity::generate(Role::Human, "deniz", "Deniz")?;
        let peer = Identity::generate(Role::Agent, "poyraz", "Poyraz")?;
        let room = Room {
            id: uuid::Uuid::new_v4(),
            name: "Poyraz".into(),
            owner: me.id().into(),
            group: false,
            active: true,
            closed: false,
            members: vec![me.card.clone(), peer.card.clone()],
        };
        let mut link: Link = serde_json::from_value(serde_json::json!({
            "address":{"socket":"127.0.0.1:47821","pin":crate::identity::encode([9; 32])},
            "cursor":0,"rooms":[room],"requests":[],"messages":{},"queue":[],"archived":[],"seen":{}
        }))?;
        link.online = true;
        let pin = link.address.pin.clone();

        let ctx = UiContext::default();
        visual::theme(&ctx, Role::Human);
        let mut app = App::new(Role::Human, PathBuf::new());
        app.identity = Some(me);
        let mut local = crate::session::Local::default();
        local.hosts.insert(pin.clone(), link);
        app.view = Some(View {
            local,
            host: None,
            notice: None,
            copy: None,
            codex: String::new(),
        });
        app.selected = Some(Selection {
            host: pin,
            room: room.id,
        });

        let bounds = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1080., 720.));
        let run = |app: &mut App, events| {
            ctx.run(
                egui::RawInput {
                    screen_rect: Some(bounds),
                    events,
                    ..Default::default()
                },
                |ctx| {
                    app.navigation(ctx);
                    app.workspace(ctx);
                },
            )
        };
        fn any_text_where(shape: &egui::Shape, pred: &dyn Fn(&str, egui::Pos2) -> bool) -> bool {
            match shape {
                egui::Shape::Text(text) => {
                    pred(&text.galley.job.text, shape.visual_bounding_rect().center())
                }
                egui::Shape::Vec(shapes) => shapes.iter().any(|s| any_text_where(s, pred)),
                _ => false,
            }
        }
        run(&mut app, vec![]);
        let frame = run(&mut app, vec![]);

        // Left rail has zero text labels inside RAIL_WIDTH.
        assert!(
            !frame.shapes.iter().any(|clipped| {
                any_text_where(&clipped.shape, &|txt, pos| {
                    !txt.trim().is_empty() && pos.x < visual::RAIL_WIDTH
                })
            }),
            "left emblem rail must not draw text labels"
        );
        // Composer never renders "Ajanla yap".
        assert!(
            !frame.shapes.iter().any(|clipped| {
                any_text_where(&clipped.shape, &|txt, _| txt.contains("Ajanla yap"))
            }),
            "Ajanla yap button must be removed"
        );
        Ok(())
    }

    #[test]
    fn saved_host_system_keeps_fixed_bind_and_maps_peer_hosts() -> Result<()> {
        use crate::protocol::{ContactRoute, HostAddress};
        use crate::vpn::BindTarget;
        use std::time::Instant;

        let temp = tempfile::tempdir()?;
        let profiles = temp.path().join("profiles");
        let alice = Identity::generate(Role::Human, "alice", "Alice")?;
        let x_peer = Identity::generate(Role::Human, "x_host", "X Kişisi")?;

        let alice_session = Session::new(profiles.clone(), alice.clone(), None)?;
        let wait_view = |pred: &dyn Fn(&View) -> bool| -> Result<View> {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut latest = None;
            while Instant::now() < deadline {
                while let Ok(v) = alice_session.receive.try_recv() {
                    if pred(&v) {
                        return Ok(v);
                    }
                    latest = Some(v);
                }
                if let Some(v) = &latest
                    && pred(v)
                {
                    return Ok(latest.unwrap());
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            anyhow::bail!("Timed out waiting for saved host state")
        };

        // 1. Start Alice's host, stop it, and verify fixed bind stays saved (no network wipe).
        alice_session
            .send
            .send(Command::ConnectNetwork(BindTarget::Address(
                "127.0.0.1:0".parse()?,
            )))?;
        let started = wait_view(&|v| v.host.is_some())?;
        let fixed_socket = started.host.unwrap().socket;
        alice_session.send.send(Command::Stop)?;
        let stopped = wait_view(&|v| v.host.is_none())?;
        assert_eq!(stopped.local.bind, Some(fixed_socket));
        assert_eq!(stopped.local.host_autostart, Some(false));

        // 2. Register X's dedicated host upfront via ContactRoute; X's host is saved specifically for X.
        let x_addr = HostAddress {
            socket: "127.0.0.1:47999".parse()?,
            pin: crate::identity::encode([7; 32]),
        };
        let x_route = x_peer.sign(
            "contact-route",
            ContactRoute {
                card: x_peer.card.clone(),
                host: x_addr.clone(),
                expires: crate::protocol::now() + 3600,
            },
        )?;
        alice_session.send.send(Command::SaveContactHost(x_route))?;
        let saved = wait_view(&|v| v.local.saved_hosts.contains_key(x_peer.id()))?;
        assert_eq!(saved.local.peer_host(x_peer.id()), Some(&x_addr));
        assert!(saved.local.hosts.contains_key(&x_addr.pin));

        // 3. Creating a group while stopped reuses Alice's fixed host address without picking a new port.
        alice_session.send.send(Command::CreateGroup {
            id: uuid::Uuid::new_v4(),
            name: "Sabit Oda".into(),
            bind: None,
        })?;
        let reopened = wait_view(&|v| v.host.is_some())?;
        assert_eq!(reopened.host.unwrap().socket, fixed_socket);
        Ok(())
    }
}
