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
        }
    }

    pub fn scan(&mut self) -> Vec<ProcessInfo> {
        let now_ns = now_ns();
        let pids = list_pids();
        let mut procs = Vec::new();

        for pid in pids {
            if let Some(info) = read_process(pid, now_ns, &mut self.prev_pid_stat, &mut self.prev_pid_io) {
                procs.push(info);
            }
        }

        procs
    }

    pub fn categorize_and_group(&mut self, processes: &[ProcessInfo], allocations: &[crate::core::model::AppAllocation]) -> Vec<AppAggregate> {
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
            let entry = map.entry(proc.launch_identity.clone()).or_insert(AppAggregate {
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
            entry.total_disk_bps +=
                proc.disk_read_bytes_per_sec + proc.disk_write_bytes_per_sec;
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

    let stat = fs::read_to_string(format!("{}/stat", proc_root)).ok()?;
    let status = fs::read_to_string(format!("{}/status", proc_root)).ok()?;
    let cmdline = fs::read(format!("{}/cmdline", proc_root)).ok()?;

    // Parse /proc/<pid>/stat fields (space-separated; comm field may contain parens).
    let fields: Vec<&str> = stat.split_whitespace().collect();
    if fields.len() < 17 {
        return None;
    }
    // field 13 = utime, 14 = stime (clock ticks)
    let utime: u64 = fields[13].parse().unwrap_or(0);
    let stime: u64 = fields[14].parse().unwrap_or(0);

    let cmdline: Vec<String> = cmdline
        .split(|b| *b == 0)
        .filter(|s| !s.is_empty())
        .map(|s| String::from_utf8_lossy(s).to_string())
        .collect();
    let binary_path = cmdline.first().cloned().unwrap_or_default();
    let launch_identity = cmdline.join("\u{0001}");

    // RSS from /proc/<pid>/status (VmRSS in kB)
    let rss_kb = parse_status_kb(&status, "VmRss:").unwrap_or(0);

    // Disk I/O from /proc/<pid>/io
    let (read_bytes, write_bytes) =
        parse_io_bytes(&proc_root).unwrap_or((0, 0));

    // CPU percent (delta since last sample)
    let cpu_percent = cpu_delta(pid, utime, stime, now_ns, prev_stat);

    // Disk activity bytes/sec (delta since last sample)
    let disk_bps = io_delta(pid, read_bytes, write_bytes, now_ns, prev_io);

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
        disk_read_bytes_per_sec: disk_bps / 2,
        disk_write_bytes_per_sec: disk_bps / 2,
    })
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
) -> u64 {
    let sample = IoSample {
        read_bytes,
        write_bytes,
        timestamp_ns: now_ns,
    };
    if let Some(prev_sample) = prev.insert(pid, sample) {
        let bytes_delta = read_bytes
            .saturating_sub(prev_sample.read_bytes)
            .saturating_add(write_bytes.saturating_sub(prev_sample.write_bytes));
        let time_delta_ns = now_ns.saturating_sub(prev_sample.timestamp_ns);
        if time_delta_ns > 0 {
            (bytes_delta as f64 / (time_delta_ns as f64 / 1_000_000_000.0)) as u64
        } else {
            0
        }
    } else {
        0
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
        "firefox", "chrome", "chromium", "google-chrome", "brave", "edge",
        "nautilus", "dolphin", "thunar", "nemo", "gedit", "kate", "mousepad",
        "libreoffice", "writer", "calc", "impress", "evince", "okular",
        "vlc", "spotify", "discord", "telegram", "signal",
        "gnome-terminal", "konsole", "xfce4-terminal", "alacritty", "kitty",
        "code", "sublime_text", "atom",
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
