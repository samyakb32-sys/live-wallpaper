//! Startup animation: a glass card that floats over the real desktop (the window
//! is transparent), with the logo springing in, the name rising letter by letter,
//! and a progress bar that tracks the actual startup work.
//!
//! Timeline (seconds): card 0.05 → logo 0.35 → name 0.8 → progress 0.95–2.55
//! (the saved wallpaper is attached at 45%) → glow → fade out at 3.0 → done 3.5.
//! A click anywhere skips straight to the fade-out.

use eframe::egui::{
    self, emath::TSTransform, epaint, pos2, vec2, Align2, Color32, FontId, Id, LayerId, Order,
    Painter, Rect, Rounding, Stroke, TextureHandle,
};

use crate::theme::{self, ACCENT, ACCENT_2};

pub const WINDOW_SIZE: [f32; 2] = [560.0, 520.0];

const CARD_W: f32 = 432.0;
const CARD_H: f32 = 396.0;
const PROGRESS_START: f64 = 0.95;
const PROGRESS_LEN: f64 = 1.6;
const EXIT_START: f64 = PROGRESS_START + PROGRESS_LEN + 0.45;
const EXIT_LEN: f64 = 0.5;
const ATTACH_AT: f32 = 0.45;

const STEPS: [(f32, &str); 5] = [
    (0.00, "Waking up the engine…"),
    (0.18, "Loading decoders: MP4 · MKV · WebM · GIF…"),
    (0.45, "Attaching to the desktop layer…"),
    (0.72, "Calibrating motion behind your icons…"),
    (0.995, "Ready"),
];

/// Shown at the foot of the startup card, followed by a painted 😁 (egui's emoji
/// font is monochrome, so the face is drawn in colour instead).
pub const CREDIT: &str = "MADE BY SAMYAK BHADKE  ·  enjoy";

const NAME_TOP: Color32 = Color32::from_rgb(255, 255, 255);
const NAME_TINT: Color32 = Color32::from_rgb(199, 210, 254);
const MUTED: Color32 = Color32::from_rgb(154, 160, 180);

pub enum Event {
    Running,
    /// Progress reached the "attach" step: do the real startup work now.
    Attach,
    Finished,
}

struct Particle {
    x: f32,
    y: f32,
    r: f32,
    speed: f32,
    wobble: f32,
    color: Color32,
    alpha: f32,
}

pub struct Splash {
    start: Option<f64>,
    attached: bool,
    particles: Vec<Particle>,
    seed: u32,
    last_time: f64,
}

impl Default for Splash {
    fn default() -> Self {
        Self::new()
    }
}

impl Splash {
    pub fn new() -> Self {
        Splash { start: None, attached: false, particles: Vec::new(), seed: 0x9E37_79B9, last_time: 0.0 }
    }

    fn rand(&mut self) -> f32 {
        // xorshift: tiny, deterministic, good enough for sparkles.
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 17;
        self.seed ^= self.seed << 5;
        (self.seed % 10_000) as f32 / 10_000.0
    }

    fn spawn(&mut self, screen: Rect, anywhere: bool) -> Particle {
        const PALETTE: [Color32; 5] = [
            Color32::from_rgb(139, 92, 246),
            Color32::from_rgb(96, 165, 250),
            Color32::from_rgb(167, 139, 250),
            Color32::from_rgb(59, 130, 246),
            Color32::from_rgb(224, 231, 255),
        ];
        let x = screen.left() + self.rand() * screen.width();
        let y = if anywhere { screen.top() + self.rand() * screen.height() } else { screen.bottom() + 8.0 };
        let color = PALETTE[(self.rand() * PALETTE.len() as f32) as usize % PALETTE.len()];
        Particle {
            x,
            y,
            r: 0.7 + self.rand() * 1.8,
            speed: 6.0 + self.rand() * 16.0,
            wobble: self.rand() * std::f32::consts::TAU,
            color,
            alpha: 0.2 + self.rand() * 0.45,
        }
    }

    /// Elapsed animation time in seconds.
    fn t(&mut self, now: f64) -> f64 {
        now - *self.start.get_or_insert(now)
    }

