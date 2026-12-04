use crate::identity::Role;

use eframe::egui::{
    self, Align2, Color32, FontId, Pos2, Rect, RichText, Shape, Stroke, Ui, Vec2, pos2, vec2,
};

pub const INK: Color32 = Color32::from_rgb(237, 246, 242);
pub const MUTED: Color32 = Color32::from_rgb(167, 181, 185);
pub const INVALID: Color32 = Color32::from_rgb(239, 111, 124);

pub fn install_auth_font(ctx: &egui::Context) {
    #[cfg(windows)]
    let mut paths = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .into_iter()
        .map(|dir| dir.join("Fonts").join("seguisb.ttf"));
    #[cfg(not(windows))]
    let mut paths = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
        "/usr/share/fonts/dejavu-sans-fonts/DejaVuSans-Bold.ttf",
        "/System/Library/Fonts/Supplemental/Arial Bold.ttf",
    ]
    .into_iter()
    .map(std::path::PathBuf::from);
    let Some(bytes) = paths.find_map(|path| std::fs::read(path).ok()) else {
        return;
    };
    let mut fonts = egui::FontDefinitions::default();
    let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
    fonts.font_data.insert(
        "auth-semibold".into(),
        egui::FontData::from_owned(bytes).into(),
    );
    family.insert(0, "auth-semibold".into());
    fonts
        .families
        .insert(egui::FontFamily::Name("auth-semibold".into()), family);
    ctx.set_fonts(fonts);
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("chatoid-auth-font"), true));
}

pub fn auth_text<'a>(ui: &Ui, value: &'a mut String, hint: &str) -> egui::TextEdit<'a> {
    let custom = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(egui::Id::new("chatoid-auth-font")))
        .unwrap_or(false);
    let family = if custom {
        egui::FontFamily::Name("auth-semibold".into())
    } else {
        egui::FontFamily::Proportional
    };
    let font = FontId::new(15., family);
    egui::TextEdit::singleline(value)
        .font(font.clone())
        .hint_text(RichText::new(hint).font(font).color(MUTED))
        .horizontal_align(egui::Align::Center)
        .vertical_align(egui::Align::Center)
}

pub fn field_rules(ui: &Ui, field: &egui::Response, invalid: bool, rule: &str) {
    if invalid {
        ui.painter().rect_stroke(
            field.rect,
            8.,
            Stroke::new(1.5_f32, INVALID),
            egui::StrokeKind::Inside,
        );
    }
    if ui.is_rect_visible(field.rect) && (field.hovered() || field.has_focus()) {
        egui::Popup::from_response(field)
            .kind(egui::PopupKind::Tooltip)
            .sense(egui::Sense::empty())
            .align(egui::RectAlign::RIGHT_START)
            .align_alternatives(&[egui::RectAlign::LEFT_START, egui::RectAlign::TOP_END])
            .gap(7.)
            .frame(
                egui::Frame::new()
                    .fill(Color32::from_rgb(8, 9, 11))
                    .stroke(Stroke::new(
                        1_f32,
                        if invalid {
                            INVALID
                        } else {
                            Color32::from_gray(54)
                        },
                    ))
                    .corner_radius(7.)
                    .inner_margin(8),
            )
            .show(|ui| {
                ui.set_max_width(155.);
                ui.label(RichText::new(rule).size(12.).color(INK));
            });
    }
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub base: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub border: Color32,
    pub accent: Color32,
    pub tint: Color32,
    pub chrome: Color32,
}

pub fn palette(role: Role) -> Palette {
    let colors = match role {
        Role::Human => [
            [17, 23, 27],
            [23, 31, 36],
            [34, 45, 52],
            [51, 67, 75],
            crate::branding::accent(false),
            [30, 64, 72],
            [27, 37, 43],
        ],
        Role::Agent => [
            [22, 20, 30],
            [30, 27, 40],
            [43, 39, 56],
            [63, 57, 80],
            crate::branding::accent(true),
            [60, 47, 89],
            [35, 31, 49],
        ],
    };
    let [base, panel, raised, border, accent, tint, chrome] =
        colors.map(|[r, g, b]| Color32::from_rgb(r, g, b));
    Palette {
        base,
        panel,
        raised,
        border,
        accent,
        tint,
        chrome,
    }
}

fn current(ctx: &egui::Context) -> Palette {
    ctx.data(|data| data.get_temp::<Palette>(egui::Id::new("chatoid-palette")))
        .unwrap_or_else(|| palette(Role::Human))
}

pub fn theme(ctx: &egui::Context, role: Role) {
    let colors = palette(role);
    ctx.data_mut(|data| data.insert_temp(egui::Id::new("chatoid-palette"), colors));
    let mut style = (*ctx.style()).clone();
    let mut visuals = egui::Visuals::dark();
    visuals.panel_fill = colors.base;
    visuals.window_fill = colors.panel;
    visuals.extreme_bg_color = colors.base;
    visuals.faint_bg_color = colors.panel;
    visuals.override_text_color = Some(INK);
    visuals.weak_text_color = Some(MUTED);
    visuals.hyperlink_color = colors.accent;
    visuals.selection.bg_fill = colors.tint;
    visuals.selection.stroke = Stroke::new(1_f32, colors.accent);
    visuals.widgets.inactive.bg_fill = colors.raised;
    visuals.widgets.inactive.weak_bg_fill = colors.raised;
    visuals.widgets.inactive.bg_stroke = Stroke::new(1_f32, colors.border);
    visuals.widgets.hovered.bg_fill = colors.tint;
    visuals.widgets.hovered.weak_bg_fill = colors.tint;
    visuals.widgets.hovered.bg_stroke = Stroke::new(1.2_f32, colors.accent.gamma_multiply(0.82));
    visuals.widgets.hovered.expansion = 1.0;
    visuals.widgets.active.bg_fill = colors.tint;
    visuals.widgets.active.weak_bg_fill = colors.tint;
    visuals.widgets.active.bg_stroke = Stroke::new(1.4_f32, colors.accent);
    visuals.widgets.active.expansion = -0.5;
    visuals.widgets.open.bg_fill = colors.tint;
    visuals.widgets.open.weak_bg_fill = colors.tint;
    visuals.widgets.open.bg_stroke = Stroke::new(1.2_f32, colors.accent.gamma_multiply(0.75));
    visuals.widgets.noninteractive.bg_stroke = Stroke::new(1_f32, colors.border);
    visuals.interact_cursor = Some(egui::CursorIcon::PointingHand);
    style.animation_time = 0.16;
    visuals.window_corner_radius = 14.into();
    for widgets in [
        &mut visuals.widgets.inactive,
        &mut visuals.widgets.hovered,
        &mut visuals.widgets.active,
        &mut visuals.widgets.open,
    ] {
        widgets.corner_radius = 8.into();
    }
    style.visuals = visuals;
    style.spacing.item_spacing = vec2(10., 8.);
    style.spacing.button_padding = vec2(12., 7.);
    style.spacing.interact_size.y = 32.;
    style.spacing.text_edit_width = 280.;
    ctx.set_style(style);
}

pub fn primary<'a>(ui: &Ui, label: &'a str) -> egui::Button<'a> {
    let colors = current(ui.ctx());
    egui::Button::new(RichText::new(label).strong().color(colors.base))
        .fill(colors.accent)
        .stroke(Stroke::new(1_f32, colors.accent))
        .corner_radius(8.)
}

pub fn password_eye(ui: &mut Ui, rect: Rect, revealed: bool) -> egui::Response {
    let response = ui.put(
        rect,
        egui::Button::new("").min_size(rect.size()).frame(false),
    );
    let label = if revealed {
        "Parolayı gizle"
    } else {
        "Parolayı göster"
    };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    let colors = current(ui.ctx());
    let color = if response.hovered() || response.has_focus() || revealed {
        colors.accent
    } else {
        MUTED
    };
    let center = response.rect.center();
    let left = center - vec2(8., 0.);
    let right = center + vec2(8., 0.);
    let stroke = Stroke::new(1.4_f32, color);
    let draw = ui.painter();
    draw.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
        [left, center + vec2(0., -10.), right],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    draw.add(egui::epaint::QuadraticBezierShape::from_points_stroke(
        [left, center + vec2(0., 10.), right],
        false,
        Color32::TRANSPARENT,
        stroke,
    ));
    draw.circle_filled(center, 2.2, color);
    if revealed {
        draw.line_segment([center + vec2(-8., 7.), center + vec2(8., -7.)], stroke);
    }
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(label)
}

pub fn app_icon(role: Role) -> egui::IconData {
    let size = 48;
    egui::IconData {
        rgba: crate::branding::icon_rgba(role == Role::Agent, size),
        width: size,
        height: size,
    }
}

pub fn brand(ui: &mut Ui, label: &str) {
    brand_mark(ui, label, 32., 20.);
}

pub fn workspace_mark(ui: &mut Ui, label: &str) {
    let colors = current(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(34.), egui::Sense::hover());
    ui.painter().rect_filled(rect, 11., colors.accent);
    glyph(ui.painter(), rect.center(), 10., colors.base);
    response.on_hover_text(label);
}

fn brand_mark(ui: &mut Ui, label: &str, side: f32, title_size: f32) {
    let colors = current(ui.ctx());
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
        ui.painter().rect_filled(rect, 8., colors.accent);
        glyph(ui.painter(), rect.center(), side * 0.28, colors.base);
        ui.label(
            RichText::new(label)
                .size(title_size)
                .strong()
                .color(colors.accent),
        );
    });
}

fn glyph(painter: &egui::Painter, center: Pos2, radius: f32, color: Color32) {
    let a = center + vec2(-radius, radius * 0.54);
    let b = center + vec2(0., -radius * 0.66);
    let c = center + vec2(radius, radius * 0.54);
    painter.add(Shape::line(
        vec![a, b, c],
        Stroke::new(radius * 0.14, color),
    ));
    for p in [a, b, c] {
        painter.circle_filled(p, radius * 0.19, color);
    }
}

