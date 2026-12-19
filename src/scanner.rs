//! Parallel filesystem scanner. Builds a size tree for the space map and attributes
//! every byte to exactly one category / cleanup item.

use crate::rules::{self, Cat, ItemMode, Risk, Rule};
use rayon::prelude::*;
use std::collections::HashSet;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

/// Files at least this large are tracked individually (space map + largest files list).
pub const BIG_FILE: u64 = 1 << 20;
const MAX_BIG_FILES: usize = 3000;

pub struct DirNode {
    pub name: Box<str>,
    pub size: u64,
    pub files: u64,
    pub cat: Option<Cat>,
    pub risk: Option<Risk>,
    /// Highest deletion risk of anything inside this folder.
    pub max_risk: Risk,
    pub denied: bool,
    pub children: Vec<DirNode>,
    pub big_files: Vec<FileLeaf>,
}

pub struct FileLeaf {
    pub name: Box<str>,
    pub size: u64,
    pub cat: Cat,
    pub risk: Risk,
}

#[derive(Clone)]
pub struct FileRec {
    pub path: PathBuf,
    pub size: u64,
    pub cat: Cat,
    pub risk: Risk,
}

/// A cleanup candidate: a folder or file the user can act on.
#[derive(Clone)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub cat: Cat,
    pub risk: Risk,
    pub note: &'static str,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
    /// Aggregate of small loose files in a folder; not deletable as one unit.
    pub loose: bool,
}

pub struct CatTotal {
    pub cat: Cat,
    pub bytes: u64,
    pub files: u64,
}

pub struct ScanResult {
    pub root_path: PathBuf,
    pub root: DirNode,
    pub items: Vec<Item>,
    pub cat_totals: Vec<CatTotal>,
    pub risk_totals: [u64; 5],
    pub big_files: Vec<FileRec>,
    pub files: u64,
    pub dirs: u64,
    pub errors: u64,
    pub elapsed: Duration,
    pub cancelled: bool,
}

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub dirs: AtomicU64,
    pub bytes: AtomicU64,
    pub errors: AtomicU64,
    pub current: Mutex<String>,
    pub cancel: AtomicBool,
}

pub struct ScanHandle {
    pub progress: Arc<Progress>,
    pub rx: mpsc::Receiver<ScanResult>,
    pub root: PathBuf,
    pub started: Instant,
}

struct ItemAcc {
    path: PathBuf,
    cat: Cat,
    risk: Risk,
    note: &'static str,
    is_dir: bool,
    loose: bool,
    size: AtomicU64,
    files: AtomicU64,
}

impl ItemAcc {
    fn add(&self, size: u64) {
        self.size.fetch_add(size, Relaxed);
        self.files.fetch_add(1, Relaxed);
    }
}

#[derive(Clone)]
struct Ctx {
    cat: Option<Cat>,
    risk: Risk,
    note: &'static str,
    item: Option<Arc<ItemAcc>>,
    children_items: bool,
    sealed: bool,
}

impl Default for Ctx {
    fn default() -> Self {
        Ctx { cat: None, risk: Risk::Review, note: "", item: None, children_items: false, sealed: false }
    }
}

struct Shared {
    progress: Arc<Progress>,
    home: PathBuf,
    whole_disk: bool,
    root_dev: u64,
    items: Mutex<Vec<Arc<ItemAcc>>>,
    cat_bytes: Vec<AtomicU64>,
    cat_files: Vec<AtomicU64>,
    risk_bytes: [AtomicU64; 5],
    big: Mutex<Vec<FileRec>>,
    inodes: Mutex<HashSet<(u64, u64)>>,
}

impl Shared {
    fn new_item(&self, path: PathBuf, cat: Cat, risk: Risk, note: &'static str, is_dir: bool, loose: bool) -> Arc<ItemAcc> {
        let it = Arc::new(ItemAcc { path, cat, risk, note, is_dir, loose, size: AtomicU64::new(0), files: AtomicU64::new(0) });
        self.items.lock().unwrap().push(it.clone());
        it
    }