    pub fn show(&mut self, ctx: &egui::Context, logo: &TextureHandle) -> Event {
        ctx.request_repaint();
        let now = ctx.input(|i| i.time);
        let mut t = self.t(now);
        let dt = (now - self.last_time).clamp(0.0, 0.1) as f32;
        self.last_time = now;

        // Click to skip.
        if t < EXIT_START && ctx.input(|i| i.pointer.any_click()) {
            self.start = Some(now - EXIT_START);
            t = EXIT_START;
        }

        let screen = ctx.screen_rect();
        let center = screen.center() - vec2(0.0, 18.0);
        let card = Rect::from_center_size(center, vec2(CARD_W, CARD_H));

        let exit = clamp01(((t - EXIT_START) / EXIT_LEN) as f32);
        let card_in = ease_out_cubic(clamp01(((t - 0.05) / 0.5) as f32));
        let spring = ease_out_back(clamp01(((t - 0.05) / 0.6) as f32), 1.4);
        let opacity = card_in * (1.0 - exit);
        let scale = (0.95 + 0.05 * spring) * (1.0 + 0.05 * exit);
        let dy = 16.0 * (1.0 - spring);

        self.particles(ctx, screen, dt, opacity);

        // Everything on the card lives on one layer we can scale as a whole.
        let layer = LayerId::new(Order::Middle, Id::new("splash_card"));
        ctx.set_transform_layer(
            layer,
            TSTransform::new(center.to_vec2() * (1.0 - scale) + vec2(0.0, dy), scale),
        );
        let mut painter = ctx.layer_painter(layer);
        painter.set_opacity(opacity);

        let progress = ease_in_out_cubic(clamp01(((t - PROGRESS_START) / PROGRESS_LEN) as f32));
        let done = ease_out_cubic(clamp01(((t - PROGRESS_START - PROGRESS_LEN) / 0.3) as f32));
        card_body(&painter, card, done);
        self.logo(&painter, logo, card, t);
        name(&painter, card, t);
        let tag_in = ease_out_cubic(clamp01(((t - 1.05) / 0.5) as f32));
        painter.text(
            pos2(card.center().x, card.top() + 44.0 + 104.0 + 20.0 + 36.0 + 8.0 + 11.0 + 8.0 * (1.0 - tag_in)),
            Align2::CENTER_CENTER,
            crate::ui::TAGLINE,
            FontId::proportional(15.0),
            theme::with_alpha(MUTED, (255.0 * tag_in) as u8),
        );
        // Status row, bar and footer fade in once the logo has landed.
        let mut lower = painter.clone();
        lower.multiply_opacity(ease_out_cubic(clamp01(((t - 0.7) / 0.4) as f32)));
        progress_bar(&lower, card, progress, t);
        lower.text(
            pos2(card.center().x, card.bottom() - 66.0 - 7.0),
            Align2::CENTER_CENTER,
            format!("V{}  ·  WRITTEN IN RUST  ·  MP4  ·  MKV  ·  WEBM  ·  GIF", env!("CARGO_PKG_VERSION")),
            FontId::proportional(10.5),
            white(92),
        );

        // Credit line at the foot of the card.
        let credit_in = ease_out_cubic(clamp01(((t - 1.2) / 0.6) as f32));
        let mut credit = painter.clone();
        credit.multiply_opacity(credit_in);
        let galley = credit.layout_no_wrap(CREDIT.to_owned(), FontId::proportional(13.0), NAME_TINT);
        let face = 16.0;
        let total = galley.size().x + 6.0 + face;
        let y = card.bottom() - 34.0 + 6.0 * (1.0 - credit_in);
        let left = card.center().x - total / 2.0;
        credit.galley(pos2(left, y - galley.size().y / 2.0), galley.clone(), NAME_TINT);
        grin_face(&credit, pos2(left + galley.size().x + 6.0 + face / 2.0, y), face / 2.0);

        // "Starting…" hint under the card, with a shadow so it reads on any wallpaper.
        let hint_alpha = (0.45 + 0.55 * (0.5 + 0.5 * (t as f32 * std::f32::consts::TAU / 1.8).sin())) * opacity;
        let hint_pos = pos2(center.x, card.bottom() + 26.0);
        let mut hint = ctx.layer_painter(LayerId::new(Order::Middle, Id::new("splash_hint")));
        hint.set_opacity(hint_alpha);
        let hint_text = "Starting Live Wallpaper…  (click to skip)";
        hint.text(hint_pos + vec2(0.0, 1.0), Align2::CENTER_CENTER, hint_text, FontId::proportional(12.5), Color32::from_black_alpha(200));
        hint.text(hint_pos, Align2::CENTER_CENTER, hint_text, FontId::proportional(12.5), white(200));

        if !self.attached && progress >= ATTACH_AT {
            self.attached = true;
            return Event::Attach;
        }
        if t >= EXIT_START + EXIT_LEN {
            if !self.attached {
                self.attached = true;
                return Event::Attach;
            }
            return Event::Finished;
        }
        Event::Running
    }