pub fn network(ui: &mut Ui, size: Vec2, role: Role, activity: Option<f64>) -> Option<Role> {
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let paint = ui.painter_at(rect.shrink(1.));
    let colors = palette(role);
    let accent = colors.accent;
    paint.rect_filled(rect, 18., colors.panel);
    let center = pos2(rect.center().x, rect.top() + rect.height() * 0.54);
    let scale = (rect.width().min(rect.height()) * 0.32).min(165.);
    for y in 1..(rect.height() / 22.) as u32 {
        for x in 1..(rect.width() / 22.) as u32 {
            paint.circle_filled(
                rect.min + vec2(x as f32 * 22., y as f32 * 22.),
                0.9,
                colors.border,
            );
        }
    }
    for ring in [0.45, 0.73, 1., 1.21] {
        paint.circle_stroke(center, scale * ring, Stroke::new(1_f32, colors.border));
    }
    let time = ui.input(|input| input.time) as f32;
    let angle = time * 0.34;
    for (radius, phase, tick_count) in [(scale * 0.74, -angle, 44_u32), (scale * 1.14, angle, 64)] {
        for tick in 0..tick_count {
            let theta = phase + std::f32::consts::TAU * tick as f32 / tick_count as f32;
            let ray = vec2(theta.cos(), theta.sin());
            let graduated = tick % 4 == 0;
            paint.line_segment(
                [
                    center + ray * (radius - if graduated { 5. } else { 2. }),
                    center + ray * radius,
                ],
                Stroke::new(
                    1_f32,
                    accent.gamma_multiply(if graduated { 0.65 } else { 0.29 }),
                ),
            );
        }
    }
    for index in 0..3 {
        let start = angle + std::f32::consts::TAU * index as f32 / 3.;
        let points = (0..=20)
            .map(|step| {
                let theta = start + step as f32 * 0.042;
                center + vec2(theta.cos(), theta.sin()) * (scale * 1.04)
            })
            .collect();
        paint.add(Shape::line(
            points,
            Stroke::new(2_f32, accent.gamma_multiply(0.55)),
        ));
    }
    if ui.is_rect_visible(rect) {
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(33));
    }
    let people = center + vec2(-scale * 0.86, -scale * 0.53);
    let agent = center + vec2(scale * 0.86, scale * 0.50);
    let curve = egui::epaint::CubicBezierShape::from_points_stroke(
        [
            people,
            people + vec2(scale * 0.92, -scale * 0.27),
            agent + vec2(-scale * 0.81, scale * 0.40),
            agent,
        ],
        false,
        Color32::TRANSPARENT,
        Stroke::new(2_f32, accent.gamma_multiply(0.55)),
    );
    let elapsed = activity.map(|started| ui.input(|i| i.time) - started);
    if let Some(elapsed) = elapsed.filter(|elapsed| (0. ..0.72).contains(elapsed)) {
        let t = 1. - (1. - (elapsed / 0.72) as f32).powi(2);
        let point = curve.sample(if role == Role::Agent { t } else { 1. - t });
        paint.circle_filled(point, 13., accent.gamma_multiply(0.27));
        paint.circle_filled(point, 4.5, accent);
        ui.ctx()
            .request_repaint_after(std::time::Duration::from_millis(16));
    }
    paint.add(curve);
    paint.circle_filled(center, 37., colors.base);
    paint.circle_stroke(center, 37., Stroke::new(1_f32, accent));
    glyph(&paint, center, 17., accent);
    paint.text(
        rect.left_top() + vec2(22., 24.),
        Align2::LEFT_TOP,
        "Hesap türünü seç",
        FontId::proportional(22.),
        INK,
    );
    let mut choice = None;
    for (point, target, label, method) in [
        (people, Role::Human, "İnsan", "Kullanıcı adı ve parola"),
        (agent, Role::Agent, "Ajan", ".key dosyası"),
    ] {
        let tile = Rect::from_center_size(point, vec2(149., 70.));
        let id = ui.id().with(("role", target == Role::Agent));
        let response = ui.interact(tile, id, egui::Sense::click());
        let selected = role == target;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::SelectableLabel,
                true,
                selected,
                format!("{label} hesabı, {method}"),
            )
        });
        let hovered = response.hovered();
        if hovered {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        if response.clicked() && !selected {
            choice = Some(target);
        }
        let glow = ui.ctx().animate_bool_with_time(
            id.with("glow"),
            selected || hovered || response.has_focus(),
            0.16,
        );
        let color = palette(target).accent;
        if glow > 0. {
            paint.rect_filled(tile.expand(5.), 17., color.gamma_multiply(glow * 0.15));
        }
        paint.rect_filled(
            tile,
            13.,
            if selected { colors.raised } else { colors.base },
        );
        paint.rect_stroke(
            tile,
            13.,
            Stroke::new(
                1_f32,
                if selected || hovered || response.has_focus() {
                    color
                } else {
                    colors.border
                },
            ),
            egui::StrokeKind::Inside,
        );
        let symbol = tile.left_center() + vec2(20., 0.);
        paint.circle_filled(symbol, 13., color.gamma_multiply(0.23));
        if target == Role::Human {
            paint.circle_filled(symbol + vec2(0., -3.), 3., color);
            paint.line_segment(
                [symbol + vec2(-5., 5.), symbol + vec2(5., 5.)],
                Stroke::new(2_f32, color),
            );
        } else {
            paint.circle_stroke(symbol + vec2(-3., -2.), 3.5, Stroke::new(1.4_f32, color));
            paint.line_segment([symbol, symbol + vec2(6., 6.)], Stroke::new(1.4_f32, color));
            paint.line_segment(
                [symbol + vec2(3., 4.), symbol + vec2(6., 1.)],
                Stroke::new(1.4_f32, color),
            );
        }
        let origin = tile.left_top() + vec2(39., 16.);
        paint.text(
            origin,
            Align2::LEFT_TOP,
            label,
            FontId::proportional(17.),
            if selected { color } else { INK },
        );
        paint.text(
            origin + vec2(0., 25.),
            Align2::LEFT_TOP,
            method,
            FontId::proportional(11.),
            MUTED,
        );
        if selected {
            paint.circle_filled(tile.right_top() + vec2(-11., 11.), 3., color);
        }
    }
    paint.text(
        rect.left_bottom() + vec2(22., -21.),
        Align2::LEFT_BOTTOM,
        if role == Role::Human {
            "İnsan girişi seçili"
        } else {
            "Ajan girişi seçili"
        },
        FontId::proportional(13.),
        accent,
    );
    paint.rect_stroke(
        rect,
        18.,
        Stroke::new(1_f32, colors.border),
        egui::StrokeKind::Inside,
    );
    choice
}

pub fn avatar(ui: &mut Ui, name: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    draw_avatar(ui.painter(), rect, name, current(ui.ctx()));
}

fn draw_avatar(painter: &egui::Painter, rect: Rect, name: &str, colors: Palette) {
    let initial = name
        .chars()
        .next()
        .unwrap_or('?')
        .to_uppercase()
        .to_string();
    painter.circle_filled(rect.center(), rect.width() * 0.5, colors.tint);
    painter.text(
        rect.center(),
        Align2::CENTER_CENTER,
        initial,
        FontId::proportional(15.),
        colors.accent,
    );
}

pub fn chat_row(
    ui: &mut Ui,
    name: &str,
    preview: &str,
    time: &str,
    unread: usize,
    targeted: bool,
    selected: bool,
    peer: Option<(
        &crate::identity::Card,
        Option<&crate::protocol::AvatarPhoto>,
    )>,
) -> egui::Response {
    let colors = current(ui.ctx());
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), 58.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, name)
    });
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        selected || response.hovered() || response.has_focus(),
        0.15,
    );
    let fill = colors.panel.lerp_to_gamma(
        if selected {
            colors.tint.gamma_multiply(0.68)
        } else {
            colors.raised
        },
        hover_t,
    );
    let paint = ui.painter_at(rect);
    paint.rect_filled(rect, 9., fill);
    if hover_t > 0. {
        paint.rect_stroke(
            rect,
            9.,
            Stroke::new(
                1_f32,
                if selected {
                    colors.accent.gamma_multiply(0.45 * hover_t)
                } else {
                    colors.border.gamma_multiply(0.85 * hover_t)
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    if hover_t > 0. {
        let bar_h = if selected { 24. } else { 14. * hover_t };
        paint.rect_filled(
            Rect::from_center_size(rect.left_center() + vec2(2.2, 0.), vec2(2.6, bar_h)),
            1.5,
            colors
                .accent
                .gamma_multiply(if selected { 1. } else { 0.65 * hover_t }),
        );
    }
    let shift = vec2(1.5 * hover_t, 0.);
    let avatar = Rect::from_center_size(
        pos2(rect.left() + 29., rect.center().y) + shift * 0.5,
        Vec2::splat(38.),
    );
    if let Some((card, photo)) = peer {
        draw_participant_avatar(ui, avatar, card, photo);
    } else {
        draw_avatar(&paint, avatar, name, colors);
    }
    let x = rect.left() + 57. + shift.x;
    let name_width = (rect.width() - 115.).max(28.);
    let mut title =
        egui::text::LayoutJob::simple(name.to_owned(), FontId::proportional(14.), INK, name_width);
    title.wrap.max_rows = 1;
    paint.galley(pos2(x, rect.top() + 10.), paint.layout_job(title), INK);
    let mut detail = egui::text::LayoutJob::simple(
        preview.to_owned(),
        FontId::proportional(12.),
        MUTED,
        (rect.width() - if unread > 0 { 105. } else { 66. }).max(30.),
    );
    detail.wrap.max_rows = 1;
    paint.galley(pos2(x, rect.top() + 32.), paint.layout_job(detail), MUTED);
    paint.text(
        rect.right_top() + vec2(-11., 11.),
        Align2::RIGHT_TOP,
        time,
        FontId::proportional(11.),
        if unread > 0 { colors.accent } else { MUTED },
    );
    if unread > 0 {
        let count = if unread > 99 {
            "99+".to_owned()
        } else {
            unread.to_string()
        };
        let count = if targeted { format!("@{count}") } else { count };
        let center = rect.right_bottom() + vec2(-22., -17.);
        let badge = Rect::from_center_size(center, vec2(12. + 6. * count.len() as f32, 18.));
        paint.rect_filled(badge.expand(1.5), 10., colors.accent.gamma_multiply(0.18));
        paint.rect_filled(badge, 9., colors.accent);
        paint.text(
            center,
            Align2::CENTER_CENTER,
            count,
            FontId::proportional(10.5),
            colors.base,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn chat_background(ui: &Ui, rect: Rect) {
    let colors = current(ui.ctx());
    let paint = ui.painter_at(rect);
    let dot = colors.border.gamma_multiply(0.62);
    let line = Stroke::new(1.1_f32, colors.border.gamma_multiply(0.90));
    let node = Stroke::new(1.1_f32, colors.accent.gamma_multiply(0.36));
    const TILE: f32 = 116.;
    for row in 0..(rect.height() / TILE).ceil() as u32 {
        for column in 0..=(rect.width() / TILE).ceil() as u32 {
            let stagger = if row % 2 == 0 { 0. } else { TILE / 2. };
            let center = rect.min
                + vec2(
                    (column as f32 + 0.5) * TILE - stagger,
                    (row as f32 + 0.5) * TILE,
                );
            for offset in [vec2(-43., -38.), vec2(44., 31.), vec2(26., -46.)] {
                paint.circle_filled(center + offset, 1.5, dot);
            }
            match (column + 2 * row) % 3 {
                0 => {
                    let a = center + vec2(-29., 17.);
                    let b = center + vec2(30., -19.);
                    paint.add(Shape::line(
                        vec![a, center + vec2(-11., 17.), center + vec2(14., -19.), b],
                        line,
                    ));
                    paint.circle_stroke(a, 5., node);
                    paint.circle_stroke(b, 5., node);
                    paint.circle_filled(center + vec2(-24., -21.), 2., dot);
                }
                1 => {
                    paint.circle_stroke(center, 18., line);
                    paint.circle_stroke(center, 27., line);
                    paint.circle_stroke(center + vec2(19., -19.), 5., node);
                    paint.circle_filled(center, 2.5, dot);
                    paint.line_segment([center + vec2(29., 12.), center + vec2(38., 12.)], line);
                }
                _ => {
                    let top = center + vec2(0., -24.);
                    let left = center + vec2(-25., 12.);
                    let right = center + vec2(25., 12.);
                    paint.add(Shape::closed_line(vec![top, left, right], line));
                    for point in [top, left, right] {
                        paint.circle_stroke(point, 4., node);
                    }
                    paint.circle_filled(center, 2., dot);
                }
            }
        }
    }
}

pub fn composer_reply(ui: &mut Ui, name: &str, text: &str) -> bool {
    let colors = current(ui.ctx());
    let content = egui::Frame::new()
        .fill(colors.raised)
        .corner_radius(8)
        .inner_margin(egui::Margin {
            left: 12,
            right: 5,
            top: 3,
            bottom: 3,
        })
        .show(ui, |ui| {
            ui.allocate_ui_with_layout(
                vec2(ui.available_width(), 34.),
                egui::Layout::right_to_left(egui::Align::Center),
                |ui| {
                    let dismiss =
                        composer_icon_button(ui, Outline::Cross, "Alıntıyı kaldır", false);
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(name).color(colors.accent).strong().size(12.),
                                )
                                .truncate(),
                            );
                            let snippet = text
                                .lines()
                                .find(|line| !line.trim().is_empty())
                                .unwrap_or(text);
                            ui.add(
                                egui::Label::new(RichText::new(snippet).color(MUTED).size(12.))
                                    .truncate(),
                            );
                        });
                    });
                    dismiss.clicked()
                },
            )
            .inner
        });
    let rect = content.response.rect;
    ui.painter().line_segment(
        [
            rect.left_top() + vec2(5., 7.),
            rect.left_bottom() + vec2(5., -7.),
        ],
        Stroke::new(2_f32, colors.accent),
    );
    content.inner
}

