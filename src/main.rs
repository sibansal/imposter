mod app;
mod icon;
mod ram;
mod rules;
mod scanner;
mod theme;
mod treemap;
mod util;

/// `imposter --report [PATH]` prints a text report instead of opening the window.
fn report(path: std::path::PathBuf) {
    use util::fmt_bytes;
    let whole_disk = path == std::path::Path::new("/");
    let handle = scanner::start(path, whole_disk, || {});
    let res = handle.rx.recv().expect("scan result");
    println!(
        "Scanned {} · {} · {} files · {} dirs · {} unreadable · {:.2}s\n",
        res.root_path.display(),
        fmt_bytes(res.total()),
        res.files,
        res.dirs,
        res.errors,
        res.elapsed.as_secs_f32()
    );
    println!("{:<34} {:>10} {:>10}  {}", "CATEGORY", "SIZE", "FILES", "DEFAULT RISK");
    for c in &res.cat_totals {
        let i = c.cat.info();
        println!("{:<34} {:>10} {:>10}  {}", i.name, fmt_bytes(c.bytes), c.files, i.risk.label());
    }
    println!("\nRISK");
    for r in rules::Risk::ALL {
        println!("  {:<12} {:>10}", r.label(), fmt_bytes(res.risk_totals[r.idx()]));
    }
    println!("\nTOP ITEMS");
    for it in res.items.iter().take(25) {
        println!("  {:>10}  {:<10} {:<28} {}", fmt_bytes(it.size), it.risk.label(), it.cat.info().name, util::pretty_path(&it.path));
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--report") {
        let path = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(scanner::home_dir);
        report(path);
        return Ok(());
    }
    if let Some(i) = args.iter().position(|a| a == "--export-iconset") {
        let dir = args.get(i + 1).map(std::path::PathBuf::from).unwrap_or_else(|| "Imposter.iconset".into());
        icon::export_iconset(&dir).expect("export iconset");
        return Ok(());
    }
    // `imposter PATH` opens the window and scans PATH right away.
    let start_path = args.get(1).filter(|a| !a.starts_with('-')).map(std::path::PathBuf::from);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Imposter")
            .with_app_id("dev.imposter.app")
            .with_inner_size([1320.0, 860.0])
            .with_min_inner_size([1080.0, 680.0])
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_icon(icon::icon_data(512).unwrap_or_default()),
        ..Default::default()
    };
    eframe::run_native("Imposter", options, Box::new(|cc| Ok(Box::new(app::App::new(cc, start_path)))))
}