    fn ctx_from_rule(&self, path: &Path, rule: Rule) -> Ctx {
        match rule.mode {
            ItemMode::Itself => Ctx {
                cat: Some(rule.cat),
                risk: rule.risk,
                note: rule.note,
                item: Some(self.new_item(path.to_path_buf(), rule.cat, rule.risk, rule.note, true, false)),
                children_items: false,
                sealed: rule.sealed,
            },
            ItemMode::Children => Ctx {
                cat: Some(rule.cat),
                risk: rule.risk,
                note: rule.note,
                item: None,
                children_items: true,
                sealed: rule.sealed,
            },
        }
    }

    fn should_skip(&self, path: &Path) -> bool {
        if !self.whole_disk {
            return false;
        }
        matches!(
            path.to_str().unwrap_or(""),
            "/System/Volumes" | "/Volumes" | "/dev" | "/net" | "/home" | "/Network" | "/.vol" | "/.nofollow" | "/.resolve"
        )
    }
}

pub fn home_dir() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"))
}

pub fn start(root: PathBuf, whole_disk: bool, repaint: impl Fn() + Send + 'static) -> ScanHandle {
    let progress = Arc::new(Progress::default());
    let (tx, rx) = mpsc::channel();
    let p2 = progress.clone();
    let root2 = root.clone();
    std::thread::Builder::new()
        .name("scanner".into())
        .spawn(move || {
            let pool = rayon::ThreadPoolBuilder::new().stack_size(16 << 20).build().expect("thread pool");
            let res = pool.install(|| run(root2, whole_disk, p2));
            let _ = tx.send(res);
            repaint();
        })
        .expect("spawn scanner");
    ScanHandle { progress, rx, root, started: Instant::now() }
}

fn run(root: PathBuf, whole_disk: bool, progress: Arc<Progress>) -> ScanResult {
    let started = Instant::now();
    let home = home_dir();
    let root_dev = std::fs::symlink_metadata(&root).map(|m| m.dev()).unwrap_or(0);
    let sh = Shared {
        progress: progress.clone(),
        home,
        whole_disk,
        root_dev,
        items: Mutex::new(Vec::new()),
        cat_bytes: (0..Cat::COUNT).map(|_| AtomicU64::new(0)).collect(),
        cat_files: (0..Cat::COUNT).map(|_| AtomicU64::new(0)).collect(),
        risk_bytes: Default::default(),
        big: Mutex::new(Vec::new()),
        inodes: Mutex::new(HashSet::new()),
    };

    let name: Box<str> = root
        .file_name()
        .map(|n| n.to_string_lossy().into())
        .unwrap_or_else(|| root.to_string_lossy().into());
    let ctx = match rules::match_dir(&root, &name, &sh.home) {
        Some(rule) => sh.ctx_from_rule(&root, rule),
        None => Ctx::default(),
    };
    let tree = scan_dir(&root, name, &ctx, &sh);

    let mut items: Vec<Item> = sh
        .items
        .lock()
        .unwrap()
        .iter()
        .filter_map(|a| {
            let size = a.size.load(Relaxed);
            let files = a.files.load(Relaxed);
            if files == 0 {
                return None;
            }
            let base = a.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| a.path.display().to_string());
            let name = if a.loose { format!("Loose files in {base}") } else { base };
            Some(Item { path: a.path.clone(), name, cat: a.cat, risk: a.risk, note: a.note, size, files, is_dir: a.is_dir, loose: a.loose })
        })
        .collect();
    items.sort_unstable_by(|a, b| b.size.cmp(&a.size));

    let mut cat_totals: Vec<CatTotal> = Cat::ALL
        .iter()
        .map(|&cat| CatTotal { cat, bytes: sh.cat_bytes[cat.idx()].load(Relaxed), files: sh.cat_files[cat.idx()].load(Relaxed) })
        .filter(|c| c.files > 0)
        .collect();
    cat_totals.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes));

    let mut big_files = std::mem::take(&mut *sh.big.lock().unwrap());
    big_files.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    big_files.truncate(MAX_BIG_FILES);

    ScanResult {
        root_path: root,
        root: tree,
        items,
        cat_totals,
        risk_totals: std::array::from_fn(|i| sh.risk_bytes[i].load(Relaxed)),
        big_files,
        files: progress.files.load(Relaxed),
        dirs: progress.dirs.load(Relaxed),
        errors: progress.errors.load(Relaxed),
        elapsed: started.elapsed(),
        cancelled: progress.cancel.load(Relaxed),
    }
}