pub fn wallpaper(ui: &Ui, rect: Rect, settings: &super::preferences::Wallpaper) {
    use super::preferences::Background;
    if !rect.is_positive() {
        return;
    }
    let paint = ui.painter_at(rect);
    match settings.background {
        Background::Orbit => {
            paint.rect_filled(rect, 0., current(ui.ctx()).base);
            chat_background(ui, rect);
        }
        Background::Plain => {
            let [r, g, b] = settings.color;
            paint.rect_filled(rect, 0., Color32::from_rgb(r, g, b));
        }
        Background::Photo => {
            paint.rect_filled(rect, 0., current(ui.ctx()).base);
            if let Some(path) = &settings.photo {
                let id = egui::Id::new(("wallpaper", path));
                let existing = ui
                    .ctx()
                    .data(|data| data.get_temp::<Option<egui::TextureHandle>>(id));
                let load = || {
                    let mut reader = image::ImageReader::open(path)
                        .ok()?
                        .with_guessed_format()
                        .ok()?;
                    let mut limits = image::Limits::default();
                    limits.max_image_width = Some(1600);
                    limits.max_image_height = Some(1200);
                    limits.max_alloc = Some(32 * 1024 * 1024);
                    reader.limits(limits);
                    let image = reader.decode().ok()?.into_rgba8();
                    let cg = egui::ColorImage::from_rgba_unmultiplied(
                        [image.width() as usize, image.height() as usize],
                        image.as_raw(),
                    );
                    let texture = ui.ctx().load_texture(
                        "Sohbet arka planı",
                        cg,
                        egui::TextureOptions::LINEAR,
                    );
                    Some(texture)
                };
                let texture = existing.unwrap_or_else(|| {
                    let loaded = load();
                    ui.ctx()
                        .data_mut(|data| data.insert_temp(id, loaded.clone()));
                    loaded
                });
                if let Some(texture) = texture {
                    let size = texture.size_vec2();
                    let scale = (rect.width() / size.x).max(rect.height() / size.y);
                    paint.image(
                        texture.id(),
                        Rect::from_center_size(rect.center(), size * scale),
                        Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
                        Color32::WHITE,
                    );
                }
            }
        }
    }
    paint.rect_filled(
        rect,
        0.,
        Color32::from_black_alpha((u16::from(settings.dim) * 255 / 100) as u8),
    );
}

pub fn draft_image(ui: &mut Ui, path: &std::path::Path) {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(extension.as_str(), "png" | "jpg" | "jpeg") {
        return;
    }
    let id = egui::Id::new(("draft-image", path));
    let cached = ui
        .ctx()
        .data(|data| data.get_temp::<Option<egui::TextureHandle>>(id));
    let texture = cached.unwrap_or_else(|| {
        let load = || {
            let mut reader = image::ImageReader::open(path)
                .ok()?
                .with_guessed_format()
                .ok()?;
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(6400);
            limits.max_image_height = Some(6400);
            limits.max_alloc = Some(128 * 1024 * 1024);
            reader.limits(limits);
            let image = reader.decode().ok()?.thumbnail(96, 56).to_rgba8();
            let color = egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            );
            Some(
                ui.ctx()
                    .load_texture("Ek önizlemesi", color, egui::TextureOptions::LINEAR),
            )
        };
        let loaded = load();
        ui.ctx()
            .data_mut(|data| data.insert_temp(id, loaded.clone()));
        loaded
    });
    if let Some(texture) = texture {
        ui.image((texture.id(), texture.size_vec2()));
    }
}

const BUBBLE_PADDING: f32 = 9.;
const MESSAGE_SIZE: f32 = 14.;
const STAMP_SIZE: f32 = 10.5;

pub struct BubbleSize {
    width: f32,
    inline_stamp: bool,
}

pub fn measure_bubble(
    ui: &Ui,
    body: &str,
    stamp: &str,
    extra_width: f32,
    checks: u8,
) -> BubbleSize {
    let width_of = |text: &str, size| {
        ui.painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(size), INK)
            .size()
            .x
    };
    let body_width = body
        .lines()
        .map(|line| width_of(line, MESSAGE_SIZE))
        .fold(0_f32, f32::max);
    let stamp_width = width_of(stamp, STAMP_SIZE) + if checks > 0 { 18. } else { 0. };
    let lane = ui.available_width();
    let maximum = (lane * 0.70).clamp(1., 414.);
    let inline_width = body_width + stamp_width + 10.;
    let inline_stamp = !body.contains('\n') && inline_width <= maximum;
    let content = if inline_stamp {
        inline_width
    } else {
        body_width.max(stamp_width)
    };
    BubbleSize {
        width: content.max(extra_width).max(46.).min(maximum).ceil(),
        inline_stamp,
    }
}

pub fn bubble_lane(
    ui: &mut Ui,
    mine: bool,
    size: &BubbleSize,
    replies: bool,
    draw: impl FnOnce(&mut Ui),
) -> (egui::Response, bool) {
    let colors = current(ui.ctx());
    let width = ui.available_width();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 5.;
        let mut reply = false;
        let mut reply_button = None;
        if mine {
            let action_width = if replies { 28. } else { 0. };
            ui.add_space((width - size.width - BUBBLE_PADDING * 2. - action_width - 6.).max(0.));
            if replies {
                reply_button = Some(chat_button(ui, false, true, false));
            }
        }
        let frame = egui::Frame::new()
            .fill(if mine { colors.tint } else { colors.chrome })
            .corner_radius(egui::CornerRadius {
                nw: 13,
                ne: 13,
                sw: if mine { 13 } else { 4 },
                se: if mine { 4 } else { 13 },
            })
            .inner_margin(egui::Margin::symmetric(BUBBLE_PADDING as i8, 6))
            .show(ui, |ui| {
                ui.set_width(size.width);
                ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(size.width);
                    ui.spacing_mut().item_spacing.y = 3.;
                    draw(ui);
                });
            });
        if !mine && replies {
            reply_button = Some(chat_button(ui, false, true, false));
        }
        if let Some(button) = reply_button {
            let hovered = ui
                .input(|input| input.pointer.hover_pos())
                .is_some_and(|position| frame.response.rect.union(button.rect).contains(position));
            if hovered || button.has_focus() {
                paint_chat_icon(ui, &button, false, true);
            }
            reply = button.clicked();
        }
        (frame.response, reply)
    })
    .inner
}

pub fn participant_avatar(
    ui: &mut Ui,
    card: &crate::identity::Card,
    photo: Option<&crate::protocol::AvatarPhoto>,
) -> egui::Response {
    profile_avatar(ui, card, photo, 28.)
}

pub fn profile_avatar(
    ui: &mut Ui,
    card: &crate::identity::Card,
    photo: Option<&crate::protocol::AvatarPhoto>,
    size: f32,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::click());
    draw_participant_avatar(ui, rect, card, photo);
    response
        .on_hover_text(format!("{} · @{}", card.data.name, card.data.handle))
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn draw_participant_avatar(
    ui: &Ui,
    rect: Rect,
    card: &crate::identity::Card,
    photo: Option<&crate::protocol::AvatarPhoto>,
) {
    let size = rect.width();
    let accent = participant_color(&card.data.key);
    let initials: String = card
        .data
        .name
        .split_whitespace()
        .take(2)
        .filter_map(|word| word.chars().next())
        .flat_map(char::to_uppercase)
        .collect();
    if let Some(texture) = photo.and_then(|photo| avatar_texture(ui.ctx(), &card.data.key, photo)) {
        let mut mesh = egui::Mesh::with_texture(texture.id());
        mesh.vertices.push(egui::epaint::Vertex {
            pos: rect.center(),
            uv: pos2(0.5, 0.5),
            color: Color32::WHITE,
        });
        let segments = 32;
        for index in 0..segments {
            let angle = index as f32 * std::f32::consts::TAU / segments as f32;
            let v = vec2(angle.cos(), angle.sin());
            mesh.vertices.push(egui::epaint::Vertex {
                pos: rect.center() + v * size / 2.,
                uv: pos2(0.5 + v.x / 2., 0.5 + v.y / 2.),
                color: Color32::WHITE,
            });
            mesh.add_triangle(0, index + 1, (index + 1) % segments + 1);
        }
        ui.painter().add(Shape::mesh(mesh));
    } else {
        ui.painter()
            .circle_filled(rect.center(), size / 2., accent.gamma_multiply(0.28));
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            initials,
            FontId::proportional(size * 0.38),
            accent,
        );
    }
}

pub fn profile_hero(ui: &mut Ui, draw: impl FnOnce(&mut Ui)) {
    let colors = current(ui.ctx());
    let ornament = ui.painter().add(Shape::Noop);
    let card_fill = ui.painter().add(Shape::Noop);
    let width = ui.available_width();
    let result = egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(17, 18))
        .show(ui, |ui| {
            ui.set_min_width((width - 34.).max(0.));
            draw(ui);
        });
    let rect = result.response.rect;
    let painter = ui.painter();
    painter.set(ornament, Shape::rect_filled(rect, 18., colors.tint));
    let mut rings = Vec::new();
    let center = rect.right_center() - vec2(41., 7.);
    let clip = rect.shrink(2.);
    let ring = Stroke::new(1_f32, colors.accent.gamma_multiply(0.19));
    for radius in [22_f32, 33., 43.] {
        if rect.height() >= 90. || radius < 40. {
            let radius = radius.min((rect.height() - 8.) / 2.);
            rings.push(Shape::circle_stroke(center, radius.max(1.), ring));
        }
    }
    if clip.is_positive() {
        painter
            .with_clip_rect(clip)
            .set(card_fill, Shape::Vec(rings));
    }
    painter.rect_stroke(
        rect,
        18.,
        Stroke::new(1_f32, colors.accent.gamma_multiply(0.27)),
        egui::StrokeKind::Inside,
    );
}

