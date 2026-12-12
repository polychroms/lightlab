use eframe::egui::{
    self, Align, Color32, CornerRadius, FontFamily, FontId, Frame, Layout, Margin, Pos2, Rect,
    Response, RichText, Sense, Shadow, Stroke, StrokeKind, TextStyle, Vec2 as EguiVec2,
};

// ============================================================================
// PRECISION GRAPHITE SCIENTIFIC WORKSTATION DESIGN SYSTEM
// ============================================================================

pub const BG_CANVAS: Color32 = Color32::from_rgb(14, 17, 22);
pub const BG_WELL: Color32 = Color32::from_rgb(18, 21, 27);
pub const BG_PANEL: Color32 = Color32::from_rgb(22, 26, 32);
pub const BG_TOOLBAR: Color32 = Color32::from_rgb(26, 30, 38);
pub const BG_CARD: Color32 = Color32::from_rgb(28, 33, 42);
pub const BG_CARD_HEADER: Color32 = Color32::from_rgb(24, 28, 36);
pub const BG_CONTROL: Color32 = Color32::from_rgb(36, 42, 53);
pub const BG_CONTROL_HOVER: Color32 = Color32::from_rgb(44, 52, 66);
pub const BG_CONTROL_ACTIVE: Color32 = Color32::from_rgb(52, 62, 79);
pub const BG_ROW_SELECTED: Color32 = Color32::from_rgb(30, 46, 68);
pub const BG_ROW_STRIPE: Color32 = Color32::from_rgb(24, 28, 36);

pub const BORDER_SUBTLE: Color32 = Color32::from_rgb(37, 43, 54);
pub const BORDER_DEFAULT: Color32 = Color32::from_rgb(47, 55, 70);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(66, 77, 98);

pub const ACCENT_PRIMARY: Color32 = Color32::from_rgb(76, 154, 255);
pub const ACCENT_PRIMARY_BG: Color32 = Color32::from_rgb(27, 47, 75);
pub const ACCENT_PRIMARY_BORDER: Color32 = Color32::from_rgb(53, 98, 158);

pub const ACCENT_CYAN: Color32 = Color32::from_rgb(56, 189, 248);
pub const ACCENT_EMERALD: Color32 = Color32::from_rgb(52, 211, 153);
pub const ACCENT_AMBER: Color32 = Color32::from_rgb(245, 158, 11);
pub const ACCENT_ROSE: Color32 = Color32::from_rgb(248, 113, 113);
pub const ACCENT_VIOLET: Color32 = Color32::from_rgb(167, 139, 250);
pub const ACCENT_SILVER: Color32 = Color32::from_rgb(200, 209, 223);

pub const TEXT_PRIMARY: Color32 = Color32::from_rgb(230, 234, 240);
pub const TEXT_SECONDARY: Color32 = Color32::from_rgb(156, 166, 184);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(107, 117, 136);

#[inline]
pub fn bg_hud() -> Color32 {
    Color32::from_rgba_unmultiplied(20, 24, 31, 244)
}

