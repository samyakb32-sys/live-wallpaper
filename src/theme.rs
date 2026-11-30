//! Look and feel: a dark, glassy theme with a violet-to-blue accent, plus a few
//! custom widgets (toggle switch, segmented control, gradient strokes).

use eframe::egui::{
    self, epaint, pos2, vec2, Button, Color32, FontId, Frame, Margin, Mesh, Painter, Pos2, Rect,
    Response, RichText, Rounding, Sense, Shape, Stroke, TextStyle, Ui,
};

pub const BG: Color32 = Color32::from_rgb(11, 11, 18);
pub const SURFACE: Color32 = Color32::from_rgb(20, 20, 32);
pub const SURFACE_2: Color32 = Color32::from_rgb(30, 30, 47);
pub const SURFACE_3: Color32 = Color32::from_rgb(42, 42, 64);
pub const BORDER: Color32 = Color32::from_rgb(40, 40, 60);
pub const TEXT: Color32 = Color32::from_rgb(236, 236, 245);
pub const MUTED: Color32 = Color32::from_rgb(146, 146, 170);
pub const ACCENT: Color32 = Color32::from_rgb(124, 58, 237);
pub const ACCENT_2: Color32 = Color32::from_rgb(37, 99, 235);
pub const SUCCESS: Color32 = Color32::from_rgb(52, 211, 153);
pub const WARNING: Color32 = Color32::from_rgb(251, 191, 36);
pub const DANGER: Color32 = Color32::from_rgb(248, 113, 113);

pub fn apply(ctx: &egui::Context) {
    let mut v = egui::Visuals::dark();
    v.panel_fill = BG;
    v.window_fill = SURFACE;
    v.extreme_bg_color = SURFACE_2;
    v.faint_bg_color = SURFACE;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0_f32, TEXT);
    v.hyperlink_color = Color32::from_rgb(167, 139, 250);
    v.window_rounding = Rounding::same(12.0);
    v.menu_rounding = Rounding::same(10.0);
    v.window_stroke = Stroke::new(1.0_f32, BORDER);
    v.popup_shadow = epaint::Shadow { offset: vec2(0.0, 8.0), blur: 24.0, spread: 0.0, color: Color32::from_black_alpha(120) };

    let w = &mut v.widgets;
    for (state, fill) in [
        (&mut w.inactive, SURFACE_2),
        (&mut w.hovered, SURFACE_3),
        (&mut w.active, SURFACE_3),
        (&mut w.open, SURFACE_3),
    ] {
        state.bg_fill = fill;
        state.weak_bg_fill = fill;
        state.rounding = Rounding::same(8.0);
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0_f32, TEXT);
    }
    w.hovered.bg_stroke = Stroke::new(1.0_f32, with_alpha(ACCENT, 140));
    w.noninteractive.bg_fill = SURFACE;
    w.noninteractive.bg_stroke = Stroke::new(1.0_f32, BORDER);
    w.noninteractive.fg_stroke = Stroke::new(1.0_f32, TEXT);
    w.noninteractive.rounding = Rounding::same(8.0);
    ctx.set_visuals(v);

    ctx.style_mut(|s| {
        s.spacing.button_padding = vec2(14.0, 7.0);
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.menu_margin = Margin::same(6.0);
        s.text_styles.insert(TextStyle::Heading, FontId::proportional(24.0));
        s.text_styles.insert(TextStyle::Body, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Button, FontId::proportional(14.5));
        s.text_styles.insert(TextStyle::Small, FontId::proportional(12.0));
    });
}

pub fn with_alpha(c: Color32, a: u8) -> Color32 {
    Color32::from_rgba_unmultiplied(c.r(), c.g(), c.b(), a)
}

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let l = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgba_unmultiplied(l(a.r(), b.r()), l(a.g(), b.g()), l(a.b(), b.b()), l(a.a(), b.a()))
}

/// A rectangle filled with a left-to-right gradient (no rounding).
pub fn gradient_rect(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    let mut mesh = Mesh::default();
    mesh.colored_vertex(rect.left_top(), left);
    mesh.colored_vertex(rect.right_top(), right);
    mesh.colored_vertex(rect.right_bottom(), right);
    mesh.colored_vertex(rect.left_bottom(), left);
    mesh.add_triangle(0, 1, 2);
    mesh.add_triangle(0, 2, 3);
    painter.add(Shape::mesh(mesh));
}

/// Soft radial glow (a smooth gradient fan), used for the ambient background light.
pub fn glow(painter: &Painter, center: Pos2, radius: f32, color: Color32) {
    const SEGMENTS: u32 = 64;
    let mut mesh = Mesh::default();
    mesh.colored_vertex(center, color);
    // Two rings so the falloff is softer than a straight linear fade.
    let mid = with_alpha(color, color.a() / 3);
    for i in 0..SEGMENTS {
        let a = i as f32 / SEGMENTS as f32 * std::f32::consts::TAU;
        let dir = vec2(a.cos(), a.sin());
        mesh.colored_vertex(center + dir * radius * 0.45, mid);
        mesh.colored_vertex(center + dir * radius, Color32::TRANSPARENT);
    }
    for i in 0..SEGMENTS {
        let (m0, o0) = (1 + 2 * i, 2 + 2 * i);
        let (m1, o1) = (1 + 2 * ((i + 1) % SEGMENTS), 2 + 2 * ((i + 1) % SEGMENTS));
        mesh.add_triangle(0, m0, m1);
        mesh.add_triangle(m0, o0, o1);
        mesh.add_triangle(m0, o1, m1);
    }
    painter.add(Shape::mesh(mesh));
}

