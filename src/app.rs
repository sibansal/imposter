use crate::ram::{RamMonitor, RamSnapshot};
use crate::rules::{Cat, Risk};
use crate::scanner::{self, CatTotal, DirNode, Item, ScanHandle, ScanResult};
use crate::theme::*;
use crate::treemap;
use crate::util::*;
use egui::{
    Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, LayerId, Layout, Margin, Order, Pos2, Rect, RichText, Sense,
    Stroke, Ui, UiBuilder, vec2,
};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Overview,
    Categories,
    Explorer,
    Files,
    Memory,
}

#[derive(Clone, PartialEq)]
enum Target {
    Home,
    Disk,
    Custom(PathBuf),
}

impl Target {
    fn label(&self) -> String {
        match self {
            Target::Home => "🏠  Home folder".into(),
            Target::Disk => "💽  Entire disk".into(),
            Target::Custom(p) => format!("📂  {}", pretty_path(p)),
        }
    }
    fn root(&self) -> (PathBuf, bool) {
        match self {
            Target::Home => (scanner::home_dir(), false),
            Target::Disk => (PathBuf::from("/"), true),
            Target::Custom(p) => (p.clone(), false),
        }
    }
}

struct DeleteRequest {
    path: PathBuf,
    name: String,
    size: u64,
    risk: Risk,
    note: String,
    permanent: bool,
}

enum Action {
    StartScan,
    Reveal(PathBuf),
    Delete(DeleteRequest),
    OpenCategory(Cat),
    ExplorePath(PathBuf),
    ExploreInto(String),
    ExploreTo(usize),
    OpenFullDiskAccess,
}

#[derive(Default)]
struct UiState {
    selected_cat: Option<Cat>,
    explore: Vec<String>,
    item_filter: String,
    file_filter: String,
    file_risk: Option<Risk>,
}

pub struct App {
    view: View,
    target: Target,
    scan: Option<ScanHandle>,
    result: Option<ScanResult>,
    st: UiState,
    pending: Option<DeleteRequest>,
    toast: Option<(String, bool, f64)>,
    ram: RamMonitor,
    disk: Option<DiskInfo>,
    autostart: bool,
    logo: Option<egui::TextureHandle>,
    /// Debug aid: when IMPOSTER_SHOTS=<dir> is set, capture every view to PNG and quit.
    shots: Option<(PathBuf, usize, u32)>,
}