pub fn configure_workstation_theme(ctx: &egui::Context) {
    let mut style = (*ctx.style()).clone();

    style.text_styles = [
        (TextStyle::Heading, FontId::new(15.0, FontFamily::Proportional)),
        (TextStyle::Body, FontId::new(12.2, FontFamily::Proportional)),
        (TextStyle::Button, FontId::new(11.8, FontFamily::Proportional)),
        (TextStyle::Monospace, FontId::new(11.2, FontFamily::Monospace)),
        (TextStyle::Small, FontId::new(10.5, FontFamily::Proportional)),
    ]
    .into();

    style.spacing.item_spacing = EguiVec2::new(6.0, 5.0);
    style.spacing.button_padding = EguiVec2::new(9.0, 4.5);
    style.spacing.window_margin = Margin::same(12);
    style.spacing.indent = 14.0;
    style.spacing.slider_width = 140.0;
    style.spacing.combo_height = 360.0;
    style.spacing.interact_size = EguiVec2::new(36.0, 22.0);
    style.spacing.scroll = egui::style::ScrollStyle {
        floating: false,
        bar_width: 6.0,
        handle_min_length: 28.0,
        bar_inner_margin: 3.0,
        bar_outer_margin: 2.0,
        ..Default::default()
    };

    let mut v = egui::Visuals::dark();
    v.dark_mode = true;
    v.panel_fill = BG_PANEL;
    v.window_fill = BG_CARD;
    v.extreme_bg_color = BG_WELL;
    v.faint_bg_color = BG_ROW_STRIPE;
    v.code_bg_color = BG_WELL;

    v.window_corner_radius = CornerRadius::same(7);
    v.menu_corner_radius = CornerRadius::same(6);
    v.window_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 120),
    };
    v.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 12,
        spread: 0,
        color: Color32::from_rgba_unmultiplied(0, 0, 0, 110),
    };

    v.selection.bg_fill = ACCENT_PRIMARY_BG;
    v.selection.stroke = Stroke::new(1.0_f32, ACCENT_PRIMARY);
    v.hyperlink_color = ACCENT_PRIMARY;

    let r_ctrl = CornerRadius::same(4);
    v.widgets.noninteractive.bg_fill = BG_CARD;
    v.widgets.noninteractive.weak_bg_fill = BG_CARD;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER_SUBTLE);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT_SECONDARY);
    v.widgets.noninteractive.corner_radius = r_ctrl;

    v.widgets.inactive.bg_fill = BG_CONTROL;
    v.widgets.inactive.weak_bg_fill = BG_WELL;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0_f32, BORDER_DEFAULT);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, TEXT_PRIMARY);
    v.widgets.inactive.corner_radius = r_ctrl;

    v.widgets.hovered.bg_fill = BG_CONTROL_HOVER;
    v.widgets.hovered.weak_bg_fill = BG_CONTROL_HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.hovered.corner_radius = r_ctrl;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = BG_CONTROL_ACTIVE;
    v.widgets.active.weak_bg_fill = BG_CONTROL_ACTIVE;
    v.widgets.active.bg_stroke = Stroke::new(1.0_f32, ACCENT_PRIMARY);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.active.corner_radius = r_ctrl;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = BG_CONTROL_HOVER;
    v.widgets.open.weak_bg_fill = BG_CONTROL_HOVER;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, ACCENT_PRIMARY);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, Color32::WHITE);
    v.widgets.open.corner_radius = r_ctrl;

    v.striped = true;
    v.slider_trailing_fill = true;

    style.visuals = v;
    ctx.set_style(style);
}

pub fn card_frame() -> Frame {
    Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::same(0))
}

pub fn studio_card(
    ui: &mut egui::Ui,
    title: &str,
    accent: Color32,
    meta: Option<&str>,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    card_frame().show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        Frame::new()
            .fill(BG_CARD_HEADER)
            .corner_radius(CornerRadius {
                nw: 6,
                ne: 6,
                sw: 0,
                se: 0,
            })
            .inner_margin(Margin::symmetric(10, 6))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (dot_r, _) =
                        ui.allocate_exact_size(EguiVec2::new(6.0, 12.0), Sense::hover());
                    ui.painter().circle_filled(dot_r.center(), 2.8, accent);
                    ui.label(
                        RichText::new(title)
                            .strong()
                            .size(10.5)
                            .color(TEXT_SECONDARY),
                    );
                    if let Some(m) = meta {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(m).monospace().size(10.0).color(TEXT_MUTED));
                        });
                    }
                });
            });

        let sep_y = ui.cursor().min.y;
        let sep_x0 = ui.max_rect().min.x;
        let sep_x1 = ui.max_rect().max.x;
        ui.painter().line_segment(
            [Pos2::new(sep_x0, sep_y), Pos2::new(sep_x1, sep_y)],
            Stroke::new(1.0_f32, BORDER_SUBTLE),
        );

        Frame::new()
            .inner_margin(Margin::symmetric(10, 7))
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                add_contents(ui);
            });
    });
    ui.add_space(5.0);
}

pub fn readout_well(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_SUBTLE))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            add_contents(ui);
        });
}

pub fn segmented_group(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_DEFAULT))
        .corner_radius(CornerRadius::same(5))
        .inner_margin(Margin::same(2))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                add_contents(ui);
            });
        });
}

pub fn segment_button(
    ui: &mut egui::Ui,
    selected: bool,
    label: &str,
    min_width: f32,
) -> Response {
    let fill = if selected {
        ACCENT_PRIMARY_BG
    } else {
        Color32::TRANSPARENT
    };
    let stroke = if selected {
        Stroke::new(1.0_f32, ACCENT_PRIMARY_BORDER)
    } else {
        Stroke::NONE
    };
    let text_col = if selected {
        Color32::from_rgb(236, 244, 255)
    } else {
        TEXT_SECONDARY
    };
    let mut text = RichText::new(label).size(11.4).color(text_col);
    if selected {
        text = text.strong();
    }
    ui.add(
        egui::Button::new(text)
            .fill(fill)
            .stroke(stroke)
            .corner_radius(CornerRadius::same(3))
            .min_size(EguiVec2::new(min_width, 22.0)),
    )
}