fn child_ctx(parent: &Ctx, path: &Path, name: &str, sh: &Shared) -> Ctx {
    if parent.sealed {
        return parent.clone();
    }
    if let Some(rule) = rules::match_dir(path, name, &sh.home) {
        // An .app bundle inside an already classified folder (a cache, app data...) keeps that
        // folder's category and risk: e.g. a browser downloaded into a cache is still a cache.
        let nested_app = rule.cat == Cat::Applications && parent.cat.is_some_and(|c| c != Cat::Applications);
        if !nested_app {
            return sh.ctx_from_rule(path, rule);
        }
        let mut ctx = parent.clone();
        ctx.sealed = true;
        if ctx.children_items {
            ctx.children_items = false;
            let cat = ctx.cat.unwrap_or(Cat::Other);
            ctx.item = Some(sh.new_item(path.to_path_buf(), cat, ctx.risk, ctx.note, true, false));
        }
        return ctx;
    }
    if parent.children_items {
        let cat = parent.cat.unwrap_or(Cat::Other);
        return Ctx {
            cat: Some(cat),
            risk: parent.risk,
            note: parent.note,
            item: Some(sh.new_item(path.to_path_buf(), cat, parent.risk, parent.note, true, false)),
            children_items: false,
            sealed: false,
        };
    }
    parent.clone()
}