pub fn profile_section(ui: &mut Ui, icon: Outline, title: &str, draw: impl FnOnce(&mut Ui)) {
    let colors = current(ui.ctx());
    let width = ui.available_width();
    egui::Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1_f32, colors.border.gamma_multiply(0.76)))
        .corner_radius(14)
        .inner_margin(egui::Margin::symmetric(15, 13))
        .show(ui, |ui| {
            ui.set_min_width((width - 32.).max(0.));
            label_icon(ui, icon, RichText::new(title).size(14.).strong());
            ui.add_space(4.);
            draw(ui);
        });
}

pub fn profile_action(
    ui: &mut Ui,
    icon: Outline,
    title: &str,
    detail: &str,
    expanded: bool,
) -> egui::Response {
    let colors = current(ui.ctx());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 53.), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let painter = ui.painter();
    let active = response.hovered() || response.has_focus() || expanded;
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), active, 0.16);
    if hover_t > 0. {
        painter.rect_filled(
            rect,
            10.,
            if expanded {
                colors.tint.gamma_multiply(0.65 * hover_t)
            } else {
                colors.raised.gamma_multiply(hover_t)
            },
        );
        painter.rect_stroke(
            rect,
            10.,
            Stroke::new(
                1_f32,
                if response.has_focus() || expanded {
                    colors.accent.gamma_multiply(0.55 * hover_t)
                } else {
                    colors.border.gamma_multiply(0.8 * hover_t)
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    let center = rect.left_center() + vec2(21., 0.);
    let badge_rect = Rect::from_center_size(center, Vec2::splat(29. + 1.6 * hover_t));
    painter.rect_filled(
        badge_rect,
        9.,
        colors
            .tint
            .lerp_to_gamma(colors.accent.gamma_multiply(0.28), hover_t),
    );
    outline(
        painter,
        icon,
        Rect::from_center_size(center, Vec2::splat(18. + hover_t)),
        colors.accent,
    );
    for (text, size, vertical_offset, ink) in [(title, 13.5, -16., INK), (detail, 11.5, 3., MUTED)]
    {
        let mut layout = egui::text::LayoutJob::simple(
            text.to_owned(),
            FontId::proportional(size),
            ink,
            (width - 77.).max(20.),
        );
        layout.wrap.max_rows = 1;
        let caption = ui.fonts_mut(|fonts| fonts.layout_job(layout));
        painter.galley(
            pos2(
                rect.left() + 46. + 1.5 * hover_t,
                rect.center().y + vertical_offset,
            ),
            caption,
            ink,
        );
    }
    let caret = rect.right_center() - vec2(14. - 2. * hover_t, 0.);
    let points = if expanded {
        [vec2(-3.5, -1.5), vec2(0., 2.), vec2(3.5, -1.5)]
    } else {
        [vec2(-1.5, -3.5), vec2(2., 0.), vec2(-1.5, 3.5)]
    };
    painter.add(Shape::line(
        points.map(|point| caret + point).to_vec(),
        Stroke::new(1.35_f32, if active { colors.accent } else { MUTED }),
    ));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn icon_menu(
    ui: &mut Ui,
    icon: Outline,
    label: &str,
    accent: bool,
    contents: impl FnOnce(&mut Ui),
) {
    let colors = current(ui.ctx());
    let button = egui::Button::new("")
        .min_size(Vec2::splat(34.))
        .corner_radius(10)
        .fill(if accent { colors.accent } else { colors.raised });
    let response = egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, contents)
        .0;
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.15,
    );
    if hover_t > 0. {
        ui.painter().rect_filled(
            response.rect.expand(2.0 * hover_t),
            11.,
            colors
                .accent
                .gamma_multiply((if accent { 0.22 } else { 0.14 }) * hover_t),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    outline(
        ui.painter(),
        icon,
        Rect::from_center_size(response.rect.center(), Vec2::splat(17. + hover_t * 1.2)),
        if accent {
            colors.base
        } else if response.hovered() {
            colors.accent
        } else {
            INK
        },
    );
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
}

pub fn account_avatar_menu(
    ui: &mut Ui,
    label: &str,
    card: &crate::identity::Card,
    photo: Option<&crate::protocol::AvatarPhoto>,
    contents: impl FnOnce(&mut Ui),
) {
    let Some(photo) = photo else {
        icon_menu(ui, Outline::People, label, false, contents);
        return;
    };
    let colors = current(ui.ctx());
    let button = egui::Button::new("")
        .min_size(Vec2::splat(36.))
        .frame(false);
    let response = egui::containers::menu::MenuButton::from_button(button)
        .ui(ui, contents)
        .0;
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        response.hovered() || response.has_focus(),
        0.15,
    );
    if hover_t > 0. {
        ui.painter().circle_stroke(
            response.rect.center(),
            18.5 + hover_t * 1.2,
            Stroke::new(1.5_f32, colors.accent.gamma_multiply(0.75 * hover_t)),
        );
    }
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    draw_participant_avatar(ui, response.rect.shrink(1.), card, Some(photo));
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand);
}

pub fn inbox_search(ui: &mut Ui, query: &mut String) {
    let colors = current(ui.ctx());
    egui::Frame::new()
        .fill(colors.base)
        .stroke(Stroke::new(1_f32, colors.border))
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(9, 4))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                small_icon(ui, Outline::Search);
                ui.add(
                    egui::TextEdit::singleline(query)
                        .frame(false)
                        .margin(egui::Margin::ZERO)
                        .desired_width(ui.available_width())
                        .min_size(vec2(0., 26.))
                        .hint_text("Sohbetlerde ara"),
                );
            });
        });
}

pub fn inbox_filter(ui: &mut Ui, icon: Outline, title: &str, selected: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let text_color = if selected { colors.accent } else { MUTED };
    let text = ui
        .painter()
        .layout_no_wrap(title.to_owned(), FontId::proportional(12.), text_color);
    let (rect, response) =
        ui.allocate_exact_size(vec2(text.size().x + 31., 28.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, selected, title)
    });
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        selected || response.hovered() || response.has_focus(),
        0.15,
    );
    let paint = ui.painter();
    let fill = colors
        .panel
        .lerp_to_gamma(if selected { colors.tint } else { colors.raised }, hover_t);
    paint.rect_filled(rect, 8., fill);
    paint.rect_stroke(
        rect,
        8.,
        Stroke::new(
            1_f32,
            if selected {
                colors.accent.gamma_multiply(0.65)
            } else if hover_t > 0. {
                colors.accent.gamma_multiply(0.4 * hover_t)
            } else {
                colors.border
            },
        ),
        egui::StrokeKind::Inside,
    );
    let icon_ink = if selected || response.hovered() {
        colors.accent
    } else {
        MUTED
    };
    outline(
        paint,
        icon,
        Rect::from_center_size(rect.left_center() + vec2(11.5, 0.), Vec2::splat(13.)),
        icon_ink,
    );
    paint.galley(
        pos2(rect.left() + 21., rect.center().y - text.size().y * 0.5),
        text,
        text_color,
    );
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn avatar_texture(
    ctx: &egui::Context,
    key: &str,
    photo: &crate::protocol::AvatarPhoto,
) -> Option<egui::TextureHandle> {
    let id = egui::Id::new(("participant-photo", key));
    if let Some((digest, texture)) =
        ctx.data(|data| data.get_temp::<(String, egui::TextureHandle)>(id))
        && digest == photo.digest
    {
        return Some(texture);
    }
    let image = crate::protocol::AvatarPhoto::decode(&photo.data)
        .ok()?
        .into_rgba8();
    let rgba = egui::ColorImage::from_rgba_unmultiplied(
        [image.width() as usize, image.height() as usize],
        image.as_raw(),
    );
    let texture = ctx.load_texture(format!("avatar-{key}"), rgba, egui::TextureOptions::LINEAR);
    ctx.data_mut(|data| data.insert_temp(id, (photo.digest.clone(), texture.clone())));
    Some(texture)
}

pub fn attachment_preview(
    ui: &mut Ui,
    preview: &crate::protocol::AttachmentPreview,
    key: impl std::hash::Hash,
) -> Option<egui::Response> {
    if !(1..=crate::protocol::AttachmentPreview::MAX_DIMENSION).contains(&preview.width)
        || !(1..=crate::protocol::AttachmentPreview::MAX_DIMENSION).contains(&preview.height)
    {
        return None;
    }
    let width = (preview.width as f32).min(ui.available_width());
    let height = width * preview.height as f32 / preview.width as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    if !ui.is_rect_visible(rect) {
        return Some(response);
    }
    let cache = egui::Id::new(("attachment-preview", key));
    let texture = ui
        .ctx()
        .data(|data| data.get_temp::<egui::TextureHandle>(cache))
        .or_else(|| {
            let image = preview.decode().ok()?.into_rgba8();
            let rgba = egui::ColorImage::from_rgba_unmultiplied(
                [image.width() as usize, image.height() as usize],
                image.as_raw(),
            );
            let texture = ui.ctx().load_texture(
                format!("attachment-{cache:?}"),
                rgba,
                egui::TextureOptions::LINEAR,
            );
            ui.ctx()
                .data_mut(|data| data.insert_temp(cache, texture.clone()));
            Some(texture)
        });
    if let Some(texture) = texture {
        ui.painter().image(
            texture.id(),
            rect,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
    }
    Some(
        response
            .on_hover_text("Resmi büyük görüntüle")
            .on_hover_cursor(egui::CursorIcon::ZoomIn),
    )
}

pub fn participant_color(key: &str) -> Color32 {
    let colors = [
        Color32::from_rgb(157, 226, 203),
        Color32::from_rgb(154, 199, 248),
        Color32::from_rgb(211, 180, 247),
        Color32::from_rgb(244, 196, 145),
        Color32::from_rgb(244, 172, 190),
        Color32::from_rgb(205, 225, 151),
    ];
    let hash = key.bytes().fold(0_usize, |hash, byte| {
        hash.wrapping_mul(31).wrapping_add(byte.into())
    });
    colors[hash % colors.len()]
}

pub fn message_stamp(ui: &mut Ui, stamp: &str, title: &str, ink: Color32, checks: u8) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        let time = |ui: &mut Ui| {
            ui.label(RichText::new(stamp).size(STAMP_SIZE).color(MUTED))
                .on_hover_text(title);
        };
        let mark = |ui: &mut Ui| {
            if checks == 0 {
                return;
            }
            let (rect, response) = ui.allocate_exact_size(vec2(14., 12.), egui::Sense::hover());
            let origin = rect.left_center();
            let painter = ui.painter();
            if checks > 1 {
                painter.add(Shape::line(
                    vec![
                        origin + vec2(6., 1.5),
                        origin + vec2(7.5, 3.),
                        origin + vec2(13., -3.5),
                    ],
                    Stroke::new(1.35_f32, ink),
                ));
            }
            painter.add(Shape::line(
                vec![
                    origin + vec2(1., 0.5),
                    origin + vec2(3.5, 3.),
                    origin + vec2(9., -3.5),
                ],
                Stroke::new(1.35_f32, ink),
            ));
            response.on_hover_text(title);
        };
        if ui.layout().main_dir() == egui::Direction::RightToLeft {
            mark(ui);
            time(ui);
        } else {
            time(ui);
            mark(ui);
        }
    });
}

pub fn bubble_text(
    ui: &mut Ui,
    size: &BubbleSize,
    body: &str,
    stamp: &str,
    title: &str,
    color: Color32,
    checks: u8,
) {
    let time = |ui: &mut Ui| message_stamp(ui, stamp, title, color, checks);
    if size.inline_stamp {
        ui.horizontal(|ui| {
            ui.add(egui::Label::new(RichText::new(body).size(MESSAGE_SIZE)).extend());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Max), time);
        });
    } else {
        ui.add(egui::Label::new(RichText::new(body).size(MESSAGE_SIZE)).wrap());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), time);
    }
}

