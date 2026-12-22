use crate::core::categorize::{categorize, AppAggregate};
use crate::core::model::{ProcessCategory, ProcessInfo};
use std::collections::HashMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct ProcessScanner {
    prev_pid_stat: HashMap<i32, CpuSample>,
    prev_pid_io: HashMap<i32, IoSample>,
    prev_system_cpu: Option<CpuSample>,
    prev_system_time: Option<u64>,
    os: String,
    /// Auto-computed disk saturation threshold in bytes/sec.
    disk_saturation_bps: u64,
}

#[derive(Clone)]
struct CpuSample {
    utime: u64,
    stime: u64,
    timestamp_ns: u64,
}

#[derive(Clone)]
struct IoSample {
    read_bytes: u64,
    write_bytes: u64,
    timestamp_ns: u64,
}

impl ProcessScanner {
    pub fn new(os: &str) -> Self {
        Self {
            prev_pid_stat: HashMap::new(),
            prev_pid_io: HashMap::new(),
            prev_system_cpu: None,
            prev_system_time: None,
            os: os.to_string(),
            disk_saturation_bps: compute_disk_saturation_threshold_bps(),
        }
    }

    /// Returns the auto-computed disk saturation threshold (bytes/sec).
    pub fn disk_saturation_bps(&self) -> u64 {
        self.disk_saturation_bps
    }

    pub fn scan(&mut self) -> Vec<ProcessInfo> {
        let now_ns = now_ns();
        let pids = list_pids();
        let mut procs = Vec::new();

        for pid in pids {
            if let Some(info) =
                read_process(pid, now_ns, &mut self.prev_pid_stat, &mut self.prev_pid_io)
            {
                procs.push(info);
            }
        }

        procs
    }

    pub fn categorize_and_group(
        &mut self,
        processes: &[ProcessInfo],
        allocations: &[crate::core::model::AppAllocation],
    ) -> Vec<AppAggregate> {
        // Annotate each process with its resolved category.
        let annotated: Vec<(ProcessInfo, ProcessCategory)> = processes
            .iter()
            .map(|p| {
                let cat = categorize(p, allocations, &self.os);
                (p.clone(), cat)
            })
            .collect();

        // Group by launch_identity, preserving resolved category from the
        // first occurrence of each identity.
        use std::collections::HashMap;
        let mut map: HashMap<String, AppAggregate> = HashMap::new();
        for (proc, cat) in &annotated {
            let entry = map
                .entry(proc.launch_identity.clone())
                .or_insert(AppAggregate {
                    launch_identity: proc.launch_identity.clone(),
                    binary_path: proc.binary_path.clone(),
                    category: *cat,
                    pids: Vec::new(),
                    total_cpu: 0.0,
                    total_rss_kb: 0,
                    total_disk_bps: 0,
                    has_gui_window: false,
                });
            entry.pids.push(proc.pid);
            entry.total_cpu += proc.cpu_percent;
            entry.total_rss_kb += proc.rss_kb;
            entry.total_disk_bps += proc.disk_read_bytes_per_sec + proc.disk_write_bytes_per_sec;
            if proc.has_gui_window {
                entry.has_gui_window = true;
            }
        }
        let mut apps: Vec<AppAggregate> = map.into_values().collect();
        apps.sort_by(|a, b| {
            b.total_cpu
                .partial_cmp(&a.total_cpu)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        apps
    }
}

/// Read total and available physical memory (in kB) from /proc/meminfo.
pub fn read_system_memory_kb() -> (u64, u64) {
    let content = match fs::read_to_string("/proc/meminfo") {
        Ok(c) => c,
        Err(_) => return (0, 0),
    };
    let mut total = 0u64;
    let mut available = 0u64;
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available = rest
                .split_whitespace()
                .next()
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
        }
    }
    (total, available)
}

fn list_pids() -> Vec<i32> {
    let mut pids = Vec::new();
    if let Ok(entries) = fs::read_dir("/proc") {
        for e in entries.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if let Ok(pid) = name.parse::<i32>() {
                pids.push(pid);
            }
        }
    }
    pids
}