    fn particles(&mut self, ctx: &egui::Context, screen: Rect, dt: f32, opacity: f32) {
        if self.particles.is_empty() {
            for _ in 0..42 {
                let p = self.spawn(screen, true);
                self.particles.push(p);
            }
        }
        let painter = ctx.layer_painter(LayerId::new(Order::Background, Id::new("splash_particles")));
        for i in 0..self.particles.len() {
            let p = &mut self.particles[i];
            p.y -= p.speed * dt;
            p.wobble += 1.2 * dt;
            if p.y < screen.top() - 10.0 {
                self.particles[i] = self.spawn(screen, false);
                continue;
            }
            let p = &self.particles[i];
            let x = p.x + p.wobble.sin() * 14.0;
            // Fade out near the window edges so the window's rectangle never shows.
            let edge = (x - screen.left())
                .min(screen.right() - x)
                .min(p.y - screen.top())
                .min(screen.bottom() - p.y);
            let fade = clamp01(edge / 60.0);
            let twinkle = 0.7 + 0.3 * (p.wobble * 2.0).sin();
            let a = (p.alpha * twinkle * fade * opacity * 255.0) as u8;
            painter.circle_filled(pos2(x, p.y), p.r, theme::with_alpha(p.color, a));
        }
    }

    fn logo(&self, painter: &Painter, logo: &TextureHandle, card: Rect, t: f64) {
        let lt = clamp01(((t - 0.35) / 0.6) as f32);
        if lt <= 0.0 {
            return;
        }
        let alpha = ease_out_cubic(clamp01(((t - 0.35) / 0.4) as f32));
        let pop = ease_out_back(lt, 2.2);
        let size = 104.0 * (0.4 + 0.6 * pop);
        let rot = -8f32.to_radians() * (1.0 - pop);
        let bob = if t > 1.4 { -5.0 * (0.5 - 0.5 * (((t - 1.4) as f32) * std::f32::consts::TAU / 5.5).cos()) } else { 0.0 };
        let c = pos2(card.center().x, card.top() + 44.0 + 52.0 + bob);
        let rect = Rect::from_center_size(c, vec2(size, size));

        // Pulsing ring behind the logo.
        if t > 0.4 {
            let phase = (((t - 0.4) % 2.3) / 2.3) as f32;
            if phase < 0.7 {
                let k = phase / 0.7;
                let ring = Rect::from_center_size(c, vec2(118.0, 118.0) * (0.92 + 0.36 * k));
                painter.rect_stroke(ring, 32.0 * (0.92 + 0.36 * k), Stroke::new(1.5_f32, theme::with_alpha(Color32::from_rgb(139, 92, 246), (0.85 * (1.0 - k) * 160.0 * alpha) as u8)));
            }
        }
        // Coloured glow under the logo.
        let glow = epaint::Shadow { offset: vec2(0.0, 12.0), blur: 34.0, spread: 0.0, color: theme::with_alpha(ACCENT, (150.0 * alpha) as u8) };
        painter.add(glow.as_shape(rect.shrink(8.0), 26.0 * size / 104.0));

        // The logo texture already has transparent rounded corners, so a rotated quad is enough.
        let mut mesh = egui::Mesh::with_texture(logo.id());
        mesh.add_rect_with_uv(rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), white((255.0 * alpha) as u8));
        mesh.rotate(egui::emath::Rot2::from_angle(rot), c);
        painter.add(egui::Shape::mesh(mesh));
    }
}