fn chat_button(ui: &mut Ui, send: bool, enabled: bool, draw: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let (size, label) = if send {
        (36., "Gönder")
    } else {
        (28., "Yanıtla")
    };
    let response = ui.add_enabled(
        enabled,
        egui::Button::new("")
            .min_size(Vec2::splat(size))
            .frame(send)
            .fill(if send {
                colors.accent
            } else {
                Color32::TRANSPARENT
            })
            .stroke(Stroke::NONE)
            .corner_radius(if send { 10 } else { 6 }),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if draw {
        paint_chat_icon(ui, &response, send, enabled);
    }
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn paint_chat_icon(ui: &Ui, response: &egui::Response, send: bool, enabled: bool) {
    let colors = current(ui.ctx());
    let center = response.rect.center();
    let ink = if send {
        colors.base
    } else if response.hovered() || response.has_focus() {
        colors.accent
    } else {
        INK
    };
    let stroke = Stroke::new(
        1.8_f32,
        if enabled {
            ink
        } else {
            ink.gamma_multiply(0.55)
        },
    );
    let coordinates = if send {
        [vec2(-7., -6.), vec2(7., 0.), vec2(-7., 6.), vec2(-4., 0.)]
    } else {
        [vec2(-7., -2.), vec2(1., -2.), vec2(5., 1.), vec2(5., 6.)]
    };
    ui.painter().add(Shape::line(
        coordinates.iter().map(|offset| center + *offset).collect(),
        stroke,
    ));
    let arrow = if send {
        [vec2(-4., 0.), vec2(1., 0.), vec2(7., 0.)]
    } else {
        [vec2(-2., -7.), vec2(-7., -2.), vec2(-2., 3.)]
    };
    ui.painter().add(Shape::line(
        arrow.iter().map(|offset| center + *offset).collect(),
        stroke,
    ));
}

#[derive(Clone, Copy)]
pub enum Outline {
    Edit,
    Loop,
    Goal,
    Settings,
    Chat,
    Archive,
    People,
    Host,
    Agent,
    Lock,
    Link,
    Plus,
    Copy,
    Search,
    Check,
    Cross,
    Attachment,
    Emoji,
    Slash,
    SendUp,
    More,
    Sparkle,
    Shield,
    Terminal,
    Trash,
    Refresh,
    Folder,
    Play,
    Stop,
    Bolt,
    Eye,
    Bell,
}

fn outline(paint: &egui::Painter, icon: Outline, rect: Rect, ink: Color32) {
    let at = |x, y| {
        pos2(
            rect.left() + rect.width() * x,
            rect.top() + rect.height() * y,
        )
    };
    let line = Stroke::new((rect.width() * 0.082).max(1.), ink);
    let trace = |points: &[(f32, f32)]| {
        paint.add(Shape::line(
            points.iter().map(|&(x, y)| at(x, y)).collect(),
            line,
        ));
    };
    let box_stroke = |left, top, right, bottom| {
        paint.rect_stroke(
            Rect::from_min_max(at(left, top), at(right, bottom)),
            rect.width() * 0.1,
            line,
            egui::StrokeKind::Inside,
        );
    };
    match icon {
        Outline::More => {
            for y in [0.22, 0.50, 0.78] {
                paint.circle_filled(at(0.50, y), rect.width() * 0.085, ink);
            }
        }
        Outline::Loop => {
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.32, line);
            trace(&[(0.63, 0.18), (0.80, 0.18), (0.80, 0.35)]);
            trace(&[(0.37, 0.82), (0.20, 0.82), (0.20, 0.65)]);
        }
        Outline::Goal => {
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.34, line);
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.20, line);
            paint.circle_filled(at(0.50, 0.50), rect.width() * 0.055, ink);
        }
        Outline::Edit => {
            trace(&[
                (0.19, 0.79),
                (0.25, 0.53),
                (0.69, 0.13),
                (0.87, 0.32),
                (0.41, 0.74),
                (0.19, 0.79),
            ]);
            trace(&[(0.60, 0.23), (0.77, 0.42)]);
        }
        Outline::Chat => {
            trace(&[
                (0.20, 0.81),
                (0.20, 0.24),
                (0.83, 0.24),
                (0.83, 0.65),
                (0.41, 0.65),
                (0.20, 0.81),
            ]);
            for x in [0.36, 0.51, 0.66] {
                paint.circle_filled(at(x, 0.44), rect.width() * 0.041, ink);
            }
        }
        Outline::Archive => {
            box_stroke(0.15, 0.17, 0.85, 0.38);
            trace(&[(0.22, 0.42), (0.22, 0.80), (0.78, 0.80), (0.78, 0.42)]);
            trace(&[(0.41, 0.53), (0.59, 0.53)]);
        }
        Outline::People => {
            paint.circle_stroke(at(0.48, 0.32), rect.width() * 0.14, line);
            trace(&[
                (0.20, 0.82),
                (0.22, 0.70),
                (0.33, 0.60),
                (0.63, 0.60),
                (0.74, 0.70),
                (0.76, 0.82),
            ]);
        }
        Outline::Host => {
            box_stroke(0.16, 0.17, 0.84, 0.47);
            box_stroke(0.16, 0.53, 0.84, 0.83);
            for y in [0.32, 0.68] {
                paint.circle_filled(at(0.33, y), rect.width() * 0.042, ink);
            }
        }
        Outline::Agent => glyph(paint, rect.center(), rect.width() * 0.38, ink),
        Outline::Lock => {
            box_stroke(0.23, 0.45, 0.77, 0.86);
            trace(&[
                (0.34, 0.45),
                (0.34, 0.28),
                (0.40, 0.18),
                (0.60, 0.18),
                (0.66, 0.28),
                (0.66, 0.45),
            ]);
            trace(&[(0.50, 0.60), (0.50, 0.71)]);
        }
        Outline::Link => {
            trace(&[
                (0.47, 0.29),
                (0.64, 0.15),
                (0.81, 0.18),
                (0.85, 0.35),
                (0.70, 0.53),
            ]);
            trace(&[
                (0.53, 0.71),
                (0.36, 0.85),
                (0.19, 0.82),
                (0.15, 0.65),
                (0.30, 0.47),
            ]);
            trace(&[(0.37, 0.63), (0.63, 0.37)]);
        }
        Outline::Plus => {
            trace(&[(0.20, 0.50), (0.80, 0.50)]);
            trace(&[(0.50, 0.20), (0.50, 0.80)]);
        }
        Outline::Copy => {
            box_stroke(0.34, 0.34, 0.83, 0.85);
            trace(&[
                (0.65, 0.22),
                (0.65, 0.15),
                (0.17, 0.15),
                (0.17, 0.66),
                (0.24, 0.66),
            ]);
        }
        Outline::Search => {
            paint.circle_stroke(at(0.43, 0.43), rect.width() * 0.24, line);
            trace(&[(0.61, 0.61), (0.83, 0.83)]);
        }
        Outline::Check => trace(&[(0.20, 0.52), (0.39, 0.72), (0.81, 0.29)]),
        Outline::Settings => {
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.29, line);
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.11, line);
            for i in 0..8 {
                let angle = std::f32::consts::TAU * i as f32 / 8.;
                let (y, x) = angle.sin_cos();
                trace(&[
                    (0.5 + x * 0.29, 0.5 + y * 0.29),
                    (0.5 + x * 0.40, 0.5 + y * 0.40),
                ]);
            }
        }
        Outline::Cross => {
            trace(&[(0.25, 0.25), (0.75, 0.75)]);
            trace(&[(0.75, 0.25), (0.25, 0.75)]);
        }
        Outline::Attachment => trace(&[
            (0.40, 0.62),
            (0.68, 0.34),
            (0.68, 0.24),
            (0.60, 0.19),
            (0.51, 0.23),
            (0.23, 0.51),
            (0.18, 0.65),
            (0.22, 0.78),
            (0.35, 0.83),
            (0.48, 0.78),
            (0.80, 0.46),
        ]),
        Outline::Emoji => {
            paint.circle_stroke(at(0.50, 0.50), rect.width() * 0.36, line);
            for x in [0.38, 0.62] {
                paint.circle_filled(at(x, 0.40), rect.width() * 0.04, ink);
            }
            trace(&[(0.34, 0.60), (0.43, 0.69), (0.57, 0.69), (0.66, 0.60)]);
        }
        Outline::Slash => {
            trace(&[(0.64, 0.19), (0.36, 0.81)]);
        }
        Outline::SendUp => {
            let bold = Stroke::new((rect.width() * 0.105).max(1.5), ink);
            paint.line_segment([at(0.50, 0.78), at(0.50, 0.22)], bold);
            paint.add(Shape::line(
                vec![at(0.26, 0.46), at(0.50, 0.22), at(0.74, 0.46)],
                bold,
            ));
        }
        Outline::Sparkle => {
            paint.add(Shape::closed_line(
                vec![
                    at(0.50, 0.12),
                    at(0.60, 0.40),
                    at(0.88, 0.50),
                    at(0.60, 0.60),
                    at(0.50, 0.88),
                    at(0.40, 0.60),
                    at(0.12, 0.50),
                    at(0.40, 0.40),
                ],
                line,
            ));
            paint.circle_filled(at(0.78, 0.22), rect.width() * 0.05, ink);
        }
        Outline::Shield => {
            paint.add(Shape::closed_line(
                vec![
                    at(0.50, 0.13),
                    at(0.82, 0.25),
                    at(0.80, 0.56),
                    at(0.50, 0.87),
                    at(0.20, 0.56),
                    at(0.18, 0.25),
                ],
                line,
            ));
            trace(&[(0.38, 0.51), (0.47, 0.60), (0.64, 0.41)]);
        }
        Outline::Terminal => {
            box_stroke(0.14, 0.18, 0.86, 0.82);
            trace(&[(0.28, 0.38), (0.44, 0.50), (0.28, 0.62)]);
            trace(&[(0.50, 0.62), (0.70, 0.62)]);
        }
        Outline::Trash => {
            trace(&[(0.20, 0.28), (0.80, 0.28)]);
            trace(&[(0.38, 0.28), (0.41, 0.17), (0.59, 0.17), (0.62, 0.28)]);
            trace(&[(0.27, 0.28), (0.31, 0.84), (0.69, 0.84), (0.73, 0.28)]);
            trace(&[(0.43, 0.42), (0.43, 0.70)]);
            trace(&[(0.57, 0.42), (0.57, 0.70)]);
        }
        Outline::Refresh => {
            trace(&[
                (0.78, 0.36),
                (0.68, 0.22),
                (0.50, 0.18),
                (0.30, 0.25),
                (0.20, 0.45),
                (0.24, 0.67),
                (0.42, 0.81),
                (0.64, 0.80),
                (0.79, 0.65),
            ]);
            trace(&[(0.79, 0.18), (0.79, 0.37), (0.60, 0.37)]);
        }
        Outline::Folder => {
            paint.add(Shape::closed_line(
                vec![
                    at(0.15, 0.24),
                    at(0.41, 0.24),
                    at(0.49, 0.34),
                    at(0.85, 0.34),
                    at(0.85, 0.80),
                    at(0.15, 0.80),
                ],
                line,
            ));
        }
        Outline::Play => {
            paint.add(Shape::closed_line(
                vec![at(0.30, 0.20), at(0.80, 0.50), at(0.30, 0.80)],
                line,
            ));
        }
        Outline::Stop => {
            box_stroke(0.24, 0.24, 0.76, 0.76);
        }
        Outline::Bolt => {
            paint.add(Shape::closed_line(
                vec![
                    at(0.56, 0.13),
                    at(0.24, 0.54),
                    at(0.48, 0.54),
                    at(0.44, 0.87),
                    at(0.76, 0.46),
                    at(0.52, 0.46),
                ],
                line,
            ));
        }
        Outline::Eye => {
            trace(&[
                (0.14, 0.50),
                (0.32, 0.28),
                (0.50, 0.23),
                (0.68, 0.28),
                (0.86, 0.50),
                (0.68, 0.72),
                (0.50, 0.77),
                (0.32, 0.72),
                (0.14, 0.50),
            ]);
            paint.circle_filled(at(0.50, 0.50), rect.width() * 0.11, ink);
        }
        Outline::Bell => {
            trace(&[
                (0.24, 0.68),
                (0.30, 0.56),
                (0.32, 0.36),
                (0.40, 0.22),
                (0.50, 0.19),
                (0.60, 0.22),
                (0.68, 0.36),
                (0.70, 0.56),
                (0.76, 0.68),
                (0.24, 0.68),
            ]);
            trace(&[(0.43, 0.78), (0.50, 0.84), (0.57, 0.78)]);
        }
    }
}