pub fn primary_button(ui: &mut egui::Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(
            RichText::new(label)
                .strong()
                .size(11.5)
                .color(Color32::from_rgb(235, 245, 255)),
        )
        .fill(ACCENT_PRIMARY_BG)
        .stroke(Stroke::new(1.0_f32, ACCENT_PRIMARY_BORDER))
        .corner_radius(CornerRadius::same(4))
        .min_size(EguiVec2::new(0.0, 24.0)),
    )
}

pub fn danger_button(ui: &mut egui::Ui, label: &str) -> Response {
    ui.add(
        egui::Button::new(RichText::new(label).size(11.2).color(ACCENT_ROSE))
            .fill(Color32::from_rgb(48, 24, 28))
            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(108, 46, 54)))
            .corner_radius(CornerRadius::same(4)),
    )
}

pub fn palette_item_button(
    ui: &mut egui::Ui,
    width: f32,
    label: &str,
    accent: Color32,
) -> Response {
    let desired = EguiVec2::new(width.max(60.0), 23.0);
    let (rect, resp) = ui.allocate_exact_size(desired, Sense::click());
    if ui.is_rect_visible(rect) {
        let bg = if resp.is_pointer_button_down_on() {
            BG_CONTROL_ACTIVE
        } else if resp.hovered() {
            BG_CONTROL_HOVER
        } else {
            BG_CONTROL
        };
        let border = if resp.hovered() {
            BORDER_STRONG
        } else {
            BORDER_DEFAULT
        };
        let p = ui.painter();
        p.rect_filled(rect, CornerRadius::same(4), bg);
        p.rect_stroke(
            rect,
            CornerRadius::same(4),
            Stroke::new(1.0_f32, border),
            StrokeKind::Inside,
        );
        let tick = Rect::from_min_max(
            Pos2::new(rect.min.x + 1.0, rect.min.y + 4.0),
            Pos2::new(rect.min.x + 3.5, rect.max.y - 4.0),
        );
        p.rect_filled(tick, CornerRadius::same(1), accent);
        p.text(
            Pos2::new(rect.min.x + 9.0, rect.center().y),
            egui::Align2::LEFT_CENTER,
            label,
            FontId::new(11.3, FontFamily::Proportional),
            if resp.hovered() {
                Color32::WHITE
            } else {
                TEXT_PRIMARY
            },
        );
    }
    resp
}

pub fn vertical_divider(ui: &mut egui::Ui, height: f32) {
    let (rect, _) = ui.allocate_exact_size(EguiVec2::new(7.0, height), Sense::hover());
    let x = rect.center().x;
    ui.painter().line_segment(
        [Pos2::new(x, rect.min.y + 2.0), Pos2::new(x, rect.max.y - 2.0)],
        Stroke::new(1.0_f32, BORDER_DEFAULT),
    );
}

pub fn pill_badge(ui: &mut egui::Ui, text: &str, fg: Color32, bg: Color32) {
    Frame::new()
        .fill(bg)
        .stroke(Stroke::new(1.0_f32, fg.gamma_multiply(0.40)))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(6, 2))
        .show(ui, |ui| {
            ui.label(RichText::new(text).strong().monospace().size(9.8).color(fg));
        });
}

pub fn keycap_badge(ui: &mut egui::Ui, key_text: &str) {
    Frame::new()
        .fill(BG_WELL)
        .stroke(Stroke::new(1.0_f32, BORDER_DEFAULT))
        .corner_radius(CornerRadius::same(3))
        .inner_margin(Margin::symmetric(5, 1))
        .show(ui, |ui| {
            ui.label(
                RichText::new(key_text)
                    .monospace()
                    .size(9.6)
                    .color(TEXT_SECONDARY),
            );
        });
}

/// Matte high-contrast HUD container for floating viewport controls and readouts.
pub fn draw_hud_panel(painter: &egui::Painter, rect: Rect, border_col: Color32, rounding: u8) {
    let shadow_r = rect.translate(EguiVec2::new(0.0, 2.0)).expand(1.5);
    painter.rect_filled(
        shadow_r,
        CornerRadius::same(rounding + 1),
        Color32::from_rgba_unmultiplied(0, 0, 0, 95),
    );
    painter.rect_filled(rect, CornerRadius::same(rounding), bg_hud());
    painter.rect_stroke(
        rect,
        CornerRadius::same(rounding),
        Stroke::new(1.0_f32, border_col),
        StrokeKind::Outside,
    );
}