const SLATE: Color32 = Color32::from_rgb(66, 78, 99);
const REST: Color32 = Color32::from_rgb(48, 55, 71);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, start_path: Option<PathBuf>) -> Self {
        apply(&cc.egui_ctx);
        App {
            view: View::Overview,
            autostart: start_path.is_some(),
            logo: crate::icon::color_image(128).map(|img| cc.egui_ctx.load_texture("app-logo", img, egui::TextureOptions::LINEAR)),
            shots: std::env::var_os("IMPOSTER_SHOTS").map(|d| (PathBuf::from(d), 0, 0)),
            target: start_path.map(Target::Custom).unwrap_or(Target::Home),
            scan: None,
            result: None,
            st: UiState::default(),
            pending: None,
            toast: None,
            ram: RamMonitor::new(cc.egui_ctx.clone()),
            disk: disk_info("/System/Volumes/Data").or_else(|| disk_info("/")),
        }
    }

    fn start_scan(&mut self, ctx: &egui::Context) {
        if self.scan.is_some() {
            return;
        }
        let (root, whole) = self.target.root();
        let c = ctx.clone();
        self.scan = Some(scanner::start(root, whole, move || c.request_repaint()));
        self.result = None;
        self.st.explore.clear();
        if matches!(self.view, View::Memory) {
            self.view = View::Overview;
        }
    }

    fn refresh_disk(&mut self) {
        self.disk = disk_info("/System/Volumes/Data").or_else(|| disk_info("/"));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        if let Some(h) = &self.scan {
            if let Ok(res) = h.rx.try_recv() {
                if self.st.selected_cat.is_none() {
                    self.st.selected_cat = res.cat_totals.first().map(|c| c.cat);
                }
                self.result = Some(res);
                self.scan = None;
                self.refresh_disk();
            } else {
                ctx.request_repaint_after(Duration::from_millis(120));
            }
        }
    }

    fn show_toast(&mut self, ctx: &egui::Context, msg: String, ok: bool) {
        self.toast = Some((msg, ok, ctx.input(|i| i.time) + 5.0));
    }

    fn handle(&mut self, ctx: &egui::Context, acts: Vec<Action>) {
        for a in acts {
            match a {
                Action::StartScan => self.start_scan(ctx),
                Action::Reveal(p) => reveal_in_finder(&p),
                Action::Delete(req) => self.pending = Some(req),
                Action::OpenCategory(c) => {
                    self.st.selected_cat = Some(c);
                    self.st.item_filter.clear();
                    self.view = View::Categories;
                }
                Action::ExplorePath(p) => {
                    if let Some(comps) = self.result.as_ref().and_then(|r| r.rel_components(&p)) {
                        self.st.explore = comps;
                        self.view = View::Explorer;
                    }
                }
                Action::ExploreInto(name) => self.st.explore.push(name),
                Action::ExploreTo(depth) => self.st.explore.truncate(depth),
                Action::OpenFullDiskAccess => {
                    let _ = std::process::Command::new("/usr/bin/open")
                        .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles")
                        .spawn();
                }
            }
        }
    }

    fn perform_delete(&mut self, ctx: &egui::Context, req: DeleteRequest) {
        let outcome = if req.permanent {
            if req.path.is_dir() { std::fs::remove_dir_all(&req.path) } else { std::fs::remove_file(&req.path) }.map_err(|e| e.to_string())
        } else {
            use trash::macos::{DeleteMethod, TrashContextExtMacos};
            let mut tc = trash::TrashContext::default();
            tc.set_delete_method(DeleteMethod::NsFileManager);
            tc.delete(&req.path).map_err(|e| e.to_string())
        };
        match outcome {
            Ok(()) => {
                let freed = self.result.as_mut().map(|r| r.apply_removal(&req.path, req.size)).unwrap_or(req.size);
                self.refresh_disk();
                let msg = if req.permanent {
                    format!("Deleted {} · {} freed", req.name, fmt_bytes(freed))
                } else {
                    format!("Moved {} to Trash · {} freed once you empty the Trash", req.name, fmt_bytes(freed))
                };
                self.show_toast(ctx, msg, true);
            }
            Err(e) => self.show_toast(ctx, format!("Couldn't delete {}: {e}", req.name), false),
        }
    }

    // ------------------------------------------------------------------ sidebar

    fn sidebar(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        egui::Panel::bottom("scan_panel")
            .frame(Frame::new().inner_margin(Margin { left: 0, right: 0, top: 10, bottom: 0 }))
            .show_separator_line(false)
            .resizable(false)
            .show(ui, |ui| self.scan_panel(ui, acts));

        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::hover());
            if let Some(logo) = &self.logo {
                // The SVG has a 100px margin on a 1024px canvas; crop it so the logo fills the slot.
                let m = 100.0 / 1024.0;
                let uv = Rect::from_min_max(Pos2::new(m, m), Pos2::new(1.0 - m, 1.0 - m));
                ui.painter().image(logo.id(), r, uv, Color32::WHITE);
            }
            ui.vertical(|ui| {
                ui.add_space(1.0);
                ui.label(RichText::new("Imposter").size(18.0).strong().color(TEXT));
                ui.add_space(-6.0);
                ui.label(RichText::new("Storage & memory insight").size(11.5).color(DIM));
            });
        });
        ui.add_space(26.0);
        ui.label(RichText::new("STORAGE").size(10.5).color(FAINT));
        for (v, icon, label) in [
            (View::Overview, "📊", "Overview"),
            (View::Categories, "🗂", "Categories"),
            (View::Explorer, "🗺", "Space Map"),
            (View::Files, "📁", "Largest Files"),
        ] {
            if nav_button(ui, icon, label, self.view == v).clicked() {
                self.view = v;
            }
        }
        ui.add_space(14.0);
        ui.label(RichText::new("SYSTEM").size(10.5).color(FAINT));
        if nav_button(ui, "📈", "Memory (RAM)", self.view == View::Memory).clicked() {
            self.view = View::Memory;
        }
    }

    fn scan_panel(&mut self, ui: &mut Ui, acts: &mut Vec<Action>) {
        if let Some(d) = &self.disk {
            card().inner_margin(Margin::same(14)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.label(RichText::new("💽 Macintosh HD").size(12.5).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(format!("{} free", fmt_bytes(d.available))).size(11.5).color(DIM));
                    });
                });
                let frac = d.used() as f32 / d.total.max(1) as f32;
                bar(ui, frac, if frac > 0.9 { Risk::Critical.color() } else { ACCENT }, 6.0);
                ui.label(RichText::new(format!("{} of {} used", fmt_bytes(d.used()), fmt_bytes(d.total))).size(11.0).color(DIM));
            });
            ui.add_space(8.0);
        }
        card().inner_margin(Margin::same(14)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new("SCAN TARGET").size(10.5).color(FAINT));
            let scanning = self.scan.is_some();
            ui.add_enabled_ui(!scanning, |ui| {
                egui::ComboBox::from_id_salt("target")
                    .width(ui.available_width())
                    .selected_text(self.target.label())
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.target, Target::Home, Target::Home.label());
                        ui.selectable_value(&mut self.target, Target::Disk, Target::Disk.label())
                            .on_hover_text("Needs Full Disk Access for a complete result.");
                        if ui.selectable_label(matches!(self.target, Target::Custom(_)), "📂  Choose folder…").clicked() {
                            if let Some(p) = rfd::FileDialog::new().set_directory(scanner::home_dir()).pick_folder() {
                                self.target = Target::Custom(p);
                            }
                        }
                    });
            });
            ui.add_space(4.0);
            if let Some(h) = &self.scan {
                let p = &h.progress;
                ui.horizontal(|ui| {
                    ui.add(egui::Spinner::new().size(14.0).color(ACCENT2));
                    ui.label(RichText::new(format!("{} files", fmt_count(p.files.load(Relaxed)))).size(12.5).color(TEXT));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(RichText::new(fmt_bytes(p.bytes.load(Relaxed))).size(12.5).strong().color(ACCENT2));
                    });
                });
                if p.cancel.load(Relaxed) {
                    ui.label(RichText::new("Stopping…").size(11.5).color(DIM));
                } else if ui.add_sized([ui.available_width(), 32.0], egui::Button::new("Stop scan")).clicked() {
                    p.cancel.store(true, Relaxed);
                }
            } else {
                let label = if self.result.is_some() { "⟳  Rescan" } else { "⚡  Scan now" };
                if primary_button(ui, label).clicked() {
                    acts.push(Action::StartScan);
                }
            }
        });
    }

    // ------------------------------------------------------------------ dialogs

    fn confirm_dialog(&mut self, ctx: &egui::Context) {
        let Some(req) = &self.pending else { return };
        let mut cancel = false;
        let mut confirm = false;
        let modal = egui::Modal::new(Id::unique("confirm_delete"))
            .frame(card().inner_margin(Margin::same(24)).corner_radius(CornerRadius::same(18)))
            .show(ctx, |ui| {
                ui.set_width(460.0);
                let protected = req.risk == Risk::Critical;
                let title = if protected {
                    "This item is protected"
                } else if req.permanent {
                    "Delete permanently?"
                } else {
                    "Move to Trash?"
                };
                ui.label(RichText::new(title).size(20.0).strong().color(TEXT));
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&req.name).size(14.5).strong().color(TEXT));
                    ui.label(RichText::new(fmt_bytes(req.size)).size(14.5).color(ACCENT2));
                });
                ui.add(egui::Label::new(RichText::new(pretty_path(&req.path)).size(12.0).color(DIM)).truncate());
                ui.add_space(10.0);
                Frame::new()
                    .fill(req.risk.color().gamma_multiply(0.08))
                    .stroke(Stroke::new(1.0, req.risk.color().gamma_multiply(0.35)))
                    .corner_radius(CornerRadius::same(12))
                    .inner_margin(Margin::same(14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            badge(ui, req.risk.label(), req.risk.color());
                            ui.label(RichText::new("Deletion risk").size(12.0).color(DIM));
                        });
                        ui.label(RichText::new(req.risk.long()).size(13.0).color(TEXT));
                        if !req.note.is_empty() {
                            ui.add_space(4.0);
                            ui.label(RichText::new(format!("ℹ  {}", req.note)).size(12.5).color(DIM));
                        }
                    });
                ui.add_space(10.0);
                let footer = if protected {
                    "Imposter won't delete this. Use the owning app or macOS settings instead."
                } else if req.permanent {
                    "This cannot be undone."
                } else {
                    "You can restore it from the Trash until you empty it."
                };
                ui.label(RichText::new(footer).size(12.5).color(DIM));
                ui.add_space(14.0);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if !protected {
                        let danger = req.permanent || req.risk >= Risk::High;
                        let (label, fill) = if req.permanent {
                            ("Delete permanently", Risk::Critical.color())
                        } else if danger {
                            ("Move to Trash anyway", Risk::High.color())
                        } else {
                            ("Move to Trash", ACCENT)
                        };
                        let btn = egui::Button::new(RichText::new(label).strong().color(Color32::WHITE))
                            .fill(fill)
                            .corner_radius(CornerRadius::same(10))
                            .min_size(vec2(150.0, 36.0));
                        if ui.add(btn).clicked() {
                            confirm = true;
                        }
                    }
                    let cancel_btn = egui::Button::new(if protected { "Got it" } else { "Cancel" })
                        .corner_radius(CornerRadius::same(10))
                        .min_size(vec2(96.0, 36.0));
                    if ui.add(cancel_btn).clicked() {
                        cancel = true;
                    }
                });
            });
        if modal.should_close() {
            cancel = true;
        }
        if confirm {
            if let Some(req) = self.pending.take() {
                self.perform_delete(ctx, req);
            }
        } else if cancel {
            self.pending = None;
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context) {
        let Some((msg, ok, until)) = &self.toast else { return };
        let now = ctx.input(|i| i.time);
        if now > *until {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(250));
        let color = if *ok { Risk::Safe.color() } else { Risk::Critical.color() };
        egui::Area::new(Id::unique("toast")).order(Order::Foreground).anchor(Align2::RIGHT_BOTTOM, vec2(-24.0, -24.0)).show(ctx, |ui| {
            card().inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
                ui.set_max_width(420.0);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(if *ok { "✔" } else { "⚠" }).color(color).size(16.0));
                    ui.label(RichText::new(msg.as_str()).color(TEXT).size(13.0));
                });
            });
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        if std::mem::take(&mut self.autostart) {
            self.start_scan(&ctx);
        }
        self.poll(&ctx);
        self.ram.active.store(self.view == View::Memory, Relaxed);
        let mut acts = Vec::new();

        egui::Panel::left("sidebar")
            .exact_size(244.0)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::new().fill(PANEL).inner_margin(Margin { left: 16, right: 16, top: 42, bottom: 16 }))
            .show(ui, |ui| self.sidebar(ui, &mut acts));

        let ram = (self.view == View::Memory).then(|| self.ram.data.lock().unwrap().clone());
        egui::CentralPanel::default()
            .frame(Frame::new().fill(BG).inner_margin(Margin { left: 30, right: 30, top: 34, bottom: 20 }))
            .show(ui, |ui| {
                let res = self.result.as_ref();
                match self.view {
                    View::Overview => overview(ui, res, self.scan.as_ref(), self.disk.as_ref(), &mut acts),
                    View::Memory => memory_view(ui, ram.as_ref().unwrap()),
                    _ if res.is_none() => empty_state(ui, self.scan.as_ref(), &mut acts),
                    View::Categories => categories_view(ui, res.unwrap(), &mut self.st, &mut acts),
                    View::Explorer => explorer_view(ui, res.unwrap(), &self.st, &mut acts),
                    View::Files => files_view(ui, res.unwrap(), &mut self.st, &mut acts),
                }
            });

        self.handle(&ctx, acts);
        self.confirm_dialog(&ctx);
        self.toast_ui(&ctx);
        self.drive_screenshots(&ctx);
    }
}

