//! Squarified treemap layout (Bruls, Huizing, van Wijk).

use egui::{Pos2, Rect, vec2};

/// Lay out `values` (sorted descending, all > 0) inside `rect`.
pub fn squarify(values: &[f64], rect: Rect) -> Vec<Rect> {
    let mut out = Vec::with_capacity(values.len());
    let total: f64 = values.iter().sum();
    if total <= 0.0 || rect.width() <= 0.0 || rect.height() <= 0.0 {
        return vec![Rect::NOTHING; values.len()];
    }
    let scale = (rect.width() as f64 * rect.height() as f64) / total;
    let areas: Vec<f64> = values.iter().map(|v| v * scale).collect();

    let (mut x0, mut y0, x1, y1) = (rect.left() as f64, rect.top() as f64, rect.right() as f64, rect.bottom() as f64);
    let mut i = 0;
    while i < areas.len() {
        let (w, h) = (x1 - x0, y1 - y0);
        let short = w.min(h).max(1e-9);
        let mut end = i + 1;
        let mut best = worst(&areas[i..end], short);
        while end < areas.len() {
            let candidate = worst(&areas[i..end + 1], short);
            if candidate <= best {
                best = candidate;
                end += 1;
            } else {
                break;
            }
        }
        let row = &areas[i..end];
        let sum: f64 = row.iter().sum();
        if w >= h {
            let col_w = (sum / h.max(1e-9)).min(w);
            let mut y = y0;
            for a in row {
                let rh = a / col_w.max(1e-9);
                out.push(Rect::from_min_size(Pos2::new(x0 as f32, y as f32), vec2(col_w as f32, rh as f32)));
                y += rh;
            }
            x0 += col_w;
        } else {
            let row_h = (sum / w.max(1e-9)).min(h);
            let mut x = x0;
            for a in row {
                let rw = a / row_h.max(1e-9);
                out.push(Rect::from_min_size(Pos2::new(x as f32, y0 as f32), vec2(rw as f32, row_h as f32)));
                x += rw;
            }
            y0 += row_h;
        }
        i = end;
    }
    out
}

fn worst(row: &[f64], short: f64) -> f64 {
    let sum: f64 = row.iter().sum();
    let max = row.iter().cloned().fold(f64::MIN, f64::max);
    let min = row.iter().cloned().fold(f64::MAX, f64::min);
    let s2 = short * short;
    let sum2 = sum * sum;
    (s2 * max / sum2).max(sum2 / (s2 * min))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn areas_are_proportional_and_fill_rect() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(600.0, 400.0));
        let vals = [6.0, 6.0, 4.0, 3.0, 2.0, 2.0, 1.0];
        let rects = squarify(&vals, rect);
        let total: f64 = vals.iter().sum();
        let mut covered = 0.0;
        for (v, r) in vals.iter().zip(&rects) {
            let expected = v / total * 240_000.0;
            let area = (r.width() * r.height()) as f64;
            assert!((area - expected).abs() / expected < 0.01, "{area} vs {expected}");
            assert!(rect.expand(0.5).contains_rect(*r));
            covered += area;
        }
        assert!((covered - 240_000.0).abs() < 10.0);
    }
}
