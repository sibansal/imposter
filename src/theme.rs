//! Visual design: palette, global style and small reusable widgets.

use egui::text::{LayoutJob, TextWrapping};
use egui::{Align2, Color32, CornerRadius, FontId, Frame, Galley, Margin, Painter, Pos2, Rect, Sense, Shadow, Stroke, Ui, Vec2, vec2};
use std::sync::Arc;

pub const BG: Color32 = Color32::from_rgb(13, 15, 20);
pub const PANEL: Color32 = Color32::from_rgb(19, 22, 30);
pub const CARD: Color32 = Color32::from_rgb(25, 29, 39);
pub const CARD_HI: Color32 = Color32::from_rgb(33, 38, 51);
pub const STROKE: Color32 = Color32::from_rgb(40, 46, 61);
pub const TEXT: Color32 = Color32::from_rgb(232, 235, 242);
pub const DIM: Color32 = Color32::from_rgb(140, 149, 168);
pub const FAINT: Color32 = Color32::from_rgb(88, 96, 114);
pub const ACCENT: Color32 = Color32::from_rgb(124, 92, 255);
pub const ACCENT2: Color32 = Color32::from_rgb(34, 211, 238);

pub fn apply(ctx: &egui::Context) {
    use egui::{FontFamily::Proportional, FontFamily::Monospace, TextStyle};
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, FontId::new(11.5, Proportional)),
            (TextStyle::Body, FontId::new(14.0, Proportional)),
            (TextStyle::Button, FontId::new(14.0, Proportional)),
            (TextStyle::Heading, FontId::new(24.0, Proportional)),
            (TextStyle::Monospace, FontId::new(13.0, Monospace)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 6.0);
        style.spacing.interact_size.y = 30.0;
        style.spacing.scroll.bar_width = 6.0;

        let v = &mut style.visuals;
        *v = egui::Visuals::dark();
        v.panel_fill = PANEL;
        v.window_fill = CARD;
        v.extreme_bg_color = BG;
        v.faint_bg_color = CARD;
        v.window_stroke = Stroke::new(1.0, STROKE);
        v.window_corner_radius = CornerRadius::same(16);
        v.menu_corner_radius = CornerRadius::same(10);
        v.window_shadow = Shadow { offset: [0, 12], blur: 40, spread: 0, color: Color32::from_black_alpha(160) };
        v.popup_shadow = Shadow { offset: [0, 6], blur: 20, spread: 0, color: Color32::from_black_alpha(140) };
        v.selection.bg_fill = ACCENT.gamma_multiply(0.55);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        v.hyperlink_color = ACCENT2;

        let w = &mut v.widgets;
        w.noninteractive.bg_fill = CARD;
        w.noninteractive.weak_bg_fill = CARD;
        w.noninteractive.bg_stroke = Stroke::new(1.0, STROKE);
        w.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
        for (ws, fill) in [(&mut w.inactive, CARD_HI), (&mut w.hovered, Color32::from_rgb(45, 51, 68)), (&mut w.active, Color32::from_rgb(55, 62, 82))] {
            ws.bg_fill = fill;
            ws.weak_bg_fill = fill;
            ws.corner_radius = CornerRadius::same(8);
            ws.bg_stroke = Stroke::NONE;
            ws.fg_stroke = Stroke::new(1.0, TEXT);
        }
        w.hovered.bg_stroke = Stroke::new(1.0, STROKE);
        w.open = w.active;
    });
}

pub fn card() -> Frame {
    Frame::new()
        .fill(CARD)
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(18))
        .stroke(Stroke::new(1.0, STROKE))
}

pub fn section_title(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(egui::RichText::new(title).size(16.0).strong().color(TEXT));
    if !subtitle.is_empty() {
        ui.label(egui::RichText::new(subtitle).size(12.5).color(DIM));
    }
    ui.add_space(6.0);
}