impl App {
    fn drive_screenshots(&mut self, ctx: &egui::Context) {
        let Some((dir, step, frames)) = &mut self.shots else { return };
        if self.result.is_none() {
            return;
        }
        const STEPS: [(&str, View); 6] = [
            ("overview", View::Overview),
            ("categories", View::Categories),
            ("spacemap", View::Explorer),
            ("files", View::Files),
            ("memory", View::Memory),
            ("confirm", View::Categories),
        ];
        let Some(&(name, view)) = STEPS.get(*step) else {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        };
        self.view = view;
        *frames += 1;
        ctx.request_repaint();
        let wait = if view == View::Memory { 240 } else { 30 };
        if *frames == 2 && name == "confirm" && self.pending.is_none() {
            if let Some(it) = self.result.as_ref().and_then(|r| r.items.iter().find(|i| i.risk == Risk::Safe)) {
                self.pending = Some(DeleteRequest { path: it.path.clone(), name: it.name.clone(), size: it.size, risk: it.risk, note: it.note.into(), permanent: false });
            }
        }
        if *frames == wait {
            let path = dir.join(format!("{}-{name}.png", *step + 1));
            ctx.send_viewport_cmd(egui::ViewportCommand::Screenshot(egui::ScreenshotCallback::new(move |img| {
                let _ = save_png(&path, &img);
            })));
        }
        if *frames >= wait + 15 {
            *step += 1;
            *frames = 0;
        }
    }
}

fn save_png(path: &Path, img: &egui::ColorImage) -> std::io::Result<()> {
    let file = std::io::BufWriter::new(std::fs::File::create(path)?);
    let mut enc = png::Encoder::new(file, img.resolution()[0] as u32, img.resolution()[1] as u32);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    let mut w = enc.write_header().map_err(std::io::Error::other)?;
    let bytes: Vec<u8> = img.pixels().iter().flat_map(|c| c.to_array()).collect();
    w.write_image_data(&bytes).map_err(std::io::Error::other)
}

// ====================================================================== widgets

fn nav_button(ui: &mut Ui, icon: &str, label: &str, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(10), ACCENT.gamma_multiply(0.2));
        p.rect_filled(Rect::from_min_size(rect.min + vec2(0.0, 10.0), vec2(3.0, 18.0)), CornerRadius::same(2), ACCENT);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(10), CARD);
    }
    let c = if selected { TEXT } else { DIM };
    text_at(p, rect.left_center() + vec2(16.0, 0.0), Align2::LEFT_CENTER, icon, 15.0, c);
    text_at(p, rect.left_center() + vec2(44.0, 0.0), Align2::LEFT_CENTER, label, 14.0, c);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn primary_button(ui: &mut Ui, label: &str) -> egui::Response {
    let btn = egui::Button::new(RichText::new(label).strong().size(14.5).color(Color32::WHITE))
        .fill(ACCENT)
        .corner_radius(CornerRadius::same(10));
    ui.add_sized([ui.available_width(), 38.0], btn).on_hover_cursor(CursorIcon::PointingHand)
}

fn header(ui: &mut Ui, title: &str, subtitle: &str) {
    ui.label(RichText::new(title).size(26.0).strong().color(TEXT));
    ui.add_space(-4.0);
    ui.label(RichText::new(subtitle).size(13.0).color(DIM));
    ui.add_space(14.0);
}

fn icon_button(ui: &mut Ui, rect: Rect, icon: &str, tip: &str, color: Color32) -> bool {
    let resp = ui.interact(rect, ui.next_auto_id().with(icon).with(rect.min.x as i32).with(rect.min.y as i32), Sense::click());
    let p = ui.painter();
    if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(8), Color32::from_white_alpha(16));
    }
    text_at(p, rect.center(), Align2::CENTER_CENTER, icon, 14.0, if resp.hovered() { color } else { DIM });
    resp.on_hover_text(tip).on_hover_cursor(CursorIcon::PointingHand).clicked()
}

struct RowSpec<'a> {
    title: &'a str,
    subtitle: &'a str,
    size: u64,
    max: u64,
    color: Color32,
    risk: Risk,
    tooltip: &'a str,
    path: &'a Path,
    note: &'a str,
    deletable: bool,
    explorable: bool,
}

const ROW_H: f32 = 56.0;