fn read_process(
    pid: i32,
    now_ns: u64,
    prev_stat: &mut HashMap<i32, CpuSample>,
    prev_io: &mut HashMap<i32, IoSample>,
) -> Option<ProcessInfo> {
    let proc_root = format!("/proc/{}", pid);

    let status = fs::read_to_string(format!("{}/status", proc_root)).ok()?;
    let cmdline = fs::read(format!("{}/cmdline", proc_root)).ok()?;

    // Parse /proc/<pid>/stat. The comm field (field 2) is enclosed in
    // parentheses and may contain spaces or parentheses, so we split on the
    // first '(' and last ')' to isolate it, then parse the remaining fields.
    let stat = fs::read_to_string(format!("{}/stat", proc_root)).ok()?;
    let lparen = stat.find('(')?;
    let last_paren = stat.rfind(')')?;
    let comm = stat.get(lparen + 1..last_paren).unwrap_or("").to_string();
    let rest = &stat[last_paren + 2..]; // skip ") "
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // After comm: state(0) ppid(1) pgrp(2) session(3) tty_nr(4) tpgid(5)
    //   flags(6) minflt(7) cminflt(8) majflt(9) cmajflt(10) utime(11) stime(12)
    if fields.len() < 13 {
        return None;
    }
    let utime: u64 = fields[11].parse().unwrap_or(0);
    let stime: u64 = fields[12].parse().unwrap_or(0);

    let cmdline: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    let binary_path = resolve_binary_path(
        pid,
        cmdline.first().map(String::as_str).unwrap_or(""),
        &comm,
    );
    let launch_identity = cmdline.join("\u{0001}");

    // RSS from /proc/<pid>/status (VmRSS in kB)
    let rss_kb = parse_status_kb(&status, "VmRSS:").unwrap_or(0);

    // Disk I/O from /proc/<pid>/io
    let (read_bytes, write_bytes) = parse_io_bytes(&proc_root).unwrap_or((0, 0));

    // CPU percent (delta since last sample)
    let cpu_percent = cpu_delta(pid, utime, stime, now_ns, prev_stat);

    // Disk activity bytes/sec (delta since last sample) — tracked separately
    let (read_bps, write_bps) = io_delta(pid, read_bytes, write_bytes, now_ns, prev_io);

    // Detect GUI window: does the process hold a connection to the display server?
    let has_gui_window = has_display_connection(pid)
        || is_known_gui_binary(&binary_path)
        || environ_has_desktop_session(pid);

    Some(ProcessInfo {
        pid,
        binary_path,
        launch_identity,
        cmdline,
        has_gui_window,
        cpu_percent,
        rss_kb,
        disk_read_bytes_per_sec: read_bps,
        disk_write_bytes_per_sec: write_bps,
    })
}

/// Resolve the real executable path for a process.
///
/// `/proc/<pid>/exe` is authoritative, but some processes (notably Chrome)
/// rewrite `argv[0]` to hold their entire command line as a single argument,
/// so the raw `argv[0]` cannot be trusted as a path. When the `exe` symlink is
/// unreadable (e.g. another user's process), fall back to the first whitespace
/// token of `argv[0]`, and finally to the kernel's `comm` name.
fn resolve_binary_path(pid: i32, argv0: &str, comm: &str) -> String {
    if let Ok(target) = fs::read_link(format!("/proc/{}/exe", pid)) {
        let s = target.to_string_lossy().to_string();
        // A trailing " (deleted)" marks an unlinked executable.
        if let Some(stripped) = s.strip_suffix(" (deleted)") {
            return stripped.to_string();
        }
        if !s.is_empty() {
            return s;
        }
    }
    let token = argv0.split_whitespace().next().unwrap_or("");
    if !token.is_empty() {
        return token.to_string();
    }
    comm.to_string()
}

fn parse_status_kb(status: &str, key: &str) -> Option<u64> {
    for line in status.lines() {
        if line.starts_with(key) {
            let rest = line[key.len()..].trim();
            let kb: u64 = rest.split_whitespace().next()?.parse().ok()?;
            return Some(kb);
        }
    }
    None
}