fn scan_dir(path: &Path, name: Box<str>, ctx: &Ctx, sh: &Shared) -> DirNode {
    let mut node = DirNode {
        name,
        size: 0,
        files: 0,
        cat: ctx.cat,
        risk: ctx.cat.map(|_| ctx.risk),
        max_risk: ctx.cat.map(|_| ctx.risk).unwrap_or(Risk::Safe),
        denied: false,
        children: Vec::new(),
        big_files: Vec::new(),
    };
    let p = &sh.progress;
    if p.cancel.load(Relaxed) {
        return node;
    }
    if p.dirs.fetch_add(1, Relaxed) % 64 == 0 {
        if let Ok(mut c) = p.current.try_lock() {
            *c = path.display().to_string();
        }
    }
    let rd = match std::fs::read_dir(path) {
        Ok(rd) => rd,
        Err(_) => {
            p.errors.fetch_add(1, Relaxed);
            node.denied = true;
            return node;
        }
    };

    let mut subdirs: Vec<(PathBuf, Box<str>, Ctx)> = Vec::new();
    let mut loose: Option<Arc<ItemAcc>> = None;
    let mut recs = Vec::new();
    let (mut own_size, mut own_files) = (0u64, 0u64);

    for entry in rd.flatten() {
        let Ok(ft) = entry.file_type() else { continue };
        if ft.is_symlink() {
            continue;
        }
        let fname = entry.file_name();
        let fname = fname.to_string_lossy();
        if ft.is_dir() {
            let cpath = entry.path();
            if sh.should_skip(&cpath) {
                continue;
            }
            if !sh.whole_disk {
                match entry.metadata() {
                    Ok(md) if md.dev() != sh.root_dev => continue, // other volume mounted inside
                    Err(_) => continue,
                    _ => {}
                }
            }
            let cctx = child_ctx(ctx, &cpath, &fname, sh);
            subdirs.push((cpath, fname.into(), cctx));
        } else if ft.is_file() {
            let Ok(md) = entry.metadata() else { continue };
            // Allocated blocks = real disk usage (sparse / cloud-evicted files count as ~0).
            let mut size = md.blocks() * 512;
            if md.nlink() > 1 && !sh.inodes.lock().unwrap().insert((md.dev(), md.ino())) {
                size = 0; // hard link already counted
            }
            own_files += 1;
            own_size += size;

            let (cat, risk) = if let Some(item) = &ctx.item {
                item.add(size);
                (item.cat, item.risk)
            } else if ctx.children_items {
                let cat = ctx.cat.unwrap_or(Cat::Other);
                if size >= BIG_FILE {
                    sh.new_item(entry.path(), cat, ctx.risk, ctx.note, false, false).add(size);
                } else {
                    loose
                        .get_or_insert_with(|| sh.new_item(path.to_path_buf(), cat, ctx.risk, ctx.note, false, true))
                        .add(size);
                }
                (cat, ctx.risk)
            } else {
                let cat = rules::ext_cat(&fname);
                let info = cat.info();
                if size >= BIG_FILE {
                    sh.new_item(entry.path(), cat, info.risk, info.effect, false, false).add(size);
                }
                (cat, info.risk)
            };
            sh.cat_bytes[cat.idx()].fetch_add(size, Relaxed);
            sh.cat_files[cat.idx()].fetch_add(1, Relaxed);
            sh.risk_bytes[risk.idx()].fetch_add(size, Relaxed);

            if size >= BIG_FILE {
                node.big_files.push(FileLeaf { name: fname.as_ref().into(), size, cat, risk });
                recs.push(FileRec { path: entry.path(), size, cat, risk });
            }
        }
    }
    if !recs.is_empty() {
        sh.big.lock().unwrap().extend(recs);
    }
    p.files.fetch_add(own_files, Relaxed);
    p.bytes.fetch_add(own_size, Relaxed);

    node.children = subdirs.into_par_iter().map(|(cp, cn, cc)| scan_dir(&cp, cn, &cc, sh)).collect();
    node.size = own_size + node.children.iter().map(|c| c.size).sum::<u64>();
    node.files = own_files + node.children.iter().map(|c| c.files).sum::<u64>();
    node.children.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    node.big_files.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    if node.risk.is_none() && own_files > 0 {
        node.max_risk = node.max_risk.max(Risk::Review); // unclassified personal files
    }
    for r in node.children.iter().map(|c| c.max_risk).chain(node.big_files.iter().map(|f| f.risk)) {
        node.max_risk = node.max_risk.max(r);
    }
    node
}

impl ScanResult {
    pub fn total(&self) -> u64 {
        self.root.size
    }

    pub fn node_at(&self, path: &Path) -> Option<&DirNode> {
        let comps = self.rel_components(path)?;
        let mut node = &self.root;
        for c in &comps {
            node = node.children.iter().find(|n| *n.name == **c)?;
        }
        Some(node)
    }

    /// Path components of `path` relative to the scan root.
    pub fn rel_components(&self, path: &Path) -> Option<Vec<String>> {
        path.strip_prefix(&self.root_path)
            .ok()
            .map(|r| r.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect())
    }

    /// Update all views after `path` was deleted. Returns bytes freed.
    pub fn apply_removal(&mut self, path: &Path, known_size: u64) -> u64 {
        let freed = match self.rel_components(path) {
            Some(comps) if !comps.is_empty() => remove_node(&mut self.root, &comps, known_size).unwrap_or(known_size),
            _ => known_size,
        };

        let mut accounted = 0u64;
        let mut subs: Vec<(Cat, Risk, u64)> = Vec::new();
        self.items.retain(|it| {
            if it.path.starts_with(path) {
                accounted += it.size;
                subs.push((it.cat, it.risk, it.size));
                false
            } else {
                true
            }
        });
        let rest = freed.saturating_sub(accounted);
        if rest > 0 {
            let ancestor = self
                .items
                .iter_mut()
                .filter(|it| !it.loose && it.is_dir && path.starts_with(&it.path))
                .max_by_key(|it| it.path.as_os_str().len());
            if let Some(a) = ancestor {
                a.size = a.size.saturating_sub(rest);
                subs.push((a.cat, a.risk, rest));
            } else if let Some(f) = self.big_files.iter().find(|f| f.path == path) {
                subs.push((f.cat, f.risk, rest));
            }
        }
        for (cat, risk, size) in subs {
            if let Some(ct) = self.cat_totals.iter_mut().find(|c| c.cat == cat) {
                ct.bytes = ct.bytes.saturating_sub(size);
            }
            self.risk_totals[risk.idx()] = self.risk_totals[risk.idx()].saturating_sub(size);
        }
        self.cat_totals.retain(|c| c.bytes > 0);
        self.cat_totals.sort_unstable_by(|a, b| b.bytes.cmp(&a.bytes));
        self.big_files.retain(|f| !f.path.starts_with(path));
        self.items.sort_unstable_by(|a, b| b.size.cmp(&a.size));
        freed
    }
}