fn card_body(painter: &Painter, card: Rect, done: f32) {
    let rounding = Rounding::same(24.0);
    // Soft black drop shadow + violet glow (stronger once loading is done).
    let drop = epaint::Shadow { offset: vec2(0.0, 30.0), blur: 70.0, spread: -14.0, color: Color32::from_black_alpha(170) };
    painter.add(drop.as_shape(card, rounding));
    let glow = epaint::Shadow {
        offset: vec2(0.0, 0.0),
        blur: 70.0 + 30.0 * done,
        spread: -16.0 + 8.0 * done,
        color: theme::with_alpha(ACCENT, (110.0 + 80.0 * done) as u8),
    };
    painter.add(glow.as_shape(card, rounding));

    // Solid glass-dark body: without a real backdrop blur, a see-through card just
    // looks muddy over busy wallpapers, so the glass feel comes from the sheen + border.
    painter.rect_filled(card, rounding, Color32::from_rgb(22, 22, 36));
    // Light from the top: stacked top-rounded layers build a soft vertical fade
    // that always stays inside the card's rounded corners.
    const LAYERS: usize = 18;
    for i in 0..LAYERS {
        let h = card.height() * 0.5 * (1.0 - i as f32 / LAYERS as f32);
        let layer = Rect::from_min_size(card.min, vec2(card.width(), h));
        let r = Rounding { nw: 24.0, ne: 24.0, sw: 0.0, se: 0.0 };
        painter.rect_filled(layer, r, white(2));
    }
    // Crisp highlight along the top edge.
    painter.line_segment(
        [pos2(card.left() + 24.0, card.top() + 0.5), pos2(card.right() - 24.0, card.top() + 0.5)],
        Stroke::new(1.0_f32, white(40)),
    );

    let border = theme::mix(white(28), theme::with_alpha(Color32::from_rgb(139, 92, 246), 150), done);
    painter.rect_stroke(card, rounding, Stroke::new(1.0_f32, border));
}

fn name(painter: &Painter, card: Rect, t: f64) {
    let text = crate::ui::TITLE;
    let font = FontId::proportional(30.0);
    let y = card.top() + 44.0 + 104.0 + 20.0 + 18.0;
    let glyphs: Vec<_> = text
        .chars()
        .map(|c| painter.layout_no_wrap(c.to_string(), font.clone(), NAME_TOP))
        .collect();
    let width: f32 = glyphs.iter().map(|g| g.size().x).sum();
    let mut x = card.center().x - width / 2.0;
    for (i, g) in glyphs.into_iter().enumerate() {
        let lt = ease_out_cubic(clamp01(((t - 0.8 - i as f64 * 0.026) / 0.55) as f32));
        let w = g.size().x;
        if lt > 0.0 {
            // Slight white-to-lavender tint across the word, like the HTML gradient.
            let color = theme::mix(NAME_TOP, NAME_TINT, (x - card.left()) / card.width());
            let color = theme::with_alpha(color, (255.0 * lt) as u8);
            let pos = pos2(x, y - g.size().y / 2.0 + 14.0 * (1.0 - lt));
            painter.galley_with_override_text_color(pos, g, color);
        }
        x += w;
    }
}

fn progress_bar(painter: &Painter, card: Rect, progress: f32, t: f64) {
    let left = card.left() + 44.0;
    let right = card.right() - 44.0;
    let row_y = card.top() + 44.0 + 104.0 + 20.0 + 36.0 + 8.0 + 22.0 + 28.0 + 9.0;

    let status = STEPS.iter().rev().find(|(at, _)| progress >= *at).map(|s| s.1).unwrap_or(STEPS[0].1);
    painter.text(pos2(left, row_y), Align2::LEFT_CENTER, status, FontId::proportional(13.0), MUTED);
    painter.text(
        pos2(right, row_y),
        Align2::RIGHT_CENTER,
        format!("{}%", (progress * 100.0).round() as u32),
        FontId::monospace(13.0),
        NAME_TINT,
    );

    let track = Rect::from_min_max(pos2(left, row_y + 19.0), pos2(right, row_y + 25.0));
    painter.rect_filled(track, 3.0, white(22));
    let w = track.width() * progress;
    if w < 1.0 {
        return;
    }
    let fill = Rect::from_min_size(track.min, vec2(w, track.height()));
    let glow = epaint::Shadow { offset: vec2(0.0, 0.0), blur: 14.0, spread: 0.0, color: Color32::from_rgba_unmultiplied(99, 102, 241, 150) };
    painter.add(glow.as_shape(fill, 3.0));
    pill_gradient(painter, fill, ACCENT, ACCENT_2);

    // Moving sheen across the filled part.
    let phase = ((t % 1.5) / 1.5) as f32;
    let sheen_w = fill.width().max(40.0) * 0.6;
    let sx = fill.left() - sheen_w + (fill.width() + sheen_w) * phase;
    let clipped = painter.with_clip_rect(fill);
    let band = Rect::from_min_size(pos2(sx, fill.top()), vec2(sheen_w, fill.height()));
    let mid = Rect::from_min_size(pos2(sx + sheen_w / 2.0, fill.top()), vec2(sheen_w / 2.0, fill.height()));
    theme::gradient_rect(&clipped, Rect::from_min_max(band.min, pos2(mid.left(), band.bottom())), Color32::TRANSPARENT, white(90));
    theme::gradient_rect(&clipped, mid, white(90), Color32::TRANSPARENT);
}