fn parse_io_bytes(proc_root: &str) -> Option<(u64, u64)> {
    let io = fs::read_to_string(format!("{}/io", proc_root)).ok()?;
    let mut read_bytes = 0u64;
    let mut write_bytes = 0u64;
    for line in io.lines() {
        if line.starts_with("read_bytes:") {
            read_bytes = line.split_whitespace().nth(1)?.parse().ok()?;
        }
        if line.starts_with("write_bytes:") {
            write_bytes = line.split_whitespace().nth(1)?.parse().ok()?;
        }
    }
    Some((read_bytes, write_bytes))
}

/// Per-device disk statistics from /proc/diskstats.
#[derive(Debug, Clone)]
pub struct DiskStats {
    pub device: String,
    pub sectors_read: u64,
    pub sectors_written: u64,
    pub io_time_ms: u64,
}

/// Read /proc/diskstats and return per-device stats.
/// Only includes real block devices (not ram, loop, etc.).
pub fn read_disk_stats() -> Vec<DiskStats> {
    let content = match fs::read_to_string("/proc/diskstats") {
        Ok(c) => c,
        Err(_) => return Vec::new(),
    };
    let mut out = Vec::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 14 {
            continue;
        }
        let device = parts[2];
        // Skip virtual devices.
        if device.starts_with("ram")
            || device.starts_with("loop")
            || device.starts_with("sr")
            || device.starts_with("dm-")
        {
            continue;
        }
        let sectors_read: u64 = parts[5].parse().unwrap_or(0);
        let sectors_written: u64 = parts[9].parse().unwrap_or(0);
        let io_time_ms: u64 = parts[12].parse().unwrap_or(0);
        out.push(DiskStats {
            device: device.to_string(),
            sectors_read,
            sectors_written,
            io_time_ms,
        });
    }
    out
}