fn item_row(ui: &mut Ui, spec: RowSpec<'_>, acts: &mut Vec<Action>) {
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), ROW_H - 6.0), Sense::hover());
    let hovered = ui.rect_contains_pointer(rect);
    let p = ui.painter().clone();
    p.rect_filled(rect, CornerRadius::same(12), if hovered { CARD_HI } else { CARD });
    p.circle_filled(Pos2::new(rect.left() + 18.0, rect.center().y), 5.0, spec.color);

    // Lay out from the right edge so the row adapts to narrow columns.
    let cy = rect.center().y;
    let btn = vec2(30.0, 30.0);
    let mut x = rect.right() - 8.0;
    if spec.deletable {
        x -= 32.0;
        let tip = if spec.risk == Risk::Critical { "Protected: explains why" } else { "Move to Trash…" };
        if icon_button(ui, Rect::from_min_size(Pos2::new(x, cy - 15.0), btn), "🗑", tip, spec.risk.color()) {
            acts.push(Action::Delete(DeleteRequest {
                path: spec.path.to_path_buf(),
                name: spec.title.to_string(),
                size: spec.size,
                risk: spec.risk,
                note: spec.note.to_string(),
                permanent: is_in_trash(spec.path),
            }));
        }
    }
    x -= 32.0;
    if icon_button(ui, Rect::from_min_size(Pos2::new(x, cy - 15.0), btn), "🔍", "Reveal in Finder", ACCENT2) {
        acts.push(Action::Reveal(spec.path.to_path_buf()));
    }
    if spec.explorable {
        x -= 32.0;
        if icon_button(ui, Rect::from_min_size(Pos2::new(x, cy - 15.0), btn), "🗺", "Show in Space Map", ACCENT) {
            acts.push(Action::ExplorePath(spec.path.to_path_buf()));
        }
    }
    x -= 10.0;
    let badge_w = p.layout_no_wrap(spec.risk.label().to_owned(), FontId::proportional(11.5), TEXT).size().x + 16.0;
    x -= 84.0_f32.max(badge_w);
    paint_badge(&p, Pos2::new(x, cy), spec.risk.label(), spec.risk.color());
    x -= 10.0;
    text_at(&p, Pos2::new(x, cy), Align2::RIGHT_CENTER, &fmt_bytes(spec.size), 14.0, TEXT);
    x -= 76.0;

    let text_left = rect.left() + 34.0;
    // Show the relative size bar only when there is room to spare for the text.
    if x - text_left > 340.0 {
        x -= 106.0;
        let bar_rect = Rect::from_min_size(Pos2::new(x, cy - 3.0), vec2(96.0, 6.0));
        paint_bar(&p, bar_rect, spec.size as f32 / spec.max.max(1) as f32, spec.color.gamma_multiply(0.9));
    }
    let text_w = x - text_left - 12.0;
    let g = elide(&p, spec.title, FontId::proportional(14.0), TEXT, text_w);
    p.galley(Pos2::new(text_left, rect.top() + 8.0), g, TEXT);
    let g = elide(&p, spec.subtitle, FontId::proportional(11.5), DIM, text_w);
    p.galley(Pos2::new(text_left, rect.top() + 28.0), g, DIM);
    if !spec.tooltip.is_empty() && hovered {
        resp.on_hover_text(spec.tooltip);
    }
    ui.add_space(0.0);
}

fn is_in_trash(path: &Path) -> bool {
    path.starts_with(scanner::home_dir().join(".Trash"))
}

fn effective_risk(res: &ScanResult, path: &Path, risk: Risk) -> Risk {
    res.node_at(path).map(|n| n.max_risk.max(risk)).unwrap_or(risk)
}

fn cat_row(ui: &mut Ui, ct: &CatTotal, total: u64, selected: bool) -> egui::Response {
    let info = ct.cat.info();
    let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::click());
    let p = ui.painter();
    if selected {
        p.rect_filled(rect, CornerRadius::same(12), info.color.gamma_multiply(0.14));
        p.rect_stroke(rect, CornerRadius::same(12), Stroke::new(1.0, info.color.gamma_multiply(0.45)), egui::StrokeKind::Inside);
    } else if resp.hovered() {
        p.rect_filled(rect, CornerRadius::same(12), CARD_HI);
    }
    let icon_rect = Rect::from_center_size(Pos2::new(rect.left() + 24.0, rect.center().y), vec2(32.0, 32.0));
    p.rect_filled(icon_rect, CornerRadius::same(9), info.color.gamma_multiply(0.2));
    text_at(p, icon_rect.center(), Align2::CENTER_CENTER, info.icon, 15.0, info.color);

    let left = rect.left() + 50.0;
    let size_txt = fmt_bytes(ct.bytes);
    let pct = ct.bytes as f64 / total.max(1) as f64 * 100.0;
    text_at(p, Pos2::new(rect.right() - 10.0, rect.top() + 16.0), Align2::RIGHT_CENTER, &size_txt, 13.5, TEXT);
    let g = elide(p, info.name, FontId::proportional(13.5), TEXT, rect.width() - 128.0);
    p.galley(Pos2::new(left, rect.top() + 7.0), g, TEXT);
    let bar_rect = Rect::from_min_max(Pos2::new(left, rect.top() + 32.0), Pos2::new(rect.right() - 60.0, rect.top() + 37.0));
    paint_bar(p, bar_rect, (pct / 100.0) as f32, info.color);
    text_at(p, Pos2::new(rect.right() - 10.0, rect.top() + 34.5), Align2::RIGHT_CENTER, &format!("{pct:.1}%"), 11.0, DIM);
    resp.on_hover_cursor(CursorIcon::PointingHand)
}

fn empty_state(ui: &mut Ui, scan: Option<&ScanHandle>, acts: &mut Vec<Action>) {
    ui.add_space(ui.available_height() * 0.18);
    ui.vertical_centered(|ui| {
        ui.set_max_width(520.0);
        if let Some(h) = scan {
            scanning_card(ui, h);
        } else {
            card().inner_margin(Margin::same(36)).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("🔭").size(44.0));
                    ui.add_space(6.0);
                    ui.label(RichText::new("Find out what's filling your Mac").size(22.0).strong().color(TEXT));
                    ui.label(
                        RichText::new(
                            "Imposter scans your files in parallel, sorts every byte into a category and tells you how risky it is to delete.",
                        )
                        .size(13.5)
                        .color(DIM),
                    );
                    ui.add_space(16.0);
                    ui.set_max_width(260.0);
                    if primary_button(ui, "⚡  Start scan").clicked() {
                        acts.push(Action::StartScan);
                    }
                });
            });
        }
    });
}

fn scanning_card(ui: &mut Ui, h: &ScanHandle) {
    let p = &h.progress;
    card().inner_margin(Margin::same(28)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().size(22.0).color(ACCENT2));
            ui.label(RichText::new(format!("Scanning {}", pretty_path(&h.root))).size(18.0).strong().color(TEXT));
        });
        ui.add_space(10.0);
        ui.columns(3, |c| {
            for (ui, (label, value)) in c.iter_mut().zip([
                ("Files", fmt_count(p.files.load(Relaxed))),
                ("Folders", fmt_count(p.dirs.load(Relaxed))),
                ("Size found", fmt_bytes(p.bytes.load(Relaxed))),
            ]) {
                ui.label(RichText::new(label).size(12.0).color(DIM));
                ui.label(RichText::new(value).size(22.0).strong().color(TEXT));
            }
        });
        ui.add_space(8.0);
        let cur = p.current.lock().map(|c| c.clone()).unwrap_or_default();
        ui.add(egui::Label::new(RichText::new(pretty_path(Path::new(&cur))).size(11.5).color(FAINT)).truncate());
        ui.label(RichText::new(format!("{:.1}s elapsed", h.started.elapsed().as_secs_f32())).size(11.5).color(FAINT));
    });
}

// ====================================================================== overview