pub const RAIL_WIDTH: f32 = 58.;

pub fn nav_emblem(
    ui: &mut Ui,
    icon: Outline,
    label: &str,
    active: bool,
    badge: usize,
) -> egui::Response {
    let colors = current(ui.ctx());
    let (slot, response) = ui.allocate_exact_size(vec2(42., 42.), egui::Sense::click());
    let hovered = response.hovered() || response.has_focus();
    let hover_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("hover"), active || hovered, 0.16);
    let active_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("active"), active, 0.18);
    let paint = ui.painter();

    if active_t > 0. {
        paint.rect_filled(
            slot.expand(2.0 * active_t),
            13.,
            colors.accent.gamma_multiply(0.14 * active_t),
        );
    }
    if hover_t > 0. {
        let fill = colors
            .raised
            .lerp_to_gamma(colors.tint.gamma_multiply(0.92), active_t);
        paint.rect_filled(slot, 11., fill.gamma_multiply(hover_t));
        paint.rect_stroke(
            slot,
            11.,
            Stroke::new(
                1_f32,
                colors
                    .border
                    .lerp_to_gamma(colors.accent.gamma_multiply(0.65), active_t)
                    .gamma_multiply(hover_t),
            ),
            egui::StrokeKind::Inside,
        );
        let bar_h = 8. + 12. * active_t;
        let bar = Rect::from_center_size(
            pos2(slot.left() - 4., slot.center().y),
            vec2(2.8, bar_h * hover_t),
        );
        paint.rect_filled(
            bar,
            1.5,
            colors
                .accent
                .gamma_multiply(if active { 1. } else { 0.45 * hover_t }),
        );
    }

    let ink = if active {
        colors.accent
    } else if hovered {
        INK
    } else {
        MUTED
    };
    let glyph_rect = Rect::from_center_size(slot.center(), Vec2::splat(20.));
    let at = |x: f32, y: f32| {
        pos2(
            glyph_rect.left() + glyph_rect.width() * x,
            glyph_rect.top() + glyph_rect.height() * y,
        )
    };
    let stroke = Stroke::new(1.55_f32, ink);
    match icon {
        Outline::Chat => {
            let bubble = Rect::from_min_max(at(0.12, 0.16), at(0.88, 0.72));
            paint.rect_stroke(bubble, 5., stroke, egui::StrokeKind::Inside);
            paint.add(Shape::line(
                vec![at(0.32, 0.72), at(0.22, 0.88), at(0.48, 0.72)],
                stroke,
            ));
            paint.line_segment([at(0.31, 0.40), at(0.69, 0.40)], stroke);
            paint.line_segment(
                [at(0.31, 0.54), at(0.55, 0.54)],
                Stroke::new(1.35_f32, ink.gamma_multiply(0.78)),
            );
        }
        Outline::People => {
            paint.circle_stroke(at(0.40, 0.34), 3.1, stroke);
            paint.add(Shape::line(
                vec![
                    at(0.15, 0.82),
                    at(0.20, 0.65),
                    at(0.31, 0.57),
                    at(0.49, 0.57),
                    at(0.60, 0.65),
                    at(0.65, 0.82),
                ],
                stroke,
            ));
            let sub = Stroke::new(1.35_f32, ink.gamma_multiply(0.78));
            paint.circle_stroke(at(0.69, 0.37), 2.3, sub);
            paint.add(Shape::line(
                vec![at(0.65, 0.58), at(0.79, 0.64), at(0.86, 0.80)],
                sub,
            ));
        }
        Outline::Agent => {
            paint.add(Shape::closed_line(
                vec![
                    at(0.50, 0.12),
                    at(0.85, 0.31),
                    at(0.85, 0.69),
                    at(0.50, 0.88),
                    at(0.15, 0.69),
                    at(0.15, 0.31),
                ],
                stroke,
            ));
            paint.circle_filled(at(0.50, 0.50), 2.3, ink);
            for (x, y) in [(0.50, 0.12), (0.85, 0.69), (0.15, 0.69)] {
                paint.line_segment(
                    [at(0.50, 0.50), at(x, y)],
                    Stroke::new(1.15_f32, ink.gamma_multiply(0.65)),
                );
            }
        }
        Outline::Settings => {
            for (y, knob) in [(0.27, 0.36), (0.50, 0.66), (0.73, 0.42)] {
                paint.line_segment(
                    [at(0.16, y), at(0.84, y)],
                    Stroke::new(1.35_f32, ink.gamma_multiply(0.72)),
                );
                let center = at(knob, y);
                paint.circle_filled(center, 2.6, if active { colors.tint } else { colors.base });
                paint.circle_stroke(center, 2.6, stroke);
            }
        }
        other => outline(paint, other, glyph_rect, ink),
    }

    if badge > 0 {
        let dot = pos2(slot.right() - 7., slot.top() + 7.);
        paint.circle_filled(dot, 4.3, colors.base);
        paint.circle_filled(dot, 2.9, colors.accent);
    }

    let tooltip = if badge > 0 {
        format!("{label} ({badge})")
    } else {
        label.to_owned()
    };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, active, &tooltip)
    });
    response
        .on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(tooltip)
}

pub fn composer_icon_button(
    ui: &mut Ui,
    icon: Outline,
    label: &str,
    active: bool,
) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(vec2(28., 28.), egui::Sense::click());
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (active || response.hovered() || response.has_focus()),
        0.15,
    );
    let paint = ui.painter();
    if hover_t > 0. {
        paint.rect_filled(
            rect.expand(hover_t * 0.8),
            14.,
            if active {
                colors.tint.gamma_multiply(hover_t)
            } else {
                colors.raised.gamma_multiply(hover_t)
            },
        );
        paint.rect_stroke(
            rect.expand(hover_t * 0.8),
            14.,
            Stroke::new(
                1_f32,
                colors.accent.gamma_multiply(
                    if active || response.has_focus() {
                        0.65
                    } else {
                        0.35
                    } * hover_t,
                ),
            ),
            egui::StrokeKind::Inside,
        );
    }
    let ink = if !enabled {
        MUTED.gamma_multiply(0.45)
    } else if active || response.hovered() {
        colors.accent
    } else {
        MUTED
    };
    outline(
        paint,
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(16. + hover_t * 1.2)),
        ink,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(label)
    } else {
        response
    }
}

pub fn composer_send_button(ui: &mut Ui, ready: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled() && ready;
    let sense = if enabled {
        egui::Sense::click()
    } else {
        egui::Sense::hover()
    };
    let (rect, response) = ui.allocate_exact_size(vec2(30., 30.), sense);
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
        0.15,
    );
    let paint = ui.painter();
    if hover_t > 0. {
        paint.circle_filled(
            rect.center(),
            15. + 2.5 * hover_t,
            colors.accent.gamma_multiply(0.22 * hover_t),
        );
    }
    let fill = if enabled {
        if response.hovered() {
            colors.accent.gamma_multiply(0.92)
        } else {
            colors.accent
        }
    } else {
        colors.raised
    };
    let ink = if enabled {
        colors.base
    } else {
        MUTED.gamma_multiply(0.45)
    };
    paint.circle_filled(rect.center(), 15., fill);
    if enabled && response.has_focus() {
        paint.circle_stroke(rect.center(), 15., Stroke::new(1.2_f32, INK));
    }
    outline(
        paint,
        Outline::SendUp,
        Rect::from_center_size(rect.center() - vec2(0., hover_t * 1.0), Vec2::splat(16.)),
        ink,
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, "Gönder"));
    if enabled {
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Gönder")
    } else {
        response
    }
}

pub fn slash_command_suggestion(
    ui: &mut Ui,
    icon: Outline,
    command: &str,
    description: &str,
    selected: bool,
) -> egui::Response {
    let colors = current(ui.ctx());
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 48.), egui::Sense::click());
    let active = selected || response.hovered() || response.has_focus();
    let hover_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("hover"), active, 0.14);
    if hover_t > 0. {
        ui.painter().rect_filled(
            rect,
            8.,
            colors
                .raised
                .lerp_to_gamma(
                    colors.tint.gamma_multiply(0.8),
                    if selected { 0.6 } else { 0.2 },
                )
                .gamma_multiply(hover_t),
        );
        ui.painter().rect_stroke(
            rect,
            8.,
            Stroke::new(1_f32, colors.accent.gamma_multiply(0.45 * hover_t)),
            egui::StrokeKind::Inside,
        );
    }
    let badge = Rect::from_center_size(
        pos2(rect.left() + 22., rect.center().y),
        Vec2::splat(28. + hover_t * 1.5),
    );
    ui.painter().rect_filled(badge, 8., colors.tint);
    outline(
        ui.painter(),
        icon,
        Rect::from_center_size(badge.center(), Vec2::splat(17.)),
        colors.accent,
    );
    ui.painter().text(
        pos2(rect.left() + 45. + hover_t * 1.5, rect.top() + 8.),
        egui::Align2::LEFT_TOP,
        command,
        FontId::proportional(13.5),
        if active { colors.accent } else { INK },
    );
    ui.painter().text(
        pos2(rect.left() + 45. + hover_t * 1.5, rect.top() + 27.),
        egui::Align2::LEFT_TOP,
        description,
        FontId::proportional(11.5),
        MUTED,
    );
    if active {
        ui.painter().text(
            rect.right_center() - vec2(10., 0.),
            egui::Align2::RIGHT_CENTER,
            "↵",
            FontId::proportional(13.),
            colors.accent,
        );
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn small_icon(ui: &mut Ui, icon: Outline) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(16.), egui::Sense::hover());
    outline(ui.painter(), icon, rect, current(ui.ctx()).accent);
}