/// A colourful "grinning face with smiling eyes" (😁), drawn with shapes.
fn grin_face(painter: &Painter, c: egui::Pos2, r: f32) {
    let yellow = Color32::from_rgb(255, 204, 77);
    let brown = Color32::from_rgb(102, 69, 0);
    painter.circle(c, r, yellow, Stroke::new(1.0_f32, Color32::from_rgb(230, 160, 30)));
    // Smiling eyes: little upside-down "v" shapes.
    let eye = Stroke::new(1.3_f32, brown);
    for dx in [-0.38, 0.38] {
        let e = c + vec2(dx * r, -0.22 * r);
        painter.line_segment([e + vec2(-0.2 * r, 0.12 * r), e + vec2(0.0, -0.1 * r)], eye);
        painter.line_segment([e + vec2(0.0, -0.1 * r), e + vec2(0.2 * r, 0.12 * r)], eye);
    }
    // Wide grin: a dark half-moon with a band of white teeth on top.
    let mouth_c = c + vec2(0.0, 0.12 * r);
    let (w, h) = (0.62 * r, 0.55 * r);
    let half_moon = |shrink: f32| -> Vec<egui::Pos2> {
        (0..=16)
            .map(|i| {
                let a = std::f32::consts::PI * i as f32 / 16.0;
                mouth_c + vec2((w - shrink) * a.cos(), (h - shrink) * a.sin())
            })
            .collect()
    };
    painter.add(egui::Shape::convex_polygon(half_moon(0.0), brown, Stroke::NONE));
    let teeth = Rect::from_min_max(mouth_c + vec2(-w + 0.12 * r, 0.04 * r), mouth_c + vec2(w - 0.12 * r, 0.24 * r));
    painter.rect_filled(teeth, 1.0, Color32::WHITE);
}

/// A horizontal gradient with fully rounded ends.
fn pill_gradient(painter: &Painter, rect: Rect, left: Color32, right: Color32) {
    let r = rect.height() / 2.0;
    if rect.width() <= rect.height() {
        painter.rect_filled(rect, r, left);
        return;
    }
    painter.circle_filled(pos2(rect.left() + r, rect.center().y), r, left);
    painter.circle_filled(pos2(rect.right() - r, rect.center().y), r, right);
    theme::gradient_rect(painter, Rect::from_min_max(pos2(rect.left() + r, rect.top()), pos2(rect.right() - r, rect.bottom())), left, right);
}

/// White at `a` opacity, premultiplied in gamma space so small alphas stay subtle.
/// (egui's unmultiplied/white-alpha helpers premultiply in linear space, which makes
/// faint white overlays far brighter than their alpha suggests.)
fn white(a: u8) -> Color32 {
    Color32::from_rgba_premultiplied(a, a, a, a)
}

fn clamp01(x: f32) -> f32 {
    x.clamp(0.0, 1.0)
}

fn ease_out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

fn ease_in_out_cubic(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x * x * x
    } else {
        1.0 - (-2.0 * x + 2.0).powi(3) / 2.0
    }
}

/// Overshoots a little before settling, like a spring.
fn ease_out_back(x: f32, overshoot: f32) -> f32 {
    let c3 = overshoot + 1.0;
    1.0 + c3 * (x - 1.0).powi(3) + overshoot * (x - 1.0).powi(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn easings_start_at_0_and_end_at_1() {
        for f in [ease_out_cubic, ease_in_out_cubic, |x| ease_out_back(x, 1.4)] {
            assert!(f(0.0).abs() < 1e-5);
            assert!((f(1.0) - 1.0).abs() < 1e-5);
        }
    }

    #[test]
    fn spring_overshoots() {
        assert!((0..100).map(|i| ease_out_back(i as f32 / 100.0, 1.4)).any(|v| v > 1.0));
    }

    #[test]
    fn attach_step_text_exists() {
        assert!(STEPS.iter().any(|(at, _)| (*at - ATTACH_AT).abs() < 1e-6));
    }
}