fn overview(ui: &mut Ui, res: Option<&ScanResult>, scan: Option<&ScanHandle>, disk: Option<&DiskInfo>, acts: &mut Vec<Action>) {
    let Some(res) = res else {
        header(ui, "Overview", "Scan a location to see where your storage goes.");
        empty_state(ui, scan, acts);
        return;
    };
    let sub = format!(
        "{} · {} files · {} folders · scanned in {:.1}s{}",
        pretty_path(&res.root_path),
        fmt_count(res.files),
        fmt_count(res.dirs),
        res.elapsed.as_secs_f32(),
        if res.cancelled { " · stopped early (partial result)" } else { "" }
    );
    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        header(ui, "Overview", &sub);
        if let Some(h) = scan {
            scanning_card(ui, h);
            ui.add_space(12.0);
        }
        let rt = &res.risk_totals;
        ui.columns(4, |c| {
            match disk {
                Some(d) => stat_card(&mut c[0], "Disk used", &fmt_bytes(d.used()), &format!("of {} · {} free", fmt_bytes(d.total), fmt_bytes(d.available)), ACCENT),
                None => stat_card(&mut c[0], "Scanned", &fmt_bytes(res.total()), "", ACCENT),
            }
            stat_card(&mut c[1], "Safe to clean", &fmt_bytes(rt[0] + rt[1]), "caches, builds, logs, trash", Risk::Safe.color());
            stat_card(&mut c[2], "Review first", &fmt_bytes(rt[2]), "personal files, downloads, VMs, SDKs", Risk::Review.color());
            stat_card(&mut c[3], "Keep", &fmt_bytes(rt[3] + rt[4]), "app data & system files", Risk::Critical.color());
        });

        if res.errors > 0 {
            ui.add_space(4.0);
            Frame::new()
                .fill(Risk::Review.color().gamma_multiply(0.08))
                .stroke(Stroke::new(1.0, Risk::Review.color().gamma_multiply(0.3)))
                .corner_radius(CornerRadius::same(12))
                .inner_margin(Margin::symmetric(16, 10))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("⚠").color(Risk::Review.color()));
                        ui.label(
                            RichText::new(format!(
                                "{} folders could not be read. Give Imposter Full Disk Access for a complete picture.",
                                fmt_count(res.errors)
                            ))
                            .size(13.0)
                            .color(TEXT),
                        );
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Open Privacy Settings").clicked() {
                                acts.push(Action::OpenFullDiskAccess);
                            }
                        });
                    });
                });
        }
        ui.add_space(8.0);

        ui.columns(2, |c| {
            // ---- where your space goes
            card().show(&mut c[0], |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Where your space goes", &format!("{} scanned, split into categories", fmt_bytes(res.total())));
                let segs: Vec<(f32, Color32)> = res.cat_totals.iter().map(|c| (c.bytes as f32, c.cat.info().color)).collect();
                if let Some(i) = stacked_bar(ui, &segs, 14.0) {
                    let ct = &res.cat_totals[i];
                    egui::Tooltip::always_open(ui.ctx().clone(), ui.layer_id(), Id::unique("seg_tip"), egui::PopupAnchor::Pointer).show(|ui| {
                        ui.label(format!("{}: {}", ct.cat.info().name, fmt_bytes(ct.bytes)));
                    });
                }
                ui.add_space(8.0);
                for ct in &res.cat_totals {
                    if cat_row(ui, ct, res.total(), false).clicked() {
                        acts.push(Action::OpenCategory(ct.cat));
                    }
                }
            });

            // ---- risk + quick wins
            let ui = &mut c[1];
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Deletion risk", "How safe it is to remove what was found");
                let segs: Vec<(f32, Color32)> = Risk::ALL.iter().map(|r| (rt[r.idx()] as f32, r.color())).collect();
                stacked_bar(ui, &segs, 14.0);
                ui.add_space(10.0);
                for r in Risk::ALL {
                    ui.horizontal(|ui| {
                        ui.set_min_height(40.0);
                        let (br, _) = ui.allocate_exact_size(vec2(84.0, 22.0), Sense::hover());
                        paint_badge(ui.painter(), br.left_center(), r.label(), r.color());
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 80.0).max(60.0));
                            ui.label(RichText::new(r.long()).size(12.0).color(DIM));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(fmt_bytes(rt[r.idx()])).size(13.5).strong().color(TEXT));
                        });
                    });
                }
            });
            ui.add_space(8.0);
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Quick wins", "Biggest items you can delete without consequences");
                let wins: Vec<&Item> = res.items.iter().filter(|i| i.risk <= Risk::Low && !i.loose).take(7).collect();
                if wins.is_empty() {
                    ui.label(RichText::new("Nothing obvious to clean. Nice!").color(DIM));
                }
                let max = wins.first().map(|i| i.size).unwrap_or(1);
                for it in wins {
                    let sub = format!("{} · {}", it.cat.info().name, pretty_path(it.path.parent().unwrap_or(&it.path)));
                    item_row(
                        ui,
                        RowSpec {
                            title: &it.name,
                            subtitle: &sub,
                            size: it.size,
                            max,
                            color: it.cat.info().color,
                            risk: effective_risk(res, &it.path, it.risk),
                            tooltip: it.note,
                            path: &it.path,
                            note: it.note,
                            deletable: true,
                            explorable: false,
                        },
                        acts,
                    );
                }
            });
        });
    });
}

// ====================================================================== categories

fn categories_view(ui: &mut Ui, res: &ScanResult, st: &mut UiState, acts: &mut Vec<Action>) {
    header(ui, "Categories", "Every file sorted by what it is, with the risk of deleting it");
    egui::Panel::left("cat_list")
        .exact_size(300.0)
        .resizable(false)
        .show_separator_line(false)
        .frame(Frame::new().inner_margin(Margin { left: 0, right: 14, top: 0, bottom: 0 }))
        .show(ui, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                for ct in &res.cat_totals {
                    if cat_row(ui, ct, res.total(), st.selected_cat == Some(ct.cat)).clicked() {
                        st.selected_cat = Some(ct.cat);
                        st.item_filter.clear();
                    }
                }
            });
        });

    let cat = st.selected_cat.or_else(|| res.cat_totals.first().map(|c| c.cat));
    let Some(cat) = cat else { return };
    let info = cat.info();
    let total = res.cat_totals.iter().find(|c| c.cat == cat);
    let (bytes, files) = total.map(|t| (t.bytes, t.files)).unwrap_or((0, 0));

    card().show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(48.0, 48.0), Sense::hover());
            ui.painter().rect_filled(r, CornerRadius::same(12), info.color.gamma_multiply(0.2));
            text_at(ui.painter(), r.center(), Align2::CENTER_CENTER, info.icon, 22.0, info.color);
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new(info.name).size(20.0).strong().color(TEXT));
                    badge(ui, info.risk.label(), info.risk.color());
                });
                ui.label(
                    RichText::new(format!("{} · {} files · {:.1}% of scanned", fmt_bytes(bytes), fmt_count(files), bytes as f64 / res.total().max(1) as f64 * 100.0))
                        .size(12.5)
                        .color(DIM),
                );
            });
        });
        ui.add_space(6.0);
        ui.label(RichText::new(info.desc).size(13.0).color(TEXT));
        ui.add_space(4.0);
        Frame::new().fill(info.risk.color().gamma_multiply(0.07)).corner_radius(CornerRadius::same(10)).inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(RichText::new(format!("If you delete: {}", info.effect)).size(12.5).color(info.risk.color().gamma_multiply(1.0)));
        });
    });
    ui.add_space(10.0);

    let filter = st.item_filter.to_lowercase();
    let items: Vec<&Item> = res
        .items
        .iter()
        .filter(|i| i.cat == cat)
        .filter(|i| filter.is_empty() || i.path.to_string_lossy().to_lowercase().contains(&filter))
        .collect();
    let itemized: u64 = items.iter().map(|i| i.size).sum();

    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut st.item_filter).hint_text("🔎  Filter items…").desired_width(260.0));
        let note = if filter.is_empty() && bytes > itemized {
            format!("{} items · {} in smaller loose files", fmt_count(items.len() as u64), fmt_bytes(bytes - itemized))
        } else {
            format!("{} items", fmt_count(items.len() as u64))
        };
        ui.label(RichText::new(note).size(12.5).color(DIM));
    });
    ui.add_space(6.0);
    let max = items.first().map(|i| i.size).unwrap_or(1);
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, items.len(), |ui, range| {
        for it in &items[range] {
            let parent = pretty_path(it.path.parent().unwrap_or(&it.path));
            let sub = if it.is_dir { format!("{parent} · {} files", fmt_count(it.files)) } else { parent };
            item_row(
                ui,
                RowSpec {
                    title: &it.name,
                    subtitle: &sub,
                    size: it.size,
                    max,
                    color: info.color,
                    risk: if it.loose { it.risk } else { effective_risk(res, &it.path, it.risk) },
                    tooltip: it.note,
                    path: &it.path,
                    note: it.note,
                    deletable: !it.loose,
                    explorable: it.is_dir,
                },
                acts,
            );
        }
    });
}

