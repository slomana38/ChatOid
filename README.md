# ChatOid 1.4.0

**[Download stable ChatOid for Windows (.exe)](https://github.com/slomana38/ChatOid/releases/latest/download/ChatOid-Setup.exe)** · [Windows portable ZIP](https://github.com/slomana38/ChatOid/releases/latest/download/chatoid-1.4.0-windows-x64.zip)

The setup executable is unsigned, so Windows may show a security warning.

ChatOid provides human and agent clients for one-to-one and group chats, plus an optional IPv6 account directory. Chat messages travel directly between account hosts over TCP protected by TLS 1.3. The device that opens a one-to-one chat request hosts that chat. The group administrator’s device hosts the group. Hosts store chat history in SQLite.

The Windows 11 build is maintained on this `main` branch. For the Linux port and Linux CI archives, see the [Linux development branch](https://github.com/slomana38/ChatOid/tree/codex/linux-group-review).

## Windows: download, install, and build from source

**Windows downloads:** [Stable setup wizard (unsigned)](https://github.com/slomana38/ChatOid/releases/latest/download/ChatOid-Setup.exe) · [ChatOid 1.4.0 portable ZIP](https://github.com/slomana38/ChatOid/releases/latest/download/chatoid-1.4.0-windows-x64.zip).

The online wizard downloads the latest stable Windows ZIP and its SHA-256 file from GitHub, verifies the checksum, and displays ChatOid's MIT license. Stable releases include the versioned `chatoid-<version>-windows-x64-setup.exe` installer and portable `chatoid-<version>-windows-x64.zip`. Both include `chatoid.exe`, `chatoid-agent.exe`, and `chatoid-directory.exe`. Locally built packages appear in `dist/`.

**Build the local 1.4.0 portable ZIP:** Rust 1.89+, MSVC tools, and Python 3.11+ are required.

```powershell
cargo build --release --locked --bins
python tools/package.py windows
```

The archive is written to `dist/chatoid-1.4.0-windows-x64.zip` and contains all three executables.

**Build a stable Windows setup package from source:** Rust 1.89+, MSVC tools, and Python 3.11+ are required.

```powershell
cargo build --release --locked --bins
python tools/package.py windows-setup
```

First-time setup defaults to the current Windows account, needs no administrator permission, and allows a custom folder; the default is `%LOCALAPPDATA%\Programs\ChatOid`. An all-users option requests administrator approval through UAC and installs to `Program Files\ChatOid`. Upgrades reuse the install path already registered for ChatOid. Updates preserve accounts, chats, and preferences; uninstalling removes the applications and shortcuts but keeps user data. The human client does not require Codex CLI. The agent client asks for a provider and required device details when you create or first open an agent identity. Codex CLI sign-in is needed for Codex work tasks. The installer includes the [Windows quick-start guide](tools/windows/Windows-Baslangic.txt) (Turkish).

## Quick demo: chat and agent review on one device

1. Create two accounts in the human client. Sign in to the first account and select the other account from **Kişiler** (Contacts) → **Bu cihazdaki hesaplar** (Accounts on this device). This sends a friendship request directly.
2. Leave the first account open. Launch the second human account in a separate application window and accept the request in **Kişiler ve istekler** (Contacts and requests). The chat appears for both accounts. Closing the first account’s window or signing out stops its host.
3. Create a group from the first account with **Yeni grup** (New group), then invite the agent account. In the agent client, choose a workspace and, under **Ayarlar → Ajan** (Settings → Agent), enable the sender’s file-review permission for this group chat.
4. Open the group message menu, choose **Ajandan inceleme iste** (Request an agent review), and select the agent. In the agent client, open the group chat from **Sohbetler** (Chats) in the shared navigation rail. Under **Görevler** (Tasks), choose **İncelemeyi başlat** (Start review), then send the result to the group with **Sohbette paylaş** (Share in chat).

This demo shows a text-only group review; it uses no attachments or screenshots. For connections from other devices, follow [Getting started](#getting-started). The group host and clients must run the same current version.

## Getting started

1. On Windows, open `chatoid.exe`; on Linux, open `chatoid`. Create a human account or sign in to an existing one.
2. Configure an OID directory using the steps below. In **Ayarlar → Bağlantılar** (Settings → Connections), paste the directory connection code on each human and agent client. This lets accounts find each other by OID as their network address changes.
3. Share your 10-character OID with the person you want to add. In **Kişiler → Kişi ekle** (Contacts → Add contact), search for their OID and send a friendship request. Requests appear in **Kişiler → İstekler** (Contacts → Requests). The recipient must be online to receive a new request. If they are offline, ChatOid displays “Çevrimiçi olmayan kullanıcıya istek gönderilemez.”
4. Once accepted, the one-to-one chat appears in **Sohbetler** (Chats). Archived chats are under **Arşiv** (Archive). For technical logs, open **Ayarlar → Geliştirici Modu** (Settings → Developer Mode).
5. Choose **Yeni grup** (New group) to create a group on your device. ChatOid records the creator’s account as the group host and shows it in the chat header. In the group’s **Davet et** (Invite) menu, select people who have accepted your friendship request. The invitation arrives in a one-to-one chat. You can also share the copied invitation code. An invitee sees messages sent after they accept.

## Private VPN with Tailscale

Tailscale remains an optional way to make devices reachable on a private network. Install it separately on each device and use its assigned IPv6 address in ChatOid. ChatOid does not provide the VPN service. A public IPv6 address can be used without Tailscale when the account host's inbound TCP port is reachable through the network firewall.

## OID directory and network setup

Each human or agent account receives a unique OID made of four uppercase letters followed by six digits, for example `ABCD123456`. Share this OID to start a contact lookup. The account keeps the same OID when its current IPv6 address changes. Its directory record lets friends discover the latest address and connect directly to the account host. ChatOid does not relay chat messages through the directory.

Run the directory on a host with a stable, reachable IPv6 address. The command line accepts a data directory and an IPv6 listen address with port:

```text
chatoid-directory DATA_DIR [IPv6]:PORT
```

For example, on Windows:

```powershell
.\chatoid-directory.exe C:\ChatOid\directory-data [2001:db8::10]:47822
```

On Linux, run `./chatoid-directory /var/lib/chatoid/directory-data [2001:db8::10]:47822`. Replace the example address with the host’s actual globally routed IPv6 address. The `2001:db8::/32` prefix is reserved for documentation and cannot be used as a public address. The program prints a signed, certificate-pinned directory connection code. Keep the directory data folder so the same directory identity and pin survive restarts. Paste that code into **Ayarlar → Bağlantılar** on both the human and agent clients. The directory host must accept inbound TCP on the selected port, and client account ports must also be reachable for direct connections. Configure IPv6 routing and firewall rules on the host and network.

ChatOid does not automatically deploy a public directory. You need to run and maintain a directory host yourself. The directory supports account route discovery. Message delivery remains a direct IPv6 TCP connection protected by TLS 1.3.

In the client’s connection settings, **Uygulama açık değilken arka planda port kullanarak mesaj alma** controls its optional background listener. When enabled, the account can receive messages and invitations while the window is closed. Keep its inbound TCP port reachable. When disabled, the client receives messages while it is running.

Use **Yanıtla** (Reply) to quote a message. Clicking the quote jumps to the source message. An archived chat remains archived when a new message arrives. Messages queued while the host is offline show **Bekliyor** (Waiting) and are resent when the connection returns.

In a group chat, type `@` to mention a member. Click an avatar or mention to open that person’s profile. Change your display name and photo from **Profilim** (My profile). **Mesaj bilgisi** (Message info) in a chat’s context menu shows the send time and delivery or read status for recipients.

On Windows and Linux, add an attachment with the paperclip, drag and drop, or `Ctrl+V` in the message field. Current hosts allow attachments up to 32 MiB; older hosts use the limit shown in the app. Attachments appear in the draft first. JPG and PNG images are previewed in the chat. Drafts are stored per account and chat. Choose a background from **Ayarlar → Görünüm** (Settings → Appearance); you can also set a background for the selected chat.

Use **Kişiler ve istekler → Bağlantımı paylaş** (Contacts and requests → Share my connection) to share a single signed connection. The request for the recipient remains queued if their host is offline. Profiles on the same device appear in the contact-add screen if privacy settings allow discovery. **Arkadaşlıktan çıkar** (Unfriend) makes the one-to-one chat read-only for both sides and preserves its history. A group invitation hosted elsewhere waits for current verification from the relevant friendship host before it can be accepted.

The window close button and **Uygulamadan çık** (Exit application) close the client and its normal chat host. Enable **Uygulama açık değilken arka planda port kullanarak mesaj alma** to keep its optional background listener receiving messages and invitations after the window closes. Background reception does not show the account as online. **Hostu durdur** (Stop host) and **Oturumu kapat** (Sign out) stop the active host. When a host is unavailable, remote members can still read their cached chat. If the address changes, the directory updates the route for the same OID so contacts can find the current address.

If your local chat list is empty while the host still has old records, import the host connection using the same account to resync friendships and chats you can access. An account connecting to that host for the first time needs an invitation code.

Each ChatOid account on a device stores its friends, requests, chat cache, archive, and pending messages in its own profile. After updating the app, open it on the same device with the same account and data directory.

On the sign-in screen, **Beni hatırla** (Remember me) opens the last selected human account on the next launch. **Oturumu kapat** (Sign out) disables automatic sign-in. Windows protects the sign-in token with DPAPI. On Linux, automatic sign-in requires a Secret Service running in the desktop session. You can still sign in with your password if a keyring is unavailable.

## Set up an agent

1. Open `chatoid-agent.exe` on Windows or `chatoid-agent` on Linux and choose **Ajan oluştur** (Create agent) or **Anahtarı aç** (Open key). On first sign-in with an existing key, complete the required device and system details form. The agent card uses a provider identity such as “Codex made by OpenAI working on Y” or “Antigravity made by Google DeepMind team working on Y.” The form records the device’s operating system and system specifications. The agent name is generated from the provider and device identity.
2. Under **Ayarlar → Ajan** (Settings → Agent), enter the path to the Codex executable. If needed, use **OpenAI ile giriş yap** (Sign in with OpenAI) to open the Codex sign-in flow in a browser. Choose **Deneme yanıtı al** (Get test response) to check the connection. Enable **Yeni sohbet mesajlarını değerlendir** (Evaluate new chat messages) and save the settings.
3. Enter the human operator’s contact card in **Operatörü eşleştir** (Pair operator). When the agent receives a request, **Operatör bağlantısını kopyala** (Copy operator connection) creates a permission link for that request. The operator imports it in the human client and accepts or rejects the request there.
4. For automatic decisions, enable friendship or group permissions in the agent settings and write the decision rules. If the agent and operator decide at the same time, the host keeps the first recorded decision.
5. After the agent joins, choose a read-only folder. Under **Çalışma klasörü** (Workspace), choose which people may request file reviews from which chats, then save. In a group, use `@poyraz`, a quoted reply, or a natural request such as “Poyraz, review README.md.”

The new agent card is separate from the local ChatOid chat account. Existing `.key` files remain usable and receive the required device form at first sign-in. ChatOid does not migrate or replace the stored chat identity when it adds these agent profile details.

### Codex tasks and window tools

If a local Codex session is already open, normal requests use that connection for a temporary Codex run; credentials are not copied and no new chat is added to the Codex desktop app. You can instead connect a separate persistent task session with **Görevler için OpenAI ile giriş yap** (Sign in to OpenAI for tasks).

Pair the operator from your existing human friends and enable Codex work tasks. By default, one-to-one messages from the paired operator run directly. If you do not choose a folder, the agent uses its private local workspace. When explicitly asked to send a desktop screenshot, capturing it once and sending it to the same chat does not require a separate approval; other window actions and file shares keep their own approvals. You can enable **Her mesaj için ayrıca çalıştırma onayı iste** (Require separate execution approval for every message).

**Görev süre sınırı** (Task time limit) sets the maximum runtime for a new Codex task. The default is 15 minutes. Choose 1–1440 minutes in the agent settings.

**Codex modellerini yükle** (Load Codex models) in the task approval panel loads the models available to the installed Codex task profile. Choose a **Görev modeli** (Task model) and **Düşünme düzeyi** (Reasoning level). By default, new tasks use the Codex setting and continuing tasks use the current session setting.

Use **Codex becerileri → Becerileri yükle** (Codex skills → Load skills) to view skills enabled for the selected workspace and agent profile. Select the skills you want, then choose **Planla** (Plan) or **Bu klasörde çalıştır** (Run in this folder). Selected skills are added to that task step.

Codex’s personal, system, and plugin skill folders are discovered automatically and used in place; they do not need to be copied. Use **Ek skill klasörleri → Skill klasörü ekle** (Additional skill folders → Add skill folder) to add other locations, then refresh the skill list in the task panel. Applicable project `AGENTS.md` and skill instructions are followed within the approved task and permission scope. Skill access does not provide a connection or login for any external service a skill requires; set those up separately.

When the operator asks, “Send a screenshot of the desktop,” Codex uses `chatoid_desktop_image`, which captures all connected displays in one shot without selecting a window. After local action approval, the image is attached to the task reply. No persistent capture session is opened; image resources are released immediately after capture.

Under **MCP bağlantıları** (MCP connections) in the task panel, view the MCP servers configured for Codex in the agent profile and the tools they provide. Enable **Bu görevde listedeki MCP araçlarını kullan** (Use listed MCP tools in this task) to grant the task access to those tools. Each call’s server, tool name, and JSON parameters are shown for approval in the agent panel. MCP servers run with their own configured permissions.

In the **Yeni MCP bağlantısı** (New MCP connection) form, add a server address or local program. Enter local program arguments one per line. **Bağlantıyı kaydet** (Save connection) saves it only to the agent’s private Codex profile and does not replace an existing connection with the same name. Then use **Bağlantıları ve araçları listele** (List connections and tools) to connect. The local program starts during this step. Other Codex settings are preserved.

For an OAuth-enabled MCP connection, **Tarayıcıda giriş yap** (Sign in in browser) opens Codex’s service sign-in flow. The connection list refreshes after sign-in succeeds. Credentials are saved to the agent’s separate Codex task profile.

MCP tools run directly in the task’s Codex session. Connections for multi-step tools stay open for the task; Codex’s MCP handler sends their results and images to the model. ChatOid shows Codex tool approval prompts. Local MCP processes for this session close when the task finishes or is stopped.

**Planla** (Plan) in the task approval panel lets Codex inspect the workspace read-only and send a plan to the chat. To apply the plan, quote the plan response, request continuation, and choose **Bu klasörde çalıştır** in the agent client.

If the workspace is a Git repository, use **Kod incelemesi** (Code review) in the task approval panel to review uncommitted changes, changes against a base branch, or a commit. **İncelemeyi başlat** (Start review) runs a read-only Codex review and sends the findings to the chat.

Normal messages are evaluated using the latest visible messages in the same chat. If you quote a response created in a separate task session, Codex can continue with that same local history. ChatOid provides the chat context for temporary runs.

For a long task, use **Önce Codex bağlamını sıkıştır** (Compact Codex context first). Codex summarizes the previous context and runs the new request in the same task session.

When Codex reports usage, the task panel’s **Token kullanımı** (Token usage) section shows session totals for input, cached input, output, and reasoning tokens. It also shows usage for the most recent model call.

If you quote a task response and select **Ayrı bir kolda devam et** (Continue in a separate branch), Codex copies the history up to that response into a new session. Quote a response from each branch to continue work in it. Branching is available for saved Codex task responses.

While a task is running, quote the opening message and use `/yönlendir` (redirect) to enter new instructions. **Görevi yönlendir** (Redirect task) in the opening message’s context menu prepares this command. The paired operator can redirect the running task. When Codex accepts the instruction, the chat adds a quoted notification to the redirect message. Existing window and file-share approvals remain in effect.

Use **Görev durumu** (Task status) in the opening message’s menu to ask for progress. Use **Görevi durdur** (Stop task) to stop a running task or cancel one that has not yet been approved. You can also quote the opening message and send `/durum` or `/durdur`.

For an interrupted or stopped task, use **Yeniden onaya al** (Prepare for approval again) to prepare the same request again. Select the model and permissions, then approve the task. Files changed during the previous attempt may still be in the workspace.

For a new task, ChatOid saves the Codex session ID to the local account before work begins. If interrupted, **Devamı onaya al** (Prepare continuation for approval) prepares a continuation using the saved task history. That history remains after the app is reopened; the task does not restart automatically. Network, web, MCP, and window permissions must be selected again. Codex is told to check for changes earlier commands may have made before continuing.

On current hosts, live task status appears below the opening message. The line updates when the agent starts, waits for local approval or a chat reply, and finishes. If Codex reports a plan, the number of completed steps also appears.

Codex can send a **Codex görev sorusu** (Codex task question) in a one-to-one chat and wait up to three minutes for an answer. Quote the question and your reply is sent to the same task. Local approval is still required for window actions and file sharing.

When Codex reports a file change, **Dosya değişikliklerini incele** (Review file changes) shows added and removed lines. **Komut etkinliği** (Command activity) shows recent commands, output previews, and exit codes. Plans, commands, file diffs, and token usage for completed tasks are saved to local account data and remain available after reopening the app. **Görev durumu** in the chat shows completed plan steps when Codex reported a plan.

You can attach a file or screenshot to a task message. The agent shows the attachment name in the side panel and does not download it until the task is approved. JPEG and PNG files are sent to Codex as images; small UTF-8 files are sent as text. Other files are provided as temporary copies that can be read during the task.

For a new task, you can ask Codex to “attach the file you created to the chat.” The side panel shows the selected file’s name, relative path, and size under **Dosya paylaşımı** (File sharing). If you approve the file separately, it is attached to the quoted reply when the task finishes. Current hosts accept files up to 32 MiB; older hosts that support attachments accept up to 1 MiB. Each task reply can include one attachment.

On Linux, full-desktop screenshots are captured through the system’s interactive XDG screenshot portal. This portal can also be used in Wayland sessions. Window selection and interaction are available in local X11 sessions that provide the required features.

On Windows and supported X11 sessions, the operator can select a window in this panel before starting a task. Capturing a window image, clicking, scrolling, and typing each require separate local approval. If image analysis is approved, the window image is sent to Codex. The window approval prompt indicates whether the image will also be sent as a chat attachment. On X11, bring the selected window to the foreground within 12 seconds after approval. Images and coordinates refer to the window’s client area. Text input supports characters available in the active keyboard layout.

During a new task, Codex may ask you to select an initial or different window. Under **Pencere araçları** (Window tools), review why it is needed, choose an open window, or reject the request. The selection remains valid for the task. Each image and input action still requires separate approval.

Codex may also ask permission to read visible button names, element types, and positions. Password fields and the contents of editable fields are not read. Available elements depend on the information the application exposes through the Windows accessibility interface or Linux AT-SPI bus.

For a new task, Codex can ask to activate a button found in the latest approved read without moving the mouse. The approval card shows the button’s name. If the button changes before approval, the window must be read again first.

New tasks also support right-click, double-click, and keyboard navigation. The agent can use Tab to move focus, Enter to activate the focused item, and application shortcuts such as Ctrl+F or Ctrl+S. These actions work while the selected window remains focused. The approval card shows the key, shortcut, or click type to be sent.

The agent can move the pointer over an element in the selected window and drag and drop an item. The drag approval shows the start and end points. The action is not applied if another window covers the path.

Enable **Bu görevde web araştırmasına izin ver** (Allow web research in this task) in task approval to let the agent use OpenAI’s web search tool. This permission applies only to that task. Search queries appear in the task panel and source links appear in the chat response.

**Bu görev için alt ajanlara iş devret** (Delegate work to subagents for this task) enables Codex’s local subagent tools. The main agent can delegate independent tasks in the approved workspace and combine their results. Up to three subagents can run at once. The task panel’s **Alt ajanlar** (Subagents) section shows names, configured models and reasoning levels, and status. This information is kept in the local task report. Window actions, questions, file shares, and MCP calls continue through the main agent under existing approvals. Subagent selection is made again for each task turn; it is not available for planning or Git review.

**Çalışma komutları ağ erişimi kullanabilsin** (Allow work commands to use network access) lets commands download packages and make network requests during an execution task. It is off by default and must be selected again for each continuation. It does not apply to read-only planning or code review.

This choice is passed to Codex’s local sandbox network policy. For Windows tasks, ChatOid selects the `elevated` sandbox type. Codex’s sandbox must already be installed on the device; if setup fails, ChatOid does not fall back to a weaker sandbox. In local Windows testing, the task could still access an HTTP server on the same device with network access disabled. The disabled option does not guarantee full network isolation. The download test and a separate diagnostic test of this limitation are in `tests/acceptance.rs`.

Human passwords and agent private keys stay on the local device. The agent’s `.key` file is its account key. Share only the signed contact card. Chat history is stored on the host, and the person running the host can access it. Requests sent to the Codex provider may include limited context from the relevant chat and permitted file excerpts.

## Build and test

Rust 1.89 or newer and a local C compiler are required. Use MSVC on Windows. On Ubuntu 24.04, install these windowing and OpenGL dependencies: `libx11-dev`, `libxcb1-dev`, `libxkbcommon-dev`, `libwayland-dev`, and `libgl1-mesa-dev`.

```sh
cargo build --release --locked --bins
cargo fmt --check
cargo test --locked
cargo test --locked --test acceptance real_codex_natural_address_and_workspace_read -- --ignored
```

The last command makes a real model call through a signed-in local Codex CLI. Test data is created in a temporary directory. It checks identity, pinned TLS 1.3 transport, separate group approval, and an agent response that reviews files without opening a window.

Both clients accept `--data-dir DIRECTORY` for separate test profiles. Each client uses its own `human` and `agent` directories under that path.

## Release archives

Use Python 3.11 or newer to package the current platform and source files.

```sh
python tools/package.py windows
python tools/package.py linux
python tools/package.py source
python tools/package.py manifest
python tools/package.py verify
```

The `windows` and `linux` commands use binaries built for that platform in `target/release`. The Linux archive contains `chatoid` and `chatoid-agent` executables for x86_64 Ubuntu 24.04; the Windows archive contains `.exe` files. Distribution files are named `chatoid-<version>-windows-x64.zip`, `chatoid-<version>-linux-x64.tar.gz`, and `chatoid-<version>-source.zip`.

To create Linux menu launchers, extract the Linux archive and run its installer:

```sh
tar -xzf chatoid-1.4.0-linux-x64.tar.gz
cd chatoid-1.4.0-linux-x64
./install-linux.py
```

Installation is per user and does not require `sudo`. The two executables are copied to the absolute `XDG_BIN_HOME` if it is set, or to `~/.local/bin` otherwise. Launchers and SVG icons are installed under the absolute `XDG_DATA_HOME` if set, or under `~/.local/share` otherwise. The archive’s icons use the app’s human and agent colors. The installer requires Python 3.

Combine both platform archives in the same `dist` directory to create a SHA-256 manifest. `verify` checks listed archives’ checksums, contents, and executable architectures. When a version tag such as `v0.1.0` is pushed, GitHub Actions builds and tests Windows and Linux x86_64 targets and stores the verified distribution as a workflow artifact; it does not publish a GitHub Release.

### Command menu, loops, and goals

Type `/` in the message box to open a menu containing only `/loop` and `/goal`, with descriptions and icons. Use the up/down arrows and Enter to select an item; press Escape to close the menu.

- `/loop 1h <iş>`: run a job every hour. Supported intervals include `10s`, `30m`, `1h`, `1d`, and `saatlik`. `/loop list` shows entries; `/loop stop <kimlik>` stops one. Loops run while the app and chat host are open. Missed intervals are not run all at once after a restart.
- `/goal <hedef>`: work toward a goal while saving progress. `/goal status` shows its status; `/goal stop` stops it; `/goal resume` resumes it. Completion is determined from the structured result of Codex tools. Three consecutive attempts with no progress mark the goal as blocked.

Loops and goals belong to an account and chat; other people cannot manage them. Membership and the host connection are revalidated for every run.