pub fn rail_button(ui: &mut Ui, icon: Outline, label: &str, active: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let (rect, response) = ui.allocate_exact_size(vec2(38., 38.), egui::Sense::click());
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        active || response.hovered() || response.has_focus(),
        0.15,
    );
    if hover_t > 0. {
        ui.painter().rect_filled(
            rect,
            10.,
            if active {
                colors.tint.gamma_multiply(hover_t)
            } else {
                colors.raised.gamma_multiply(hover_t)
            },
        );
        ui.painter().rect_stroke(
            rect,
            10.,
            Stroke::new(
                1_f32,
                colors
                    .accent
                    .gamma_multiply(if active { 0.65 } else { 0.35 } * hover_t),
            ),
            egui::StrokeKind::Inside,
        );
    }
    outline(
        ui.painter(),
        icon,
        Rect::from_center_size(rect.center(), Vec2::splat(20. + hover_t * 1.2)),
        if active || response.hovered() {
            colors.accent
        } else {
            MUTED
        },
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    response
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn avatar_option(ui: &mut Ui, index: usize, selected: bool) -> egui::Response {
    let [r, g, b] = crate::protocol::AVATAR_PRESETS[index];
    let color = Color32::from_rgb(r, g, b);
    let response = ui.add_sized(
        [32., 32.],
        egui::Button::new("")
            .corner_radius(16)
            .fill(Color32::from_rgb(27, 29, 43))
            .stroke(if selected {
                Stroke::new(2_f32, color)
            } else {
                Stroke::NONE
            }),
    );
    let center = response.rect.center();
    match index % 3 {
        0 => {
            ui.painter().circle_filled(center, 8., color);
        }
        1 => {
            ui.painter().add(Shape::convex_polygon(
                vec![
                    center + vec2(0., -9.),
                    center + vec2(9., 0.),
                    center + vec2(0., 9.),
                    center + vec2(-9., 0.),
                ],
                color,
                Stroke::NONE,
            ));
        }
        _ => {
            ui.painter()
                .rect_filled(Rect::from_center_size(center, Vec2::splat(14.)), 1., color);
        }
    }
    response.on_hover_text(format!("Avatar {}", index + 1))
}

pub fn composer_button(ui: &mut Ui, icon: Outline, label: &str, active: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let button = ui.add_sized(
        [36., 36.],
        egui::Button::new("")
            .frame(false)
            .fill(if active {
                colors.tint
            } else {
                Color32::TRANSPARENT
            })
            .corner_radius(9),
    );
    if button.hovered() {
        ui.painter().rect_filled(button.rect, 9., colors.raised);
    }
    outline(
        ui.painter(),
        icon,
        Rect::from_center_size(button.rect.center(), Vec2::splat(23.)),
        if button.hovered() || active {
            colors.accent
        } else {
            INK
        },
    );
    button.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    button
        .on_hover_text(label)
        .on_hover_cursor(egui::CursorIcon::PointingHand)
}

pub fn label_icon(ui: &mut Ui, icon: Outline, text: RichText) {
    ui.horizontal(|ui| {
        small_icon(ui, icon);
        ui.label(text);
    });
}

pub fn work_tab(ui: &mut Ui, icon: Outline, label: &str, selected: bool) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled();
    let ink = if !enabled {
        MUTED.gamma_multiply(0.55)
    } else if selected {
        colors.accent
    } else {
        INK.gamma_multiply(0.86)
    };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.), ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(text.size().x + 44., 34.), egui::Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, enabled, selected, label)
    });
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (selected || response.hovered() || response.has_focus()),
        0.16,
    );
    let active_t =
        ui.ctx()
            .animate_bool_with_time(response.id.with("active"), enabled && selected, 0.18);
    let paint = ui.painter();
    if active_t > 0. {
        paint.rect_filled(
            rect.expand(1.5 * active_t),
            10.,
            colors.accent.gamma_multiply(0.12 * active_t),
        );
    }
    let base_fill = colors.panel.lerp_to_gamma(colors.raised, 0.65);
    let target_fill = if selected { colors.tint } else { colors.raised };
    paint.rect_filled(rect, 9., base_fill.lerp_to_gamma(target_fill, hover_t));
    paint.rect_stroke(
        rect,
        9.,
        Stroke::new(
            1_f32,
            if selected {
                colors.accent.gamma_multiply(0.7)
            } else if hover_t > 0. {
                colors.accent.gamma_multiply(0.48 * hover_t)
            } else {
                colors.border.gamma_multiply(0.85)
            },
        ),
        egui::StrokeKind::Inside,
    );
    if active_t > 0. {
        let bar = Rect::from_center_size(
            pos2(rect.center().x, rect.bottom() - 1.5),
            vec2((rect.width() - 22.).max(12.) * active_t, 2.),
        );
        paint.rect_filled(bar, 1., colors.accent);
    }
    let icon_ink = if !enabled {
        MUTED.gamma_multiply(0.45)
    } else if selected || response.hovered() {
        colors.accent
    } else {
        MUTED
    };
    outline(
        paint,
        icon,
        Rect::from_center_size(
            rect.left_center() + vec2(18., 0.),
            Vec2::splat(16.5 + hover_t * 1.0),
        ),
        icon_ink,
    );
    let y = rect.center().y - text.size().y / 2.;
    paint.galley(pos2(rect.left() + 33., y), text, ink);
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn action_button(ui: &mut Ui, icon: Outline, label: &str) -> egui::Response {
    tone_button(ui, icon, label, None, false)
}

pub fn primary_icon(ui: &mut Ui, icon: Outline, label: &str) -> egui::Response {
    tone_button(ui, icon, label, None, true)
}

pub fn danger_button(ui: &mut Ui, icon: Outline, label: &str) -> egui::Response {
    tone_button(ui, icon, label, Some(INVALID), false)
}

pub fn menu_item(ui: &mut Ui, icon: Outline, label: &str) -> egui::Response {
    menu_item_tinted(ui, icon, label, None)
}

pub fn menu_item_danger(ui: &mut Ui, icon: Outline, label: &str) -> egui::Response {
    menu_item_tinted(ui, icon, label, Some(INVALID))
}

pub fn menu_item_tinted(
    ui: &mut Ui,
    icon: Outline,
    label: &str,
    tint: Option<Color32>,
) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled();
    let accent = tint.unwrap_or(colors.accent);
    let text_ink = if !enabled {
        MUTED.gamma_multiply(0.5)
    } else if let Some(c) = tint {
        c
    } else {
        INK
    };
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), FontId::proportional(13.), text_ink);
    let width = ui.available_width().max(text.size().x + 40.);
    let (rect, response) = ui.allocate_exact_size(vec2(width, 31.), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
        0.13,
    );
    let paint = ui.painter();
    if hover_t > 0. {
        paint.rect_filled(rect, 7., accent.gamma_multiply(0.15 * hover_t));
        paint.rect_stroke(
            rect,
            7.,
            Stroke::new(1_f32, accent.gamma_multiply(0.38 * hover_t)),
            egui::StrokeKind::Inside,
        );
    }
    let icon_ink = if !enabled {
        MUTED.gamma_multiply(0.45)
    } else if tint.is_some() || response.hovered() {
        accent
    } else {
        MUTED
    };
    outline(
        paint,
        icon,
        Rect::from_center_size(rect.left_center() + vec2(15., 0.), Vec2::splat(15.5)),
        icon_ink,
    );
    paint.galley(
        pos2(
            rect.left() + 30. + hover_t * 1.5,
            rect.center().y - text.size().y * 0.5,
        ),
        text,
        text_ink,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn tone_button(
    ui: &mut Ui,
    icon: Outline,
    label: &str,
    tone: Option<Color32>,
    filled: bool,
) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled();
    let accent = tone.unwrap_or(colors.accent);
    let text_ink = if !enabled {
        MUTED.gamma_multiply(0.5)
    } else if filled {
        colors.base
    } else if let Some(c) = tone {
        c
    } else {
        INK
    };
    let font = FontId::proportional(13.);
    let text = ui
        .painter()
        .layout_no_wrap(label.to_owned(), font, text_ink);
    let (rect, response) =
        ui.allocate_exact_size(vec2(text.size().x + 40., 33.), egui::Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, label));
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
        0.15,
    );
    let press_t = ui.ctx().animate_bool_with_time(
        response.id.with("press"),
        enabled && response.is_pointer_button_down_on(),
        0.08,
    );
    let draw_rect = rect.expand(hover_t * 0.8 - press_t * 1.0);
    let paint = ui.painter();
    if filled {
        if hover_t > 0. {
            paint.rect_filled(
                draw_rect.expand(2.2 * hover_t),
                10.,
                accent.gamma_multiply(0.22 * hover_t),
            );
        }
        let fill = if !enabled {
            colors.raised
        } else {
            accent.lerp_to_gamma(Color32::WHITE, 0.10 * hover_t)
        };
        paint.rect_filled(draw_rect, 8.5, fill);
        paint.rect_stroke(
            draw_rect,
            8.5,
            Stroke::new(1_f32, if enabled { accent } else { colors.border }),
            egui::StrokeKind::Inside,
        );
    } else {
        let base_fill = if tone.is_some() {
            colors
                .raised
                .lerp_to_gamma(accent.gamma_multiply(0.14), 0.35)
        } else {
            colors.raised
        };
        let hover_fill = if tone.is_some() {
            accent.gamma_multiply(0.20)
        } else {
            colors.tint
        };
        paint.rect_filled(draw_rect, 8.5, base_fill.lerp_to_gamma(hover_fill, hover_t));
        paint.rect_stroke(
            draw_rect,
            8.5,
            Stroke::new(
                1_f32,
                if hover_t > 0. {
                    accent.gamma_multiply(0.4 + 0.45 * hover_t)
                } else if tone.is_some() {
                    accent.gamma_multiply(0.38)
                } else {
                    colors.border
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    let icon_ink = if !enabled {
        MUTED.gamma_multiply(0.45)
    } else if filled {
        colors.base
    } else if tone.is_some() || response.hovered() {
        accent
    } else {
        colors.accent.gamma_multiply(0.88)
    };
    outline(
        paint,
        icon,
        Rect::from_center_size(
            draw_rect.left_center() + vec2(15.5, 0.),
            Vec2::splat(15.5 + hover_t * 0.8),
        ),
        icon_ink,
    );
    paint.galley(
        pos2(
            draw_rect.left() + 29.,
            draw_rect.center().y - text.size().y * 0.5,
        ),
        text,
        text_ink,
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn toggle_card(ui: &mut Ui, icon: Outline, checked: &mut bool, title: &str) -> egui::Response {
    let colors = current(ui.ctx());
    let enabled = ui.is_enabled();
    let width = ui.available_width();
    let text_max = (width - 92.).max(60.);
    let mut job = egui::text::LayoutJob::simple(
        title.to_owned(),
        FontId::proportional(13.2),
        if enabled {
            INK
        } else {
            MUTED.gamma_multiply(0.55)
        },
        text_max,
    );
    job.wrap.max_rows = 3;
    let galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    let height = (galley.size().y + 20.).max(44.);
    let (rect, mut response) = ui.allocate_exact_size(vec2(width, height), egui::Sense::click());
    if enabled && response.clicked() {
        *checked = !*checked;
        response.mark_changed();
    }
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::WidgetType::Checkbox, enabled, *checked, title)
    });
    let on_t = ui
        .ctx()
        .animate_bool_with_time(response.id.with("on"), *checked, 0.16);
    let hover_t = ui.ctx().animate_bool_with_time(
        response.id.with("hover"),
        enabled && (response.hovered() || response.has_focus()),
        0.14,
    );
    let paint = ui.painter();
    let fill = colors
        .panel
        .lerp_to_gamma(colors.raised, hover_t * 0.85)
        .lerp_to_gamma(colors.tint.gamma_multiply(0.65), on_t * 0.55);
    paint.rect_filled(rect, 11., fill);
    paint.rect_stroke(
        rect,
        11.,
        Stroke::new(
            1_f32,
            colors
                .border
                .lerp_to_gamma(colors.accent.gamma_multiply(0.65), on_t.max(hover_t * 0.6)),
        ),
        egui::StrokeKind::Inside,
    );
    let badge = Rect::from_center_size(rect.left_center() + vec2(21., 0.), Vec2::splat(27.));
    paint.rect_filled(
        badge,
        8.,
        colors
            .raised
            .lerp_to_gamma(colors.tint, on_t.max(hover_t * 0.5)),
    );
    outline(
        paint,
        icon,
        Rect::from_center_size(badge.center(), Vec2::splat(15.5)),
        if !enabled {
            MUTED.gamma_multiply(0.45)
        } else if *checked || response.hovered() {
            colors.accent
        } else {
            MUTED
        },
    );
    paint.galley(
        pos2(rect.left() + 43., rect.center().y - galley.size().y * 0.5),
        galley,
        INK,
    );
    let track = Rect::from_center_size(rect.right_center() - vec2(26., 0.), vec2(34., 19.));
    let track_fill = colors
        .raised
        .lerp_to_gamma(colors.accent, if enabled { on_t } else { on_t * 0.4 });
    paint.rect_filled(track, 9.5, track_fill);
    paint.rect_stroke(
        track,
        9.5,
        Stroke::new(1_f32, colors.border.lerp_to_gamma(colors.accent, on_t)),
        egui::StrokeKind::Inside,
    );
    let knob_x = egui::lerp((track.left() + 9.5)..=(track.right() - 9.5), on_t);
    let knob_r = 6.8 + hover_t * 0.6;
    paint.circle_filled(
        pos2(knob_x, track.center().y),
        knob_r,
        if *checked { colors.base } else { INK },
    );
    if enabled {
        response.on_hover_cursor(egui::CursorIcon::PointingHand)
    } else {
        response
    }
}

pub fn page_heading(ui: &mut Ui, icon: Outline, title: &str, detail: &str) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(24.), egui::Sense::hover());
        outline(ui.painter(), icon, rect, current(ui.ctx()).accent);
        ui.heading(RichText::new(title).size(30.).strong());
    });
    if !detail.is_empty() {
        ui.label(RichText::new(detail).size(14.).color(MUTED));
    }
    ui.add_space(15.);
}