// ====================================================================== explorer

struct Entry<'a> {
    name: &'a str,
    size: u64,
    color: Color32,
    risk: Risk,
    dir: Option<&'a DirNode>,
    rest: bool,
}

fn entries_of(node: &DirNode, limit: usize) -> Vec<Entry<'_>> {
    let mut v: Vec<Entry<'_>> = node
        .children
        .iter()
        .filter(|c| c.size > 0)
        .map(|c| Entry { name: &c.name, size: c.size, color: c.cat.map(|k| k.info().color).unwrap_or(SLATE), risk: c.max_risk, dir: Some(c), rest: false })
        .chain(node.big_files.iter().map(|f| Entry { name: &f.name, size: f.size, color: f.cat.info().color, risk: f.risk, dir: None, rest: false }))
        .collect();
    v.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    v.truncate(limit);
    let listed: u64 = v.iter().map(|e| e.size).sum();
    let rest = node.size.saturating_sub(listed);
    if rest > 0 && rest * 400 > node.size {
        v.push(Entry { name: "Smaller files", size: rest, color: REST, risk: node.risk.unwrap_or(Risk::Review), dir: None, rest: true });
    }
    v
}

fn explorer_view(ui: &mut Ui, res: &ScanResult, st: &UiState, acts: &mut Vec<Action>) {
    // Resolve the current node (stop at the deepest existing component).
    let mut node = &res.root;
    let mut depth = 0;
    for name in &st.explore {
        match node.children.iter().find(|c| *c.name == **name) {
            Some(c) => {
                node = c;
                depth += 1;
            }
            None => break,
        }
    }
    let mut cur_path = res.root_path.clone();
    for c in &st.explore[..depth] {
        cur_path.push(c);
    }

    header(ui, "Space Map", "Click a block to zoom in. Colours show the category; bigger blocks use more space.");
    ui.horizontal_wrapped(|ui| {
        if depth > 0 && ui.button("⬅  Up").clicked() {
            acts.push(Action::ExploreTo(depth - 1));
        }
        let root_label = pretty_path(&res.root_path);
        if ui.add(egui::Button::new(RichText::new(root_label).color(if depth == 0 { TEXT } else { DIM })).frame(false)).clicked() {
            acts.push(Action::ExploreTo(0));
        }
        for (i, c) in st.explore[..depth].iter().enumerate() {
            ui.label(RichText::new("›").color(FAINT));
            let last = i + 1 == depth;
            if ui.add(egui::Button::new(RichText::new(c.as_str()).color(if last { TEXT } else { DIM })).frame(false)).clicked() {
                acts.push(Action::ExploreTo(i + 1));
            }
        }
        ui.label(RichText::new(format!("  {} · {} files", fmt_bytes(node.size), fmt_count(node.files))).color(ACCENT2));
    });
    ui.add_space(6.0);

    let entries = entries_of(node, 160);
    let avail = ui.available_rect_before_wrap();
    let list_w = 340.0_f32.min(avail.width() * 0.42);
    let map_rect = Rect::from_min_max(avail.min, Pos2::new(avail.right() - list_w - 14.0, avail.bottom()));
    let list_rect = Rect::from_min_max(Pos2::new(map_rect.right() + 14.0, avail.top()), avail.max);
    ui.allocate_rect(avail, Sense::hover());

    draw_treemap(ui, map_rect, &entries, acts);

    ui.scope_builder(UiBuilder::new().max_rect(list_rect), |ui| {
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            for e in &entries {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 44.0), Sense::click());
                let hovered = resp.hovered();
                let p = ui.painter().clone();
                p.rect_filled(rect, CornerRadius::same(10), if hovered { CARD_HI } else { CARD });
                p.rect_filled(Rect::from_min_size(rect.min + vec2(10.0, 12.0), vec2(4.0, 20.0)), CornerRadius::same(2), e.color);
                let icon = if e.dir.is_some() { "📁" } else if e.rest { "⋯" } else { "📄" };
                text_at(&p, Pos2::new(rect.left() + 28.0, rect.center().y), Align2::CENTER_CENTER, icon, 13.0, DIM);
                let g = elide(&p, e.name, FontId::proportional(13.0), TEXT, rect.width() - 190.0);
                p.galley(Pos2::new(rect.left() + 44.0, rect.top() + 6.0), g, TEXT);
                let pct = e.size as f64 / node.size.max(1) as f64 * 100.0;
                text_at(&p, Pos2::new(rect.left() + 44.0, rect.top() + 31.0), Align2::LEFT_CENTER, &format!("{} · {pct:.1}%", fmt_bytes(e.size)), 11.5, DIM);
                if !e.rest {
                    paint_badge(&p, Pos2::new(rect.right() - 140.0, rect.center().y), e.risk.label(), e.risk.color());
                    let path = cur_path.join(e.name);
                    let cy = rect.center().y;
                    if icon_button(ui, Rect::from_center_size(Pos2::new(rect.right() - 20.0, cy), vec2(28.0, 28.0)), "🗑", "Move to Trash…", e.risk.color()) {
                        acts.push(Action::Delete(DeleteRequest {
                            name: e.name.to_string(),
                            size: e.size,
                            risk: e.risk,
                            note: e.dir.and_then(|d| d.cat).map(|c| c.info().effect).unwrap_or("").to_string(),
                            permanent: is_in_trash(&path),
                            path: path.clone(),
                        }));
                    }
                    if icon_button(ui, Rect::from_center_size(Pos2::new(rect.right() - 50.0, cy), vec2(28.0, 28.0)), "🔍", "Reveal in Finder", ACCENT2) {
                        acts.push(Action::Reveal(path));
                    }
                    if e.dir.is_some() && resp.clicked() {
                        acts.push(Action::ExploreInto(e.name.to_string()));
                    }
                }
                ui.add_space(-2.0);
            }
        });
    });
}