fn remove_node(node: &mut DirNode, comps: &[String], known: u64) -> Option<u64> {
    let (first, rest) = comps.split_first()?;
    if rest.is_empty() {
        if let Some(i) = node.children.iter().position(|c| *c.name == **first) {
            let c = node.children.remove(i);
            node.size = node.size.saturating_sub(c.size);
            node.files = node.files.saturating_sub(c.files);
            return Some(c.size);
        }
        let size = if let Some(i) = node.big_files.iter().position(|f| *f.name == **first) {
            node.big_files.remove(i).size
        } else {
            known
        };
        node.size = node.size.saturating_sub(size);
        node.files = node.files.saturating_sub(1);
        return Some(size);
    }
    let child = node.children.iter_mut().find(|c| *c.name == **first)?;
    let freed_files_before = child.files;
    let freed = remove_node(child, rest, known)?;
    let files_removed = freed_files_before - child.files;
    node.size = node.size.saturating_sub(freed);
    node.files = node.files.saturating_sub(files_removed);
    node.children.sort_unstable_by(|a, b| b.size.cmp(&a.size));
    Some(freed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn write(path: &Path, bytes: usize) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, vec![7u8; bytes]).unwrap();
    }

    #[test]
    fn classifies_and_updates_after_removal() {
        let root = std::env::temp_dir().join(format!("imposter-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        write(&root.join("proj/node_modules/a/index.js"), 50_000);
        write(&root.join("proj/node_modules/b/index.js"), 50_000);
        write(&root.join("proj/package.json"), 100);
        write(&root.join("movie.mp4"), 3 << 20);
        write(&root.join("notes.txt"), 2_000);

        let res = run(root.clone(), false, Arc::new(Progress::default()));
        let total = |r: &ScanResult, c: Cat| r.cat_totals.iter().find(|t| t.cat == c).map(|t| t.bytes).unwrap_or(0);

        let nm = res.items.iter().find(|i| i.path.ends_with("node_modules")).expect("node_modules item");
        assert_eq!(nm.cat, Cat::DevBuild);
        assert_eq!(nm.risk, Risk::Safe);
        assert_eq!(nm.files, 2);
        assert!(total(&res, Cat::Videos) >= 3 << 20);
        assert!(res.items.iter().any(|i| i.path.ends_with("movie.mp4") && i.cat == Cat::Videos));
        let cat_sum: u64 = res.cat_totals.iter().map(|c| c.bytes).sum();
        assert_eq!(cat_sum, res.total(), "every byte attributed exactly once");
        assert_eq!(res.risk_totals.iter().sum::<u64>(), res.total());

        let mut res = res;
        let before = res.total();
        let nm_path = root.join("proj/node_modules");
        let nm_size = res.node_at(&nm_path).unwrap().size;
        let freed = res.apply_removal(&nm_path, 0);
        assert_eq!(freed, nm_size);
        assert_eq!(res.total(), before - nm_size);
        assert_eq!(total(&res, Cat::DevBuild), 0);
        assert!(res.node_at(&nm_path).is_none());
        assert!(!res.items.iter().any(|i| i.path.starts_with(&nm_path)));

        let _ = fs::remove_dir_all(&root);
    }
}
