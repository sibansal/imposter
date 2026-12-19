//! Live RAM statistics (Activity Monitor style) sampled on a background thread.

use crate::rules::Risk;
use std::collections::VecDeque;
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

#[derive(Clone)]
pub struct Proc {
    pub name: String,
    pub pid: u32,
    pub mem: u64,
    pub kind: ProcKind,
}

#[derive(Clone, Copy, PartialEq)]
pub enum ProcKind {
    App,
    Background,
    System,
}

impl ProcKind {
    pub fn label(self) -> &'static str {
        match self {
            ProcKind::App => "App",
            ProcKind::Background => "Background",
            ProcKind::System => "macOS",
        }
    }
    pub fn risk(self) -> Risk {
        match self {
            ProcKind::App => Risk::Safe,
            ProcKind::Background => Risk::Review,
            ProcKind::System => Risk::Critical,
        }
    }
    pub fn advice(self) -> &'static str {
        match self {
            ProcKind::App => "Regular app. Quitting it frees this memory (save your work first).",
            ProcKind::Background => "Helper or background agent. Usually restarts itself if quit.",
            ProcKind::System => "Part of macOS. Do not force quit.",
        }
    }
}

#[derive(Clone, Default)]
pub struct RamSnapshot {
    pub ready: bool,
    pub total: u64,
    pub app: u64,
    pub wired: u64,
    pub compressed: u64,
    pub cached: u64,
    pub free: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    /// 1 = normal, 2 = warning, 4 = critical
    pub pressure: u32,
    pub processes: Vec<Proc>,
    pub history: VecDeque<f32>,
}

impl RamSnapshot {
    pub fn used(&self) -> u64 {
        self.app + self.wired + self.compressed
    }
}

pub struct RamMonitor {
    pub data: Arc<Mutex<RamSnapshot>>,
    pub active: Arc<AtomicBool>,
}

impl RamMonitor {
    pub fn new(ctx: egui::Context) -> Self {
        let data = Arc::new(Mutex::new(RamSnapshot::default()));
        let active = Arc::new(AtomicBool::new(false));
        let (d, a) = (data.clone(), active.clone());
        std::thread::Builder::new()
            .name("ram-monitor".into())
            .spawn(move || {
                let Ok(mut sys) = System::new() else { return };
                let mut ticks = 0u32;
                loop {
                    // Keep a slow history even when hidden; sample fast when visible.
                    let visible = a.load(Relaxed);
                    if visible || ticks % 20 == 0 {
                        let prev_hist = d.lock().unwrap().history.clone();
                        let mut snap = sample(&mut sys, visible);
                        snap.history = prev_hist;
                        let frac = if snap.total > 0 { snap.used() as f32 / snap.total as f32 } else { 0.0 };
                        snap.history.push_back(frac);
                        while snap.history.len() > 90 {
                            snap.history.pop_front();
                        }
                        if !visible {
                            snap.processes = d.lock().unwrap().processes.clone();
                        }
                        *d.lock().unwrap() = snap;
                        if visible {
                            ctx.request_repaint();
                        }
                    }
                    ticks = ticks.wrapping_add(1);
                    std::thread::sleep(Duration::from_millis(if visible { 2000 } else { 100 }));
                }
            })
            .expect("spawn ram monitor");
        RamMonitor { data, active }
    }
}

fn sample(sys: &mut System, with_processes: bool) -> RamSnapshot {
    sys.refresh_memory();
    let total = sys.total_memory();
    let vm = vm_stat();
    let page = vm.page_size;
    let anon = vm.get("Anonymous pages");
    let purgeable = vm.get("Pages purgeable");
    let app = anon.saturating_sub(purgeable) * page;
    let wired = vm.get("Pages wired down") * page;
    let compressed = vm.get("Pages occupied by compressor") * page;
    let cached = (vm.get("File-backed pages") + purgeable) * page;
    let free = total.saturating_sub(app + wired + compressed + cached);

    let mut processes = Vec::new();
    if with_processes {
        sys.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing().with_memory().with_exe(UpdateKind::OnlyIfNotSet),
        );
        processes = sys
            .processes()
            .iter()
            .map(|(pid, p)| {
                let name = p.name().to_string_lossy().into_owned();
                let exe = p.exe().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
                Proc { kind: classify(&name, &exe), name, pid: pid.as_u32(), mem: p.memory() }
            })
            .filter(|p| p.mem > 0)
            .collect();
        processes.sort_unstable_by(|a, b| b.mem.cmp(&a.mem));
        processes.truncate(60);
    }

    RamSnapshot {
        ready: true,
        total,
        app,
        wired,
        compressed,
        cached,
        free,
        swap_total: sys.total_swap(),
        swap_used: sys.used_swap(),
        pressure: sysctl_u32("kern.memorystatus_vm_pressure_level").unwrap_or(1),
        processes,
        history: VecDeque::new(),
    }
}

fn classify(name: &str, exe: &str) -> ProcKind {
    if name == "kernel_task" || name == "launchd" || name == "WindowServer" {
        return ProcKind::System;
    }
    if exe.contains(".app/Contents/MacOS/") && !exe.contains("/Contents/Frameworks/") && !exe.contains("/Library/") {
        if exe.starts_with("/System/") {
            return ProcKind::System;
        }
        return ProcKind::App;
    }
    if exe.starts_with("/System/") || exe.starts_with("/usr/") || exe.starts_with("/sbin/") || exe.is_empty() {
        return ProcKind::System;
    }
    ProcKind::Background
}

struct VmStat {
    page_size: u64,
    values: Vec<(String, u64)>,
}

impl VmStat {
    fn get(&self, key: &str) -> u64 {
        self.values.iter().find(|(k, _)| k == key).map(|(_, v)| *v).unwrap_or(0)
    }
}

fn vm_stat() -> VmStat {
    let out = Command::new("/usr/bin/vm_stat").output().map(|o| String::from_utf8_lossy(&o.stdout).into_owned()).unwrap_or_default();
    let mut page_size = 16384;
    let mut values = Vec::new();
    for line in out.lines() {
        if let Some(i) = line.find("page size of ") {
            if let Some(n) = line[i + 13..].split_whitespace().next().and_then(|s| s.parse().ok()) {
                page_size = n;
            }
            continue;
        }
        if let Some((k, v)) = line.split_once(':') {
            if let Ok(n) = v.trim().trim_end_matches('.').parse::<u64>() {
                values.push((k.trim().trim_matches('"').to_string(), n));
            }
        }
    }
    VmStat { page_size, values }
}

fn sysctl_u32(name: &str) -> Option<u32> {
    let cname = std::ffi::CString::new(name).ok()?;
    let mut value: u32 = 0;
    let mut len = std::mem::size_of::<u32>();
    let rc = unsafe {
        libc::sysctlbyname(cname.as_ptr(), &mut value as *mut u32 as *mut libc::c_void, &mut len, std::ptr::null_mut(), 0)
    };
    (rc == 0).then_some(value)
}