fn draw_treemap(ui: &mut Ui, rect: Rect, entries: &[Entry<'_>], acts: &mut Vec<Action>) {
    let resp = ui.interact(rect, Id::unique("treemap"), Sense::click());
    let p = ui.painter().with_clip_rect(rect);
    p.rect_filled(rect, CornerRadius::same(14), CARD);
    if entries.is_empty() {
        text_at(&p, rect.center(), Align2::CENTER_CENTER, "Empty folder", 14.0, DIM);
        return;
    }
    let vals: Vec<f64> = entries.iter().map(|e| e.size as f64).collect();
    let rects = treemap::squarify(&vals, rect.shrink(4.0));
    let hover = resp.hover_pos();
    let mut hovered: Option<usize> = None;

    for (i, (e, r)) in entries.iter().zip(&rects).enumerate() {
        let r = r.shrink(1.5);
        if r.width() < 1.0 || r.height() < 1.0 {
            continue;
        }
        let is_hover = hover.is_some_and(|h| r.contains(h));
        if is_hover {
            hovered = Some(i);
        }
        let fill = if is_hover { e.color } else { e.color.gamma_multiply(0.72) };
        p.rect_filled(r, CornerRadius::same(6), fill);

        let nested = e.dir.filter(|d| r.width() > 130.0 && r.height() > 80.0 && (!d.children.is_empty() || !d.big_files.is_empty()));
        if let Some(d) = nested {
            // header + preview of the next level
            let g = elide(&p, &format!("{}  ·  {}", e.name, fmt_bytes(e.size)), FontId::proportional(12.0), Color32::WHITE, r.width() - 12.0);
            p.galley(r.min + vec2(7.0, 4.0), g, Color32::WHITE);
            let inner = Rect::from_min_max(r.min + vec2(4.0, 22.0), r.max - vec2(4.0, 4.0));
            let sub = entries_of(d, 40);
            let sv: Vec<f64> = sub.iter().map(|s| s.size as f64).collect();
            for (s, sr) in sub.iter().zip(treemap::squarify(&sv, inner)) {
                let sr = sr.shrink(1.0);
                if sr.width() < 1.0 || sr.height() < 1.0 {
                    continue;
                }
                let base = if s.color == SLATE || s.color == REST { fill.gamma_multiply(0.6) } else { s.color.gamma_multiply(0.55) };
                p.rect_filled(sr, CornerRadius::same(3), base);
                p.rect_stroke(sr, CornerRadius::same(3), Stroke::new(1.0, Color32::from_black_alpha(70)), egui::StrokeKind::Inside);
                if sr.width() > 70.0 && sr.height() > 20.0 {
                    let g = elide(&p, s.name, FontId::proportional(10.5), Color32::from_white_alpha(210), sr.width() - 8.0);
                    p.galley(sr.min + vec2(4.0, 3.0), g, Color32::WHITE);
                }
            }
        } else if r.width() > 46.0 && r.height() > 20.0 {
            let g = elide(&p, e.name, FontId::proportional(12.0), Color32::WHITE, r.width() - 10.0);
            p.galley(r.min + vec2(6.0, 4.0), g, Color32::WHITE);
            if r.height() > 40.0 {
                let g = elide(&p, &fmt_bytes(e.size), FontId::proportional(11.0), Color32::from_white_alpha(190), r.width() - 10.0);
                p.galley(r.min + vec2(6.0, 21.0), g, Color32::WHITE);
            }
        }
        if is_hover {
            p.rect_stroke(r, CornerRadius::same(6), Stroke::new(2.0, Color32::WHITE), egui::StrokeKind::Inside);
        }
    }

    if let (Some(i), Some(pos)) = (hovered, hover) {
        let e = &entries[i];
        if e.dir.is_some() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let tip = ui.ctx().layer_painter(LayerId::new(Order::Tooltip, Id::unique("tm_tip")));
        let lines = [
            (e.name.to_string(), 13.5, TEXT),
            (
                format!(
                    "{} · {}",
                    fmt_bytes(e.size),
                    if e.rest { "many small files" } else if let Some(d) = e.dir { d.cat.map(|c| c.info().name).unwrap_or("Folder") } else { "File" }
                ),
                12.0,
                DIM,
            ),
            (format!("Risk: {}", e.risk.label()), 12.0, e.risk.color()),
        ];
        let galleys: Vec<_> = lines.iter().map(|(t, s, c)| tip.layout_no_wrap(t.clone(), FontId::proportional(*s), *c)).collect();
        let w = galleys.iter().map(|g| g.size().x).fold(0.0, f32::max) + 24.0;
        let h = galleys.iter().map(|g| g.size().y + 2.0).sum::<f32>() + 18.0;
        let screen = ui.ctx().content_rect();
        let mut origin = pos + vec2(16.0, 16.0);
        if origin.x + w > screen.right() {
            origin.x = pos.x - w - 10.0;
        }
        if origin.y + h > screen.bottom() {
            origin.y = pos.y - h - 10.0;
        }
        let tr = Rect::from_min_size(origin, vec2(w, h));
        tip.rect_filled(tr.translate(vec2(0.0, 4.0)), CornerRadius::same(10), Color32::from_black_alpha(90));
        tip.rect_filled(tr, CornerRadius::same(10), CARD_HI);
        tip.rect_stroke(tr, CornerRadius::same(10), Stroke::new(1.0, STROKE), egui::StrokeKind::Inside);
        let mut y = tr.top() + 9.0;
        for g in galleys {
            let gh = g.size().y;
            tip.galley(Pos2::new(tr.left() + 12.0, y), g, TEXT);
            y += gh + 2.0;
        }
        if resp.clicked() && e.dir.is_some() {
            acts.push(Action::ExploreInto(e.name.to_string()));
        }
    }
}

// ====================================================================== large files

fn files_view(ui: &mut Ui, res: &ScanResult, st: &mut UiState, acts: &mut Vec<Action>) {
    header(ui, "Largest Files", "The biggest individual files found, with their category and deletion risk");
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut st.file_filter).hint_text("🔎  Filter by name or path…").desired_width(280.0));
        ui.add_space(8.0);
        if ui.selectable_label(st.file_risk.is_none(), "All").clicked() {
            st.file_risk = None;
        }
        for r in Risk::ALL {
            let sel = st.file_risk == Some(r);
            if ui.selectable_label(sel, RichText::new(r.label()).color(if sel { TEXT } else { r.color() })).clicked() {
                st.file_risk = if sel { None } else { Some(r) };
            }
        }
    });
    ui.add_space(8.0);
    let filter = st.file_filter.to_lowercase();
    let files: Vec<_> = res
        .big_files
        .iter()
        .filter(|f| st.file_risk.is_none_or(|r| f.risk == r))
        .filter(|f| filter.is_empty() || f.path.to_string_lossy().to_lowercase().contains(&filter))
        .collect();
    let max = files.first().map(|f| f.size).unwrap_or(1);
    if files.is_empty() {
        ui.label(RichText::new("No files match.").color(DIM));
    }
    egui::ScrollArea::vertical().auto_shrink([false, false]).show_rows(ui, ROW_H, files.len(), |ui, range| {
        for f in &files[range] {
            let name = f.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let sub = format!("{} · {}", f.cat.info().name, pretty_path(f.path.parent().unwrap_or(&f.path)));
            let note = f.cat.info().effect;
            item_row(
                ui,
                RowSpec {
                    title: &name,
                    subtitle: &sub,
                    size: f.size,
                    max,
                    color: f.cat.info().color,
                    risk: f.risk,
                    tooltip: note,
                    path: &f.path,
                    note,
                    deletable: true,
                    explorable: false,
                },
                acts,
            );
        }
    });
}

