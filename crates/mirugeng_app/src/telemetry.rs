//! Düşük maliyetli (0.45 sn aralıklı) canlı Linux CPU%, GPU%, RAM ve VRAM ölçümü.

use std::path::PathBuf;
use std::time::Instant;

pub struct SystemMonitor {
    pub cpu_pct: f32,
    pub gpu_pct: Option<u32>,
    pub ram_mb: f32,
    pub vram_mb: Option<f32>,
    prev_total: u64,
    prev_idle: u64,
    gpu_busy_path: Option<PathBuf>,
    vram_used_path: Option<PathBuf>,
    last_poll: Instant,
    initialized: bool,
}

impl SystemMonitor {
    pub fn new() -> Self {
        let mut gpu_busy_path = None;
        let mut vram_used_path = None;
        for card in 0..8 {
            let base = format!("/sys/class/drm/card{card}/device");
            let busy = PathBuf::from(format!("{base}/gpu_busy_percent"));
            if gpu_busy_path.is_none() && busy.exists() {
                gpu_busy_path = Some(busy);
            }
            let vram = PathBuf::from(format!("{base}/mem_info_vram_used"));
            if vram_used_path.is_none() && vram.exists() {
                vram_used_path = Some(vram);
            }
        }
        let (prev_total, prev_idle) = read_cpu_jiffies().unwrap_or((0, 0));
        Self {
            cpu_pct: 0.0,
            gpu_pct: None,
            ram_mb: read_ram_mb(),
            vram_mb: None,
            prev_total,
            prev_idle,
            gpu_busy_path,
            vram_used_path,
            last_poll: Instant::now(),
            initialized: false,
        }
    }

    pub fn poll(&mut self) {
        if self.initialized && self.last_poll.elapsed().as_secs_f32() < 0.45 {
            return;
        }
        self.last_poll = Instant::now();
        self.initialized = true;
        self.ram_mb = read_ram_mb();
        if let Some((total, idle)) = read_cpu_jiffies() {
            let dt = total.saturating_sub(self.prev_total);
            let di = idle.saturating_sub(self.prev_idle);
            if dt > 0 {
                let busy = dt.saturating_sub(di) as f32;
                self.cpu_pct = ((busy / dt as f32) * 100.0).clamp(0.0, 100.0);
            }
            self.prev_total = total;
            self.prev_idle = idle;
        }
        if let Some(ref p) = self.gpu_busy_path {
            if let Ok(s) = std::fs::read_to_string(p) {
                if let Ok(v) = s.trim().parse::<u32>() {
                    self.gpu_pct = Some(v.min(100));
                }
            }
        }
        if let Some(ref p) = self.vram_used_path {
            if let Ok(s) = std::fs::read_to_string(p) {
                if let Ok(bytes) = s.trim().parse::<u64>() {
                    self.vram_mb = Some(bytes as f32 / (1024.0 * 1024.0));
                }
            }
        }
    }
}

fn read_cpu_jiffies() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    let first = text.lines().next()?;
    let mut parts = first.split_whitespace();
    if parts.next()? != "cpu" {
        return None;
    }
    let vals: Vec<u64> = parts.filter_map(|s| s.parse::<u64>().ok()).collect();
    if vals.len() < 4 {
        return None;
    }
    let idle = vals[3].saturating_add(*vals.get(4).unwrap_or(&0));
    let total: u64 = vals.iter().copied().sum();
    Some((total, idle))
}

fn read_ram_mb() -> f32 {
    if let Ok(text) = std::fs::read_to_string("/proc/self/statm") {
        if let Some(pages) = text.split_whitespace().nth(1).and_then(|s| s.parse::<u64>().ok()) {
            return (pages as f32 * 4096.0) / (1024.0 * 1024.0);
        }
    }
    0.0
}
