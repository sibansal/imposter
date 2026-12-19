//! The app icon, rendered from `assets/icon.svg`.

use resvg::{tiny_skia, usvg};
use std::path::Path;

pub const SVG: &str = include_str!("../assets/icon.svg");

/// Render the icon as a square pixmap of `size` pixels (premultiplied RGBA).
pub fn render(size: u32) -> Option<tiny_skia::Pixmap> {
    let tree = usvg::Tree::from_str(SVG, &usvg::Options::default(), &usvg::Resolvers::default()).ok()?;
    let mut pixmap = tiny_skia::Pixmap::new(size, size)?;
    let scale = size as f32 / tree.size().width();
    resvg::render(&tree, tiny_skia::Transform::from_scale(scale, scale), &mut pixmap.as_mut());
    Some(pixmap)
}

/// Window / Dock icon (straight alpha, as eframe expects).
pub fn icon_data(size: u32) -> Option<egui::IconData> {
    let pixmap = render(size)?;
    let rgba = pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect();
    Some(egui::IconData { rgba, width: size, height: size })
}

/// egui image for in-app use (premultiplied alpha).
pub fn color_image(size: u32) -> Option<egui::ColorImage> {
    let pixmap = render(size)?;
    Some(egui::ColorImage::from_rgba_premultiplied([size as usize, size as usize], pixmap.data()))
}

/// Write a macOS `.iconset` folder; turn it into `.icns` with `iconutil -c icns`.
pub fn export_iconset(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    for base in [16u32, 32, 128, 256, 512] {
        for scale in [1u32, 2] {
            let px = base * scale;
            let name = if scale == 1 { format!("icon_{base}x{base}.png") } else { format!("icon_{base}x{base}@2x.png") };
            let pixmap = render(px).ok_or_else(|| std::io::Error::other("failed to render icon"))?;
            pixmap.save_png(dir.join(name)).map_err(std::io::Error::other)?;
        }
    }
    Ok(())
}