/// A single-line galley that ends in "…" when wider than `max_w`.
pub fn elide(painter: &Painter, text: &str, font: FontId, color: Color32, max_w: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(text.to_owned(), font, color);
    job.wrap = TextWrapping { max_width: max_w.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    painter.layout_job(job)
}

/// Paint a pill badge. `anchor` is the left-center point. Returns its width.
pub fn paint_badge(painter: &Painter, anchor: Pos2, text: &str, color: Color32) -> f32 {
    let galley = painter.layout_no_wrap(text.to_owned(), FontId::proportional(11.5), color);
    let size = galley.size() + vec2(16.0, 6.0);
    let rect = Rect::from_min_size(Pos2::new(anchor.x, anchor.y - size.y / 2.0), size);
    painter.rect_filled(rect, CornerRadius::same(255), color.gamma_multiply(0.16));
    painter.galley(rect.min + vec2(8.0, 3.0), galley, color);
    size.x
}

pub fn badge(ui: &mut Ui, text: &str, color: Color32) {
    let galley_w = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(11.5), color).size().x;
    let (rect, _) = ui.allocate_exact_size(vec2(galley_w + 16.0, 22.0), Sense::hover());
    paint_badge(ui.painter(), rect.left_center(), text, color);
}

pub fn paint_bar(painter: &Painter, rect: Rect, frac: f32, color: Color32) {
    let r = CornerRadius::same((rect.height() / 2.0) as u8);
    painter.rect_filled(rect, r, Color32::from_white_alpha(14));
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let w = (rect.width() * f).max(rect.height());
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(w, rect.height())), r, color);
    }
}

pub fn bar(ui: &mut Ui, frac: f32, color: Color32, height: f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    paint_bar(ui.painter(), rect, frac, color);
}

/// Horizontal stacked bar. Returns the index of the hovered segment.
pub fn stacked_bar(ui: &mut Ui, segments: &[(f32, Color32)], height: f32) -> Option<usize> {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let painter = ui.painter();
    let r = CornerRadius::same((height / 2.0).min(255.0) as u8);
    painter.rect_filled(rect, r, Color32::from_white_alpha(12));
    let total: f32 = segments.iter().map(|s| s.0).sum();
    if total <= 0.0 {
        return None;
    }
    let clip = painter.with_clip_rect(rect);
    // Draw a rounded mask by painting segments inside a clip and rounding the ends.
    let mut x = rect.left();
    let mut hovered = None;
    let hover_pos = resp.hover_pos();
    for (i, (v, c)) in segments.iter().enumerate() {
        let w = rect.width() * v / total;
        if w <= 0.0 {
            continue;
        }
        let seg = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new((x + w).min(rect.right()), rect.bottom()));
        let is_hover = hover_pos.is_some_and(|p| seg.contains(p));
        if is_hover {
            hovered = Some(i);
        }
        clip.rect_filled(seg, CornerRadius::ZERO, if is_hover { c.gamma_multiply(1.15) } else { *c });
        if x > rect.left() {
            clip.line_segment([seg.left_top(), seg.left_bottom()], Stroke::new(2.0, CARD));
        }
        x += w;
    }
    // Round the corners by overpainting them with the card background.
    paint_round_mask(painter, rect, height / 2.0, CARD);
    hovered
}

fn paint_round_mask(painter: &Painter, rect: Rect, radius: f32, bg: Color32) {
    // Approximate rounded ends by stroking a rounded rect outline with the background color.
    let stroke_w = radius;
    painter.rect_stroke(
        rect.expand(stroke_w / 2.0),
        CornerRadius::same((radius + stroke_w / 2.0).min(255.0) as u8),
        Stroke::new(stroke_w, bg),
        egui::StrokeKind::Middle,
    );
}

pub fn stat_card(ui: &mut Ui, label: &str, value: &str, sub: &str, color: Color32) {
    card().show(ui, |ui| {
        ui.set_min_height(86.0);
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(Vec2::splat(8.0), Sense::hover());
            ui.painter().circle_filled(r.center(), 4.0, color);
            ui.label(egui::RichText::new(label).size(12.5).color(DIM));
        });
        ui.label(egui::RichText::new(value).size(26.0).strong().color(TEXT));
        if !sub.is_empty() {
            ui.label(egui::RichText::new(sub).size(12.0).color(DIM));
        }
    });
}

pub fn text_at(painter: &Painter, pos: Pos2, anchor: Align2, text: &str, size: f32, color: Color32) {
    painter.text(pos, anchor, text, FontId::proportional(size), color);
}