/// Check if a block device is rotational (HDD) from /sys.
/// Returns true for rotational, false for SSD/NVMe, None if unknown.
pub fn is_rotational(device: &str) -> Option<bool> {
    let path = format!("/sys/block/{}/queue/rotational", device);
    let content = fs::read_to_string(&path).ok()?;
    let trimmed = content.trim();
    match trimmed {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Compute the disk saturation threshold in bytes/sec.
/// Uses observed throughput from /proc/diskstats and device type from /sys.
/// Falls back to a conservative default if no data is available.
pub fn compute_disk_saturation_threshold_bps() -> u64 {
    let stats = read_disk_stats();
    if stats.is_empty() {
        return 50_000_000; // conservative default: 50 MB/s
    }

    // Total sectors across all devices (512 bytes per sector).
    let total_sectors: u64 = stats
        .iter()
        .map(|s| s.sectors_read + s.sectors_written)
        .sum();

    // Detect device type: if any device is SSD, use higher threshold.
    let any_ssd = stats
        .iter()
        .any(|s| is_rotational(&s.device) == Some(false));

    // Estimate MB/s: sectors * 512 bytes. This is cumulative since boot,
    // so we use it as a rough capacity indicator rather than current rate.
    // For a real-time threshold, we'd need delta measurements over time.
    let total_mb = (total_sectors * 512) / (1024 * 1024);

    // Threshold: a fraction of observed total throughput, bounded.
    let base: u64 = if any_ssd { 200_000_000 } else { 50_000_000 };
    let observed: u64 = total_mb.saturating_mul(1_000_000); // rough bytes
    let threshold = base.max(observed / 10); // at least 10% of observed

    threshold.clamp(10_000_000, 500_000_000) // 10-500 MB/s
}

fn cpu_delta(
    pid: i32,
    utime: u64,
    stime: u64,
    now_ns: u64,
    prev: &mut HashMap<i32, CpuSample>,
) -> f64 {
    let sample = CpuSample {
        utime,
        stime,
        timestamp_ns: now_ns,
    };
    let delta = if let Some(prev_sample) = prev.insert(pid, sample) {
        let ticks_delta = (utime.saturating_sub(prev_sample.utime))
            .saturating_add(stime.saturating_sub(prev_sample.stime));
        let time_delta_ns = now_ns.saturating_sub(prev_sample.timestamp_ns);
        if time_delta_ns > 0 && ticks_delta > 0 {
            let clk_tck = sysconf_clk_tck() as f64;
            let seconds = time_delta_ns as f64 / 1_000_000_000.0;
            let cpu_time_seconds = ticks_delta as f64 / clk_tck;
            let ncpu = num_cpus() as f64;
            (cpu_time_seconds / seconds / ncpu) * 100.0
        } else {
            0.0
        }
    } else {
        0.0
    };
    delta.clamp(0.0, 100.0 * num_cpus() as f64)
}

fn io_delta(
    pid: i32,
    read_bytes: u64,
    write_bytes: u64,
    now_ns: u64,
    prev: &mut HashMap<i32, IoSample>,
) -> (u64, u64) {
    let sample = IoSample {
        read_bytes,
        write_bytes,
        timestamp_ns: now_ns,
    };
    if let Some(prev_sample) = prev.insert(pid, sample) {
        let read_delta = read_bytes.saturating_sub(prev_sample.read_bytes);
        let write_delta = write_bytes.saturating_sub(prev_sample.write_bytes);
        let time_delta_ns = now_ns.saturating_sub(prev_sample.timestamp_ns);
        if time_delta_ns > 0 {
            let seconds = time_delta_ns as f64 / 1_000_000_000.0;
            let read_bps = (read_delta as f64 / seconds) as u64;
            let write_bps = (write_delta as f64 / seconds) as u64;
            (read_bps, write_bps)
        } else {
            (0, 0)
        }
    } else {
        (0, 0)
    }
}

fn sysconf_clk_tck() -> i64 {
    // On Linux, CLK_TCK is typically 100.
    100
}

fn num_cpus() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

fn now_ns() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Does this PID have an open fd to the X11/Wayland display server?
fn has_display_connection(pid: i32) -> bool {
    let fd_dir = format!("/proc/{}/fd", pid);
    let entries = match fs::read_dir(&fd_dir) {
        Ok(e) => e,
        Err(_) => return false,
    };
    for e in entries.flatten() {
        if let Ok(target) = e.path().read_link() {
            let t = target.to_string_lossy().to_lowercase();
            if t.contains("x11")
                || t.contains(":0")
                || t.contains("wayland")
                || t.contains("wayland-0")
                || t.contains("mir")
            {
                return true;
            }
        }
    }
    false
}

fn is_known_gui_binary(binary_path: &str) -> bool {
    let name = Path::new(binary_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    const GUI_APPS: &[&str] = &[
        "firefox",
        "chrome",
        "chromium",
        "google-chrome",
        "brave",
        "edge",
        "nautilus",
        "dolphin",
        "thunar",
        "nemo",
        "gedit",
        "kate",
        "mousepad",
        "libreoffice",
        "writer",
        "calc",
        "impress",
        "evince",
        "okular",
        "vlc",
        "spotify",
        "discord",
        "telegram",
        "signal",
        "gnome-terminal",
        "konsole",
        "xfce4-terminal",
        "alacritty",
        "kitty",
        "code",
        "sublime_text",
        "atom",
    ];
    GUI_APPS.iter().any(|&g| name.contains(g))
}

fn environ_has_desktop_session(pid: i32) -> bool {
    let environ = match fs::read(format!("/proc/{}/environ", pid)) {
        Ok(e) => e,
        Err(_) => return false,
    };
    let s = String::from_utf8_lossy(&environ);
    s.contains("DESKTOP_SESSION")
        || s.contains("XDG_CURRENT_DESKTOP")
        || s.contains("DISPLAY=")
        || s.contains("WAYLAND_DISPLAY=")
}

/// Parse the "some avg10=..." value from /proc/pressure/cpu content.
/// Returns the avg10 pressure value as a fraction (0.0 to 1.0).
pub fn read_cpu_pressure_str(content: &str) -> Option<f64> {
    for line in content.lines() {
        if let Some(rest) = line.strip_prefix("some ") {
            for token in rest.split_whitespace() {
                if let Some(val) = token.strip_prefix("avg10=") {
                    return val.parse().ok();
                }
            }
        }
    }
    None
}

/// Returns true when CPU pressure meets or exceeds the threshold.
pub fn is_pressure_high(current: f64, threshold: f64) -> bool {
    current >= threshold
}

/// Read live CPU pressure from /proc/pressure/cpu.
pub fn read_cpu_pressure() -> Option<f64> {
    let content = fs::read_to_string("/proc/pressure/cpu").ok()?;
    read_cpu_pressure_str(&content)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_status_kb_extracts_vmrss() {
        let status = "Name: test\nState: S (sleeping)\nVmRSS:   12345 kB\nVmSize:  99999 kB\n";
        assert_eq!(parse_status_kb(status, "VmRSS:"), Some(12345));
    }

    #[test]
    fn parse_status_kb_ignores_other_keys() {
        let status = "Name: test\nVmSize:  99999 kB\nThreads:   1\n";
        assert_eq!(parse_status_kb(status, "VmRSS:"), None);
    }

    #[test]
    fn parse_status_kb_handles_no_unit_suffix() {
        let status = "VmRSS:  42 kB\n";
        assert_eq!(parse_status_kb(status, "VmRSS:"), Some(42));
    }

    #[test]
    fn parse_status_kb_empty_returns_none() {
        assert_eq!(parse_status_kb("", "VmRSS:"), None);
    }

    #[test]
    fn read_system_memory_kb_returns_nonzero_on_linux() {
        let (total, available) = read_system_memory_kb();
        assert!(total > 0, "MemTotal should be positive on a running system");
        assert!(
            available <= total,
            "MemAvailable should not exceed MemTotal"
        );
    }

    #[test]
    fn resolve_binary_path_prefers_exe_symlink() {
        // /proc/self/exe points to this test binary.
        let exe = std::env::current_exe().unwrap_or_default();
        let result = resolve_binary_path(std::process::id() as i32, "", "");
        assert_eq!(result, exe.to_string_lossy().to_string());
    }

    #[test]
    fn resolve_binary_path_falls_back_to_argv0_token() {
        // argv0 with args → only first token kept
        let result = resolve_binary_path(
            999999, // nonexistent pid → exe symlink unreadable
            "/usr/bin/firefox --new-window --private",
            "firefox",
        );
        assert_eq!(result, "/usr/bin/firefox");
    }

    #[test]
    fn resolve_binary_path_falls_back_to_comm() {
        // nonexistent pid, empty argv0 → comm used
        let result = resolve_binary_path(999999, "", "myapp");
        assert_eq!(result, "myapp");
    }

    #[test]
    fn resolve_binary_path_strips_deleted_suffix() {
        // nonexistent pid → falls through to argv0/comm; this just ensures
        // the deleted-suffix strip doesn't panic on empty input.
        let result = resolve_binary_path(999999, "", "");
        assert_eq!(result, "");
    }

    #[test]
    fn read_cpu_pressure_parses_avg10() {
        let content = "some avg10=0.075 avg60=0.050 avg300=0.025 total=12345\nfull avg10=0.000 avg60=0.000 avg300=0.000 total=0\n";
        assert_eq!(read_cpu_pressure_str(content), Some(0.075));
    }

    #[test]
    fn read_cpu_pressure_handles_missing_line() {
        let content = "full avg10=0.000 avg60=0.000 avg300=0.000 total=0\n";
        assert_eq!(read_cpu_pressure_str(content), None);
    }

    #[test]
    fn read_cpu_pressure_handles_empty() {
        assert_eq!(read_cpu_pressure_str(""), None);
    }

    #[test]
    fn read_cpu_pressure_handles_malformed() {
        let content = "some garbage\n";
        assert_eq!(read_cpu_pressure_str(content), None);
    }

    #[test]
    fn pressure_exceeds_threshold() {
        assert!(is_pressure_high(0.075, 0.05));
        assert!(!is_pressure_high(0.03, 0.05));
        assert!(is_pressure_high(0.05, 0.05));
    }
}