pub fn sheet(ui: &mut Ui, show: impl FnOnce(&mut Ui)) {
    let colors = current(ui.ctx());
    let minimum = (ui.available_width() - 34.).max(0.);
    egui::Frame::new()
        .fill(colors.panel)
        .stroke(Stroke::new(1_f32, colors.border))
        .corner_radius(14)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_min_width(minimum);
            show(ui);
        });
}

pub fn emblem(ui: &mut Ui, icon: Outline) {
    let colors = current(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(188., 134.), egui::Sense::hover());
    let paint = ui.painter_at(rect);
    let center = rect.center();
    for x in 1..10 {
        for y in 1..7 {
            let point = rect.min + vec2(18. * x as f32, 18. * y as f32);
            paint.circle_filled(point, 0.9, colors.border.gamma_multiply(0.68));
        }
    }
    for r in [38., 54., 65.] {
        paint.circle_stroke(center, r, Stroke::new(1_f32, colors.border));
    }
    for point in [center + vec2(-51., -17.), center + vec2(51., 17.)] {
        paint.circle_filled(point, 5., colors.panel);
        paint.circle_stroke(point, 5., Stroke::new(1_f32, colors.accent));
    }
    let outer = Rect::from_center_size(center, Vec2::splat(58.));
    paint.rect_filled(outer, 17., colors.tint);
    paint.rect_stroke(
        outer,
        17.,
        Stroke::new(1_f32, colors.border),
        egui::StrokeKind::Inside,
    );
    outline(
        &paint,
        icon,
        Rect::from_center_size(center, Vec2::splat(33.)),
        colors.accent,
    );
}

pub fn offline_curtain(ui: &mut Ui, detail: Option<&str>) -> bool {
    let rect = ui.available_rect_before_wrap();
    if !rect.is_positive() {
        return false;
    }
    let colors = current(ui.ctx());
    let paint = ui.painter_at(rect);
    let max_bubble = (rect.width() * 0.56).clamp(72., 260.);
    let mut y = rect.top() + 18.;
    for (mine, width_ratio, height) in [
        (false, 0.72, 34.),
        (true, 0.54, 30.),
        (false, 0.88, 50.),
        (true, 0.68, 38.),
        (false, 0.48, 30.),
        (true, 0.78, 44.),
    ] {
        if y + height > rect.bottom() - 10. {
            break;
        }
        let bubble_width = (max_bubble * width_ratio)
            .max(60.)
            .min((rect.width() - 32.).max(40.));
        let x = if mine {
            (rect.right() - 18. - bubble_width).max(rect.left() + 14.)
        } else {
            rect.left() + 18.
        };
        let bubble = Rect::from_min_size(pos2(x, y), vec2(bubble_width, height));
        let base = if mine { colors.tint } else { colors.raised };
        for (expand, radius, alpha) in [
            (10., 20., 0.12),
            (6., 17., 0.18),
            (2.5, 14., 0.28),
            (0., 12., 0.42),
        ] {
            paint.rect_filled(bubble.expand(expand), radius, base.gamma_multiply(alpha));
        }
        let line_a = Rect::from_min_size(
            bubble.left_top() + vec2(12., 10.),
            vec2((bubble_width - 28.).max(18.), 7.),
        );
        paint.rect_filled(line_a, 4., INK.gamma_multiply(0.08));
        if height > 40. {
            let line_b = Rect::from_min_size(
                bubble.left_top() + vec2(12., 23.),
                vec2(((bubble_width - 52.) * 0.75).max(16.), 7.),
            );
            paint.rect_filled(line_b, 4., INK.gamma_multiply(0.06));
        }
        y += height + 13.;
    }
    paint.rect_filled(rect, 0., Color32::from_black_alpha(178));

    let card_width = (rect.width() - 28.).clamp(180., 348.);
    let estimated_height = if detail.is_some() { 188. } else { 152. };
    let top_space = ((rect.height() - estimated_height) * 0.5).max(8.);
    ui.scope_builder(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::top_down(egui::Align::Center)),
        |ui| {
            ui.add_space(top_space);
            egui::Frame::new()
                .fill(colors.panel.gamma_multiply(0.96))
                .stroke(Stroke::new(1_f32, colors.border))
                .corner_radius(16)
                .inner_margin(egui::Margin::symmetric(20, 18))
                .show(ui, |ui| {
                    ui.set_width((card_width - 40.).max(120.));
                    ui.vertical_centered(|ui| {
                        let (badge, _) =
                            ui.allocate_exact_size(Vec2::splat(38.), egui::Sense::hover());
                        ui.painter().rect_filled(badge, 11., colors.tint);
                        outline(
                            ui.painter(),
                            Outline::Host,
                            Rect::from_center_size(badge.center(), Vec2::splat(21.)),
                            colors.accent,
                        );
                        ui.add_space(8.);
                        ui.add(
                            egui::Label::new(
                                RichText::new("Bu sohbeti çalıştıran cihaz şu anda çevrimdışı.")
                                    .size(14.5)
                                    .strong()
                                    .color(INK),
                            )
                            .wrap(),
                        );
                        if let Some(detail) = detail {
                            ui.add_space(4.);
                            ui.add(
                                egui::Label::new(RichText::new(detail).size(12.).color(MUTED))
                                    .wrap(),
                            );
                        }
                        ui.add_space(10.);
                        ui.add(primary(ui, "Bağlantıyı kontrol et")).clicked()
                    })
                    .inner
                })
                .inner
        },
    )
    .inner
}

pub fn status(ui: &mut Ui, label: &str, active: bool) {
    let colors = current(ui.ctx());
    let ink = if active { colors.accent } else { MUTED };
    egui::Frame::new()
        .fill(if active { colors.tint } else { colors.raised })
        .corner_radius(8)
        .inner_margin(egui::Margin::symmetric(8, 5))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(7.), egui::Sense::hover());
                ui.painter().circle_filled(rect.center(), 2.8, ink);
                ui.label(RichText::new(label).size(12.).color(ink).strong());
            });
        });
}

pub fn host_map(ui: &mut Ui, hosting: bool, connected: usize) {
    let colors = current(ui.ctx());
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 100.), egui::Sense::hover());
    let paint = ui.painter_at(rect);
    let center = rect.center();
    let base = Rect::from_min_max(rect.min, rect.max);
    paint.rect_filled(base, 11., colors.base);
    for x in 1..(rect.width() / 15.) as u32 {
        for y in 1..7 {
            paint.circle_filled(
                rect.min + vec2(x as f32 * 15., y as f32 * 15.),
                0.7,
                colors.border,
            );
        }
    }
    let left = pos2(rect.left() + rect.width() * 0.25, center.y - 8.);
    let right = pos2(rect.left() + rect.width() * 0.75, center.y - 8.);
    let edge = if connected > 0 {
        colors.accent
    } else {
        colors.border
    };
    paint.line_segment([left, right], Stroke::new(1.5_f32, edge));
    paint.circle_filled(pos2(center.x, left.y), 3., edge);
    for (point, icon, label, active) in [
        (left, Outline::Host, "Bu cihaz", hosting),
        (right, Outline::People, "Ağ", connected > 0),
    ] {
        let tile = Rect::from_center_size(point, Vec2::splat(36.));
        paint.rect_filled(tile, 9., if active { colors.tint } else { colors.chrome });
        outline(
            &paint,
            icon,
            tile.shrink(7.),
            if active { colors.accent } else { MUTED },
        );
        paint.text(
            point + vec2(0., 25.),
            Align2::CENTER_TOP,
            label,
            FontId::proportional(12.),
            MUTED,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn receipt_marks_use_one_or_two_vector_paths() {
        for checks in [0, 1, 2] {
            let ctx = egui::Context::default();
            let output = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    message_stamp(ui, "21:50", "Mesaj durumu", Color32::LIGHT_BLUE, checks);
                });
            });
            let traces = output.shapes.iter().filter(|entry| {
                matches!(&entry.shape, Shape::Path(path) if !path.closed && path.points.len() == 3)
            }).count();
            assert_eq!(traces, usize::from(checks));
            assert!(output.shapes.iter().any(|entry| {
                matches!(&entry.shape, Shape::Text(text) if text.galley.job.text == "21:50")
            }));
        }
    }

    #[test]
    fn orbit_marks_move_between_frames() {
        let ctx = egui::Context::default();
        let frame = |time| {
            let input = egui::RawInput {
                time: Some(time),
                ..Default::default()
            };
            ctx.run(input, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    network(ui, vec2(470., 500.), Role::Human, None);
                });
            })
            .shapes
            .into_iter()
            .find_map(|shape| match shape.shape {
                Shape::LineSegment { points, .. } => Some(points),
                _ => None,
            })
            .expect("an orbit mark is drawn")
        };
        assert_ne!(frame(0.), frame(1.));
    }
}