// ====================================================================== memory

fn memory_view(ui: &mut Ui, m: &RamSnapshot) {
    header(ui, "Memory (RAM)", "Live view of how your unified memory is used, refreshed every 2 seconds");
    if !m.ready {
        ui.horizontal(|ui| {
            ui.add(egui::Spinner::new().color(ACCENT2));
            ui.label("Reading memory statistics…");
        });
        return;
    }
    let (pressure_label, pressure_color) = match m.pressure {
        4 => ("Critical", Risk::Critical.color()),
        2 => ("Warning", Risk::Review.color()),
        _ => ("Normal", Risk::Safe.color()),
    };
    let segments = [
        ("App memory", m.app, ACCENT, "Used by apps and their processes. Quitting apps frees it."),
        ("Wired", m.wired, Color32::from_rgb(251, 146, 60), "Locked by the macOS kernel and drivers. Can't be compressed or swapped."),
        ("Compressed", m.compressed, Color32::from_rgb(236, 72, 153), "Inactive memory macOS compressed to make room. Normal on Apple silicon."),
        ("Cached files", m.cached, ACCENT2, "Recently used files kept in RAM. Freed instantly when apps need it."),
        ("Free", m.free, Color32::from_rgb(71, 85, 105), "Not in use right now."),
    ];

    egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
        ui.columns(4, |c| {
            stat_card(&mut c[0], "Memory used", &fmt_bytes(m.used()), &format!("of {} installed", fmt_bytes(m.total)), ACCENT);
            stat_card(&mut c[1], "Memory pressure", pressure_label, "how hard macOS is working", pressure_color);
            stat_card(&mut c[2], "Cached files", &fmt_bytes(m.cached), "reclaimable instantly", ACCENT2);
            stat_card(&mut c[3], "Swap used", &fmt_bytes(m.swap_used), &format!("of {} swap file", fmt_bytes(m.swap_total)), Risk::High.color());
        });
        ui.add_space(4.0);

        ui.columns(2, |c| {
            card().show(&mut c[0], |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Where your memory goes", "Same breakdown as Activity Monitor");
                let segs: Vec<(f32, Color32)> = segments.iter().map(|s| (s.1 as f32, s.2)).collect();
                stacked_bar(ui, &segs, 16.0);
                ui.add_space(10.0);
                for (name, v, color, desc) in segments {
                    ui.horizontal(|ui| {
                        ui.set_min_height(42.0);
                        let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
                        ui.painter().circle_filled(r.center(), 5.0, color);
                        ui.vertical(|ui| {
                            ui.set_width((ui.available_width() - 90.0).max(60.0));
                            ui.label(RichText::new(name).size(13.5).strong().color(TEXT));
                            ui.label(RichText::new(desc).size(11.5).color(DIM));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(fmt_bytes(v)).size(13.5).strong().color(TEXT));
                        });
                    });
                }
            });

            let ui = &mut c[1];
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                section_title(ui, "Usage history", "Memory used over the last few minutes");
                sparkline(ui, &m.history, pressure_color);
            });
            ui.add_space(8.0);
            card().show(ui, |ui| {
                ui.set_width(ui.available_width());
                let (title, body) = match m.pressure {
                    4 => ("Your Mac needs more memory", "Memory pressure is critical. Quit the heaviest apps below. If it happens often, you need more RAM."),
                    2 => ("Memory is getting tight", "macOS is compressing and swapping. Closing large apps or browser tabs will help."),
                    _ if m.swap_used > m.total / 4 => ("Fine, but swapping a lot", "Pressure is normal, but a lot is in swap. Restarting heavy apps can help."),
                    _ => ("Your Mac has enough memory", "Pressure is normal. High 'used' memory is expected: macOS keeps RAM busy on purpose."),
                };
                ui.horizontal(|ui| {
                    badge(ui, pressure_label, pressure_color);
                    ui.label(RichText::new(title).size(15.0).strong().color(TEXT));
                });
                ui.label(RichText::new(body).size(12.5).color(DIM));
            });
        });
        ui.add_space(4.0);

        card().show(ui, |ui| {
            ui.set_width(ui.available_width());
            section_title(ui, "Top processes", "Resident memory per process. The badge shows whether it's safe to quit");
            let max = m.processes.first().map(|p| p.mem).unwrap_or(1);
            for pr in m.processes.iter().take(25) {
                let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
                let p = ui.painter();
                if resp.hovered() {
                    p.rect_filled(rect, CornerRadius::same(8), CARD_HI);
                }
                let cy = rect.center().y;
                let name_w = (rect.width() - 430.0).max(120.0);
                let g = elide(p, &pr.name, FontId::proportional(13.0), TEXT, name_w);
                p.galley(Pos2::new(rect.left() + 10.0, cy - g.size().y / 2.0), g, TEXT);
                let x0 = rect.right() - 410.0;
                text_at(p, Pos2::new(x0, cy), Align2::LEFT_CENTER, &format!("PID {}", pr.pid), 11.5, FAINT);
                paint_badge(p, Pos2::new(x0 + 80.0, cy), pr.kind.label(), pr.kind.risk().color());
                paint_bar(p, Rect::from_min_size(Pos2::new(x0 + 180.0, cy - 3.0), vec2(130.0, 6.0)), pr.mem as f32 / max as f32, ACCENT);
                text_at(p, Pos2::new(rect.right() - 10.0, cy), Align2::RIGHT_CENTER, &fmt_bytes(pr.mem), 13.0, TEXT);
                resp.on_hover_text(pr.kind.advice());
            }
        });
    });
}

fn sparkline(ui: &mut Ui, hist: &std::collections::VecDeque<f32>, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 120.0), Sense::hover());
    let p = ui.painter();
    p.rect_filled(rect, CornerRadius::same(10), BG);
    for f in [0.25, 0.5, 0.75] {
        let y = rect.bottom() - rect.height() * f;
        p.line_segment([Pos2::new(rect.left(), y), Pos2::new(rect.right(), y)], Stroke::new(1.0, Color32::from_white_alpha(8)));
    }
    if hist.len() < 2 {
        text_at(p, rect.center(), Align2::CENTER_CENTER, "Collecting samples…", 12.0, DIM);
        return;
    }
    let n = 90.max(hist.len());
    let step = rect.width() / (n - 1) as f32;
    let start = n - hist.len();
    let pts: Vec<Pos2> = hist
        .iter()
        .enumerate()
        .map(|(i, v)| Pos2::new(rect.left() + (start + i) as f32 * step, rect.bottom() - 6.0 - (rect.height() - 12.0) * v.clamp(0.0, 1.0)))
        .collect();
    // area fill as vertical strips
    for w in pts.windows(2) {
        let quad = vec![w[0], w[1], Pos2::new(w[1].x, rect.bottom()), Pos2::new(w[0].x, rect.bottom())];
        p.add(egui::Shape::convex_polygon(quad, color.gamma_multiply(0.12), Stroke::NONE));
    }
    p.add(egui::Shape::line(pts.clone(), Stroke::new(2.0, color)));
    if let Some(last) = pts.last() {
        p.circle_filled(*last, 3.5, color);
        text_at(p, *last + vec2(-6.0, -12.0), Align2::RIGHT_CENTER, &format!("{:.0}%", hist.back().unwrap() * 100.0), 11.5, TEXT);
    }
}