/// Rounded card with a subtle border.
pub fn card() -> Frame {
    Frame::none()
        .fill(SURFACE)
        .rounding(14.0)
        .stroke(Stroke::new(1.0_f32, BORDER))
        .inner_margin(Margin::same(16.0))
}

pub fn primary_button(text: &str) -> Button<'static> {
    Button::new(RichText::new(text.to_owned()).color(Color32::WHITE).strong())
        .fill(ACCENT)
        .rounding(10.0)
        .min_size(vec2(0.0, 34.0))
}

pub fn ghost_button(text: &str) -> Button<'static> {
    Button::new(RichText::new(text.to_owned()).color(TEXT))
        .fill(SURFACE_2)
        .rounding(10.0)
        .min_size(vec2(0.0, 34.0))
}

/// Pill-shaped on/off switch.
pub fn toggle(ui: &mut Ui, on: &mut bool) -> Response {
    let size = vec2(44.0, 24.0);
    let (rect, mut resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    let t = ui.ctx().animate_bool(resp.id, *on);
    let painter = ui.painter();
    let fill = mix(SURFACE_3, ACCENT, t);
    painter.rect(rect, Rounding::same(12.0), fill, Stroke::new(1.0_f32, mix(BORDER, ACCENT, t)));
    let x = egui::lerp((rect.left() + 12.0)..=(rect.right() - 12.0), t);
    painter.circle_filled(pos2(x, rect.center().y), 8.5, Color32::WHITE);
    resp
}

const SEGMENT_W: f32 = 62.0;

/// A row of options where exactly one is selected. Returns true when it changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, current: &mut T, options: &[(T, &str)]) -> bool {
    let mut changed = false;
    Frame::none()
        .fill(SURFACE_2)
        .rounding(10.0)
        .inner_margin(Margin::same(3.0))
        .show(ui, |ui| {
            // Each segment is at least SEGMENT_W wide, wider if its label needs it.
            let font = TextStyle::Button.resolve(ui.style());
            let widths: Vec<f32> = options
                .iter()
                .map(|(_, l)| {
                    let text_w = ui.fonts(|f| f.layout_no_wrap(l.to_string(), font.clone(), MUTED).size().x);
                    (text_w + 24.0).max(SEGMENT_W)
                })
                .collect();
            // Fixed-size, left-to-right box so it hugs its buttons in any parent layout.
            let size = vec2(widths.iter().sum::<f32>() + (widths.len() as f32 - 1.0) * 2.0, 28.0);
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                for ((value, label), w) in options.iter().zip(&widths) {
                    let selected = *current == *value;
                    let text = RichText::new(*label).color(if selected { Color32::WHITE } else { MUTED });
                    let button = Button::new(text)
                        .fill(if selected { ACCENT } else { Color32::TRANSPARENT })
                        .stroke(Stroke::NONE)
                        .rounding(8.0)
                        .min_size(vec2(*w, 28.0));
                    if ui.add(button).clicked() && !selected {
                        *current = *value;
                        changed = true;
                    }
                }
            });
        });
    changed
}

/// Small rounded label like "VIDEO", optionally with a status dot in front.
pub fn chip(painter: &Painter, at: Pos2, text: &str, fg: Color32, bg: Color32, dot: Option<Color32>) -> Rect {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(10.5), fg);
    let dot_w = if dot.is_some() { 10.0 } else { 0.0 };
    let rect = Rect::from_min_size(at, galley.size() + vec2(14.0 + dot_w, 6.0));
    painter.rect_filled(rect, Rounding::same(rect.height() / 2.0), bg);
    if let Some(c) = dot {
        painter.circle_filled(pos2(rect.left() + 10.0, rect.center().y), 3.0, c);
    }
    painter.galley(rect.min + vec2(7.0 + dot_w, 3.0), galley, fg);
    rect
}

/// A filled status dot followed by a label.
pub fn status(ui: &mut Ui, color: Color32, text: &str) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 6.0;
        let label = |ui: &mut Ui| ui.label(RichText::new(text).color(color).strong());
        // Keep the dot in front of the text even in right-to-left layouts.
        let rtl = ui.layout().prefer_right_to_left();
        if rtl {
            label(ui);
        }
        let (r, _) = ui.allocate_exact_size(vec2(8.0, 8.0), Sense::hover());
        ui.painter().circle_filled(r.center(), 4.0, color);
        if !rtl {
            label(ui);
        }
    });
}
