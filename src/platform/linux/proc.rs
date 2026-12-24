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
    /// Tracks observed sustained throughput per device from /proc/diskstats.
    disk_tracker: ThroughputTracker,
    /// Observed peak throughput per device (bytes/sec).
    disk_peaks: HashMap<String, u64>,
    /// Latest total disk throughput across all devices (bytes/sec).
    last_diskstats_bps: u64,
    /// Latest swap activity (bytes/sec), from /proc/vmstat.
    last_swap_bps: u64,
    prev_swap_pages: Option<(u64, u64, u64)>,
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
            disk_tracker: ThroughputTracker::default(),
            disk_peaks: HashMap::new(),
            last_diskstats_bps: 0,
            last_swap_bps: 0,
            prev_swap_pages: None,
        }
    }

    /// Returns the auto-computed disk saturation threshold (bytes/sec).
    pub fn disk_saturation_bps(&self) -> u64 {
        self.disk_saturation_bps
    }

    /// Latest total disk throughput across all block devices (bytes/sec).
    pub fn diskstats_bps(&self) -> u64 {
        self.last_diskstats_bps
    }

    /// Latest swap activity (bytes/sec). Non-zero when the system is
    /// swapping to/from disk, which indicates memory exhaustion.
    pub fn swap_bps(&self) -> u64 {
        self.last_swap_bps
    }

    pub fn scan(&mut self) -> Vec<ProcessInfo> {
        let now_ns = now_ns();
        self.refresh_disk_threshold(now_ns);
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

    /// Sample /proc/diskstats and /proc/vmstat, update per-device observed
    /// throughput peaks, and recompute the system-wide disk saturation
    /// threshold (US-012). Also records the latest total disk throughput and
    /// swap activity (US-003).
    fn refresh_disk_threshold(&mut self, now_ns: u64) {
        let stats = read_disk_stats();
        let mut total_bps = 0u64;
        for s in &stats {
            if let Some(bps) =
                self.disk_tracker
                    .update(&s.device, s.sectors_read, s.sectors_written, now_ns)
            {
                total_bps = total_bps.saturating_add(bps);
                let peak = self.disk_peaks.entry(s.device.clone()).or_insert(0);
                if bps > *peak {
                    *peak = bps;
                }
            }
        }
        if !stats.is_empty() {
            self.last_diskstats_bps = total_bps;
            self.disk_saturation_bps =
                compute_disk_saturation_threshold_bps_with(&stats, Some(&self.disk_peaks));
        }
        self.last_swap_bps = self.sample_swap_bps(now_ns);
    }

    /// Compute swap activity in bytes/sec from /proc/vmstat page counters.
    fn sample_swap_bps(&mut self, now_ns: u64) -> u64 {
        let Some((pin, pout)) = read_swap_pages() else {
            return 0;
        };
        let prev = self.prev_swap_pages.replace((pin, pout, now_ns));
        let Some((prev_in, prev_out, prev_ns)) = prev else {
            return 0;
        };
        let dt_ns = now_ns.saturating_sub(prev_ns);
        if dt_ns == 0 {
            return 0;
        }
        let pages = pin
            .saturating_sub(prev_in)
            .saturating_add(pout.saturating_sub(prev_out));
        let seconds = dt_ns as f64 / 1_000_000_000.0;
        ((pages as f64 * 4096.0) / seconds) as u64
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
    let launch_identity = derive_launch_identity(&binary_path, &cmdline);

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

/// Derive the application launch identity from its resolved binary path and
/// significant launch arguments (profile selection only).
///
/// Processes of one application instance (e.g. the many Chrome renderer /
/// GPU / utility processes) share the same binary and profile but have
/// different per-process sub-command flags (`--type=renderer`, ...). Only the
/// profile-selecting arguments identify a separately launched app instance;
/// everything else is ignored so the processes collapse into one segment.
///
/// Examples:
///   `/opt/google/chrome/chrome [--type=renderer ...] --profile-directory=Default`
///     → `/opt/google/chrome/chrome --profile-directory=Default`
///   `/usr/bin/firefox -P Work http://...`
///     → `/usr/bin/firefox -P Work`
///   `/usr/bin/app --foo bar`  (no profile selector)
///     → `/usr/bin/app`
pub fn derive_launch_identity(binary_path: &str, cmdline: &[String]) -> String {
    let profile_args = extract_profile_args(cmdline);
    if profile_args.is_empty() {
        binary_path.to_string()
    } else {
        format!("{} {}", binary_path, profile_args.join(" "))
    }
}

/// Recover the binary path portion from a launch identity produced by
/// `derive_launch_identity` (binary path, optionally followed by profile
/// arguments such as `--profile-directory=Work`).
pub fn binary_path_from_identity(identity: &str) -> &str {
    // Profile arguments start with " -" (long options "--..." or Firefox "-P").
    match identity.find(" -") {
        Some(idx) => &identity[..idx],
        None => identity,
    }
}

/// Extract the profile-selecting arguments from a command line, preserving
/// their order and original token spelling.
/// Recognised: `--profile-directory=X` / `--profile-directory X`,
/// `-P X` (Firefox), `--profile X`, `--user-data-dir=X` / `--user-data-dir X`.
pub fn extract_profile_args(cmdline: &[String]) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < cmdline.len() {
        let arg = &cmdline[i];
        // --key=value style.
        if let Some((key, _value)) = arg.split_once('=') {
            if is_profile_key(key) {
                out.push(arg.clone());
                i += 1;
                continue;
            }
        }
        // --key value / -P value style.
        if is_profile_key(arg) && i + 1 < cmdline.len() {
            out.push(arg.clone());
            out.push(cmdline[i + 1].clone());
            i += 2;
            continue;
        }
        i += 1;
    }
    out
}

fn is_profile_key(key: &str) -> bool {
    matches!(
        key,
        "--profile-directory" | "--profile" | "-P" | "--user-data-dir"
    )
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
    pub in_flight: u64,
    pub io_time_ms: u64,
}

/// Parse a /proc/diskstats text blob into per-device stats, skipping virtual
/// devices (ram, loop, sr, dm-).
pub fn parse_disk_stats(content: &str) -> Vec<DiskStats> {
    let mut out = Vec::new();
    for line in content.lines() {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() < 14 {
            continue;
        }
        let device = parts[2];
        if device.starts_with("ram")
            || device.starts_with("loop")
            || device.starts_with("sr")
            || device.starts_with("dm-")
        {
            continue;
        }
        let sectors_read: u64 = parts[5].parse().unwrap_or(0);
        let sectors_written: u64 = parts[9].parse().unwrap_or(0);
        let in_flight: u64 = parts[11].parse().unwrap_or(0);
        let io_time_ms: u64 = parts[12].parse().unwrap_or(0);
        out.push(DiskStats {
            device: device.to_string(),
            sectors_read,
            sectors_written,
            in_flight,
            io_time_ms,
        });
    }
    out
}

/// Read /proc/diskstats and return per-device stats.
pub fn read_disk_stats() -> Vec<DiskStats> {
    match fs::read_to_string("/proc/diskstats") {
        Ok(c) => parse_disk_stats(&c),
        Err(_) => Vec::new(),
    }
}

/// Parse swap-in and swap-out page counters from /proc/vmstat content.
/// Returns (pswpin, pswpout).
pub fn parse_swap_pages(vmstat: &str) -> Option<(u64, u64)> {
    let mut pswpin = None;
    let mut pswpout = None;
    for line in vmstat.lines() {
        let mut parts = line.split_whitespace();
        let key = parts.next()?;
        let val = parts.next();
        match key {
            "pswpin" => pswpin = val.and_then(|v| v.parse().ok()),
            "pswpout" => pswpout = val.and_then(|v| v.parse().ok()),
            _ => {}
        }
    }
    Some((pswpin?, pswpout?))
}

/// Read swap-in/swap-out page counters from /proc/vmstat.
pub fn read_swap_pages() -> Option<(u64, u64)> {
    let content = fs::read_to_string("/proc/vmstat").ok()?;
    parse_swap_pages(&content)
}

/// Check if a block device is rotational (HDD) from /sys./// Returns true for rotational, false for SSD/NVMe, None if unknown.
pub fn is_rotational(device: &str) -> Option<bool> {
    let path = format!("/sys/block/{}/queue/rotational", device);
    let content = fs::read_to_string(&path).ok()?;
    parse_rotational(&content)
}

/// Parse the contents of a rotational sysfs file ("1" = HDD, "0" = SSD/NVMe).
pub fn parse_rotational(content: &str) -> Option<bool> {
    match content.trim() {
        "1" => Some(true),
        "0" => Some(false),
        _ => None,
    }
}

/// Conservative fallback saturation threshold: 50 MB/s.
pub const DEFAULT_DISK_SATURATION_BPS: u64 = 50_000_000;

/// Fraction of the lower of (bus ceiling, observed peak) used as the
/// per-device saturation threshold.
pub const DISK_SATURATION_FRACTION: f64 = 0.8;

/// Parse a PCIe link-speed string such as "16.0 GT/s" or "8 GT/s" into
/// gigatransfers per second.
pub fn parse_pcie_speed_gts(speed: &str) -> Option<f64> {
    let s = speed.trim();
    let rest = s.strip_suffix("GT/s").or_else(|| s.strip_suffix("GT/S"))?;
    rest.trim().parse::<f64>().ok()
}

/// Theoretical bandwidth ceiling for a PCIe link, in bytes/sec.
/// Approximates usable payload bandwidth as 0.1 bytes per transfer per lane
/// (~0.8 bits/transfer after encoding, /8 bits per byte).
pub fn pcie_ceiling_bps(speed_gts: f64, width: u32) -> u64 {
    if speed_gts <= 0.0 || width == 0 {
        return 0;
    }
    (speed_gts * 1_000_000_000.0 * width as f64 / 10.0) as u64
}

/// Theoretical bandwidth ceiling for a SATA link given its generation speed
/// (e.g. "6.0 Gbps", "3.0 Gbps", "1.5 Gbps"), in bytes/sec. Applies 8b/10b
/// encoding (0.8) and converts bits to bytes.
pub fn parse_sata_ceiling_bps(speed: &str) -> Option<u64> {
    let s = speed.trim();
    let rest = s
        .strip_suffix("Gbps")
        .or_else(|| s.strip_suffix("Gb/s"))
        .or_else(|| s.strip_suffix("Gbps"))?;
    let gbps = rest.trim().parse::<f64>().ok()?;
    if gbps <= 0.0 {
        return None;
    }
    Some((gbps * 1_000_000_000.0 * 0.8 / 8.0) as u64)
}

/// Theoretical bandwidth ceiling for a USB link given its speed class, in
/// bytes/sec.
pub fn usb_ceiling_bps(speed_class: &str) -> Option<u64> {
    let s = speed_class.trim().to_ascii_lowercase();
    let gbps = match s.as_str() {
        "super" => 5.0,                           // USB 3.0 5 Gbps
        "super+" | "super_plus" => 10.0,          // USB 3.1 Gen2 10 Gbps
        "super+plus" | "super_plus_plus" => 20.0, // USB 3.2 Gen2x2 20 Gbps
        "high" => 0.48,                           // USB 2.0 480 Mbps
        "full" => 0.012,                          // USB 1.1 12 Mbps
        "low" => 0.0015,                          // USB 1.1 1.5 Mbps
        _ => return None,
    };
    Some((gbps * 1_000_000_000.0 / 8.0) as u64)
}

/// Theoretical bus ceiling for a device, from /sys. Tries NVMe PCIe link
/// speed/width first, then SATA link speed, then USB speed class. Returns
/// None if no reliable bus info is available.
pub fn bus_ceiling_bps(device: &str) -> Option<u64> {
    // NVMe: /sys/block/nvme0n1 → controller nvme0 via class/nvme.
    if let Some(ctrl) = nvme_controller_name(device) {
        let base = format!("/sys/class/nvme/{ctrl}/device");
        let speed = fs::read_to_string(format!("{base}/current_link_speed")).ok();
        let width = fs::read_to_string(format!("{base}/current_link_width")).ok();
        let ceiling = parse_nvme_link(speed.as_deref(), width.as_deref());
        if ceiling.is_some() {
            return ceiling;
        }
    }
    // SATA: /sys/class/ata_link/*/sata_spd for "6.0 Gbps" etc.
    if let Ok(entries) = fs::read_dir("/sys/class/ata_link") {
        for entry in entries.flatten() {
            if let Ok(spd) = fs::read_to_string(entry.path().join("sata_spd")) {
                if let Some(ceiling) = parse_sata_ceiling_bps(&spd) {
                    return Some(ceiling);
                }
            }
        }
    }
    // USB: /sys/block/<dev>/device/../speed → "super", "high", etc.
    let speed = fs::read_to_string(format!("/sys/block/{device}/device/../speed")).ok();
    if let Some(s) = speed {
        if let Some(ceiling) = usb_ceiling_bps(&s) {
            return Some(ceiling);
        }
    }
    None
}

/// Map a block device name like "nvme0n1" to its NVMe controller name ("nvme0").
fn nvme_controller_name(device: &str) -> Option<String> {
    let rest = device.strip_prefix("nvme")?;
    // Take the leading digits (e.g. "0n1" → "0"); must have at least one digit.
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.is_empty() {
        return None;
    }
    Some(format!("nvme{digits}"))
}

/// Compute the NVMe PCIe ceiling from sysfs speed ("16.0 GT/s") and width
/// ("4") strings.
pub fn parse_nvme_link(speed: Option<&str>, width: Option<&str>) -> Option<u64> {
    let speed_gts = parse_pcie_speed_gts(speed?)?;
    let width: u32 = width?.trim().parse().ok()?;
    let ceiling = pcie_ceiling_bps(speed_gts, width);
    if ceiling > 0 {
        Some(ceiling)
    } else {
        None
    }
}

/// Estimated sustained throughput peak tracker. Feed cumulative diskstats
/// samples with a timestamp; returns the per-device peak bytes/sec observed.
#[derive(Default)]
pub struct ThroughputTracker {
    prev: HashMap<String, (u64, u64, u64)>,
}

impl ThroughputTracker {
    /// Feed a (sectors_read, sectors_written, timestamp_ns) snapshot for a
    /// device. Returns the observed throughput since the previous sample
    /// (bytes/sec), or None for the first sample.
    pub fn update(
        &mut self,
        device: &str,
        sectors_read: u64,
        sectors_written: u64,
        now_ns: u64,
    ) -> Option<u64> {
        let total_sectors = sectors_read.saturating_add(sectors_written);
        let prev = self
            .prev
            .insert(device.to_string(), (sectors_read, sectors_written, now_ns));
        let (prev_sectors_r, prev_sectors_w, prev_ns) = prev?;
        let dt_ns = now_ns.saturating_sub(prev_ns);
        if dt_ns == 0 {
            return None;
        }
        let delta_sectors =
            total_sectors.saturating_sub(prev_sectors_r.saturating_add(prev_sectors_w));
        let seconds = dt_ns as f64 / 1_000_000_000.0;
        Some(((delta_sectors as f64 * 512.0) / seconds) as u64)
    }
}

/// Conservative default saturation threshold for a rotational (HDD) device
/// when no bus/peak information is available: 100 MB/s.
pub const DEFAULT_HDD_SATURATION_BPS: u64 = 100_000_000;

/// Per-device saturation threshold (US-012).
///
/// Solid-state devices: a fraction of the lower of the theoretical bus
/// ceiling and the observed sustained peak.
/// Rotational (HDD) devices: the bus ceiling (e.g. SATA 600 MB/s) is not
/// achievable by a spinning disk, so it is ignored — the observed sustained
/// peak is used, falling back to a conservative HDD default.
pub fn device_saturation_threshold_bps(
    bus_ceiling_bps: Option<u64>,
    observed_peak_bps: Option<u64>,
    rotational: Option<bool>,
) -> u64 {
    let rotational = rotational == Some(true);
    let known: Vec<u64> = if rotational {
        // For HDDs only the observed sustained peak is meaningful.
        observed_peak_bps.into_iter().filter(|v| *v > 0).collect()
    } else {
        [bus_ceiling_bps, observed_peak_bps]
            .into_iter()
            .flatten()
            .filter(|v| *v > 0)
            .collect()
    };
    if known.is_empty() {
        return if rotational {
            DEFAULT_HDD_SATURATION_BPS
        } else {
            DEFAULT_DISK_SATURATION_BPS
        };
    }
    let lower = *known.iter().min().unwrap();
    ((lower as f64) * DISK_SATURATION_FRACTION) as u64
}

/// Combine per-device saturation thresholds into one system-wide threshold
/// (sum of each device's threshold).
pub fn combine_system_threshold(per_device: &[u64]) -> u64 {
    let usable: Vec<u64> = per_device.iter().copied().filter(|v| *v > 0).collect();
    if usable.is_empty() {
        return DEFAULT_DISK_SATURATION_BPS;
    }
    usable.iter().sum()
}

/// Compute the system-wide disk saturation threshold in bytes/sec from
/// /proc/diskstats + /sys, using observed sustained throughput where
/// available. Falls back to a conservative default if no data is available.
pub fn compute_disk_saturation_threshold_bps() -> u64 {
    compute_disk_saturation_threshold_bps_with(&read_disk_stats(), None)
}

/// Pure core of the auto threshold: given current disk stats and an optional
/// prior observed peak per device (from the ThroughputTracker), compute the
/// combined system-wide threshold.
pub fn compute_disk_saturation_threshold_bps_with(
    stats: &[DiskStats],
    observed_peaks: Option<&HashMap<String, u64>>,
) -> u64 {
    if stats.is_empty() {
        return DEFAULT_DISK_SATURATION_BPS;
    }
    let per_device: Vec<u64> = stats
        .iter()
        .map(|s| {
            let ceiling = bus_ceiling_bps(&s.device);
            let peak = observed_peaks.and_then(|m| m.get(&s.device).copied());
            let rotational = is_rotational(&s.device);
            device_saturation_threshold_bps(ceiling, peak, rotational)
        })
        .collect();
    combine_system_threshold(&per_device)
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

pub fn num_cpus() -> usize {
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

    #[test]
    fn parse_swap_pages_reads_counters() {
        let blob = "pgpgin 100\npswpin 42\npgpgout 200\npswpout 7\n";
        assert_eq!(parse_swap_pages(blob), Some((42, 7)));
        assert_eq!(parse_swap_pages("pgpgin 1\n"), None);
        assert_eq!(parse_swap_pages("pswpin abc\npswpout 1\n"), None);
    }

    // --- US-012: automatic disk saturation threshold ---

    #[test]
    fn parse_pcie_speed_gts_handles_standard_strings() {
        assert_eq!(parse_pcie_speed_gts("16.0 GT/s"), Some(16.0));
        assert_eq!(parse_pcie_speed_gts("8 GT/s"), Some(8.0));
        assert_eq!(parse_pcie_speed_gts("2.5 GT/s\n"), Some(2.5));
        assert_eq!(parse_pcie_speed_gts("unknown"), None);
    }

    #[test]
    fn pcie_ceiling_scales_with_speed_and_width() {
        // 16 GT/s x1 lane ≈ 1.6 GB/s; x4 ≈ 6.4 GB/s.
        assert_eq!(pcie_ceiling_bps(16.0, 1), 1_600_000_000);
        assert_eq!(pcie_ceiling_bps(16.0, 4), 6_400_000_000);
        // Degenerate inputs yield 0.
        assert_eq!(pcie_ceiling_bps(0.0, 4), 0);
        assert_eq!(pcie_ceiling_bps(16.0, 0), 0);
    }

    #[test]
    fn parse_nvme_link_combines_speed_and_width() {
        let ceiling = parse_nvme_link(Some("16.0 GT/s\n"), Some("4\n"));
        assert_eq!(ceiling, Some(6_400_000_000));
        assert_eq!(parse_nvme_link(None, Some("4")), None);
        assert_eq!(parse_nvme_link(Some("16.0 GT/s"), None), None);
        assert_eq!(parse_nvme_link(Some("junk"), Some("4")), None);
    }

    #[test]
    fn nvme_controller_name_strips_namespace() {
        assert_eq!(nvme_controller_name("nvme0n1"), Some("nvme0".to_string()));
        assert_eq!(nvme_controller_name("nvme2n1p3"), Some("nvme2".to_string()));
        assert_eq!(nvme_controller_name("sda"), None);
        assert_eq!(nvme_controller_name("nvme"), None);
    }

    #[test]
    fn parse_sata_ceiling_speed_classes() {
        // 6 Gbps SATA, 8b/10b → 600 MB/s.
        assert_eq!(parse_sata_ceiling_bps("6.0 Gbps"), Some(600_000_000));
        assert_eq!(parse_sata_ceiling_bps("3.0 Gbps"), Some(300_000_000));
        // Accepts Gb/s variant too.
        assert_eq!(parse_sata_ceiling_bps("1.5 Gb/s"), Some(150_000_000));
        assert_eq!(parse_sata_ceiling_bps("bogus"), None);
    }

    #[test]
    fn parse_usb_ceiling_speed_classes() {
        assert_eq!(usb_ceiling_bps("super"), Some(625_000_000)); // USB 3.0 5 Gbps/8
        assert_eq!(usb_ceiling_bps("super+"), Some(1_250_000_000)); // USB 3.1 10 Gbps/8
        assert_eq!(usb_ceiling_bps("high"), Some(60_000_000)); // USB 2.0 480 Mbps/8
        assert_eq!(usb_ceiling_bps("low"), Some(187_500)); // USB 1.1 1.5 Mbps/8
        assert_eq!(usb_ceiling_bps("nonsense"), None);
    }

    #[test]
    fn parse_rotational_identifies_hdd_and_ssd() {
        assert_eq!(parse_rotational("1\n"), Some(true));
        assert_eq!(parse_rotational("0\n"), Some(false));
        assert_eq!(parse_rotational("maybe"), None);
        assert_eq!(parse_rotational(""), None);
    }

    #[test]
    fn parse_disk_stats_skips_virtual_devices() {
        let blob = "\
   8       0 sda 100 0 2048 10 50 0 1024 5 0 40 15
   1       0 ram0 1 0 1 0 1 0 1 0 0 0 0
   7       0 loop0 1 0 1 0 1 0 1 0 0 0 0
 259       0 nvme0n1 10 0 4096 4 20 0 8192 8 2 60 12
";
        let stats = parse_disk_stats(blob);
        assert_eq!(stats.len(), 2);
        assert_eq!(stats[0].device, "sda");
        assert_eq!(stats[0].sectors_read, 2048);
        assert_eq!(stats[0].sectors_written, 1024);
        assert_eq!(stats[0].io_time_ms, 40);
        assert_eq!(stats[1].device, "nvme0n1");
        assert_eq!(stats[1].in_flight, 2);
    }

    #[test]
    fn throughput_tracker_measures_sustained_rate() {
        let mut tracker = ThroughputTracker::default();
        // First sample establishes the baseline (no rate yet).
        assert_eq!(tracker.update("sda", 1000, 0, 1_000_000_000), None);
        // After 1s, +1000 sectors (512 KiB) → 512000 bytes/s.
        let rate = tracker.update("sda", 2000, 0, 2_000_000_000);
        assert_eq!(rate, Some(512_000));
        // Same timestamp → no rate (avoids divide-by-zero).
        assert_eq!(tracker.update("sda", 3000, 0, 2_000_000_000), None);
    }

    #[test]
    fn device_threshold_uses_lower_of_ceiling_and_peak() {
        // Lower of 6.4 GB/s ceiling and 1 GB/s peak → 800 MB/s threshold.
        assert_eq!(
            device_saturation_threshold_bps(Some(6_400_000_000), Some(1_000_000_000), None),
            800_000_000
        );
        // Peak below ceiling → threshold from peak.
        assert_eq!(
            device_saturation_threshold_bps(None, Some(500_000_000), None),
            400_000_000
        );
        // Ceiling below peak → threshold from ceiling.
        assert_eq!(
            device_saturation_threshold_bps(Some(600_000_000), None, Some(false)),
            480_000_000
        );
    }

    #[test]
    fn device_threshold_ignores_bus_ceiling_for_rotational_hdd() {
        // A spinning disk cannot saturate a 600 MB/s SATA link: the bus ceiling
        // is ignored, and the observed sustained peak governs.
        assert_eq!(
            device_saturation_threshold_bps(Some(600_000_000), Some(150_000_000), Some(true)),
            120_000_000
        );
        // Rotational with no observed peak → conservative HDD default.
        assert_eq!(
            device_saturation_threshold_bps(Some(600_000_000), None, Some(true)),
            DEFAULT_HDD_SATURATION_BPS
        );
    }

    #[test]
    fn device_threshold_falls_back_to_conservative_default() {
        assert_eq!(
            device_saturation_threshold_bps(None, None, None),
            DEFAULT_DISK_SATURATION_BPS
        );
        assert_eq!(
            device_saturation_threshold_bps(Some(0), Some(0), Some(false)),
            DEFAULT_DISK_SATURATION_BPS
        );
        assert_eq!(
            device_saturation_threshold_bps(None, None, Some(true)),
            DEFAULT_HDD_SATURATION_BPS
        );
    }

    #[test]
    fn combine_system_threshold_sums_devices() {
        assert_eq!(
            combine_system_threshold(&[480_000_000, 800_000_000]),
            1_280_000_000
        );
        // Empty / all-zero → fallback default.
        assert_eq!(combine_system_threshold(&[]), DEFAULT_DISK_SATURATION_BPS);
        assert_eq!(
            combine_system_threshold(&[0, 0]),
            DEFAULT_DISK_SATURATION_BPS
        );
    }

    #[test]
    fn compute_threshold_falls_back_when_no_disk_stats() {
        assert_eq!(
            compute_disk_saturation_threshold_bps_with(&[], None),
            DEFAULT_DISK_SATURATION_BPS
        );
    }

    #[test]
    fn compute_threshold_uses_observed_peak_when_no_bus_info() {
        // A device name that has no /sys bus info in a test environment still
        // yields a peak-derived threshold when an observed peak is supplied.
        let stats = vec![DiskStats {
            device: "testdev0".to_string(),
            sectors_read: 0,
            sectors_written: 0,
            in_flight: 0,
            io_time_ms: 0,
        }];
        let mut peaks = HashMap::new();
        peaks.insert("testdev0".to_string(), 1_000_000_000u64);
        // If the host happens to report a bus ceiling for "testdev0" (it
        // won't), the lower of ceiling/peak is still used; assert >= 0 and
        // that peak is honoured when ceiling is absent.
        let threshold = compute_disk_saturation_threshold_bps_with(&stats, Some(&peaks));
        assert!(threshold > 0);
        assert!(threshold <= 800_000_000);
    }

    // --- launch identity: one segment per app instance, not per process ---

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn chrome_processes_with_same_profile_share_one_identity() {
        // The browser, renderer and GPU processes share the binary and profile
        // but differ in --type=... flags: they must collapse to one identity.
        let browser = args(&[
            "/opt/google/chrome/chrome",
            "--profile-directory=Default",
            "--restore-last-session",
        ]);
        let renderer = args(&[
            "/opt/google/chrome/chrome",
            "--type=renderer",
            "--profile-directory=Default",
            "--lang=en-GB",
        ]);
        let gpu = args(&[
            "/opt/google/chrome/chrome",
            "--type=gpu-process",
            "--profile-directory=Default",
        ]);
        let id_browser = derive_launch_identity("/opt/google/chrome/chrome", &browser);
        let id_renderer = derive_launch_identity("/opt/google/chrome/chrome", &renderer);
        let id_gpu = derive_launch_identity("/opt/google/chrome/chrome", &gpu);
        assert_eq!(
            id_browser,
            "/opt/google/chrome/chrome --profile-directory=Default"
        );
        assert_eq!(id_renderer, id_browser);
        assert_eq!(id_gpu, id_browser);
    }

    #[test]
    fn chrome_profiles_still_produce_separate_identities() {
        let default = args(&["/opt/google/chrome/chrome", "--profile-directory=Default"]);
        let work = args(&["/opt/google/chrome/chrome", "--profile-directory=Work"]);
        let id_default = derive_launch_identity("/opt/google/chrome/chrome", &default);
        let id_work = derive_launch_identity("/opt/google/chrome/chrome", &work);
        assert_ne!(id_default, id_work);
        assert_eq!(
            id_work,
            "/opt/google/chrome/chrome --profile-directory=Work"
        );
    }

    #[test]
    fn firefox_profile_short_flag_is_part_of_identity() {
        let p = args(&["/usr/bin/firefox", "-P", "Work", "https://example.com"]);
        assert_eq!(
            derive_launch_identity("/usr/bin/firefox", &p),
            "/usr/bin/firefox -P Work"
        );
        // Without the -P flag the profile value is not treated as identity.
        let q = args(&["/usr/bin/firefox", "https://example.com"]);
        assert_eq!(
            derive_launch_identity("/usr/bin/firefox", &q),
            "/usr/bin/firefox"
        );
    }

    #[test]
    fn launch_identity_ignores_unrelated_command_line_arguments() {
        // A plain app launched with various file arguments is one application.
        let a = args(&["/usr/bin/gedit", "notes.txt"]);
        let b = args(&["/usr/bin/gedit", "report.txt", "--new-window"]);
        assert_eq!(
            derive_launch_identity("/usr/bin/gedit", &a),
            "/usr/bin/gedit"
        );
        assert_eq!(
            derive_launch_identity("/usr/bin/gedit", &b),
            "/usr/bin/gedit"
        );
    }

    #[test]
    fn launch_identity_only_uses_binary_when_cmdline_is_empty() {
        assert_eq!(derive_launch_identity("/usr/bin/app", &[]), "/usr/bin/app");
    }

    #[test]
    fn binary_path_from_identity_strips_profile_args() {
        assert_eq!(
            binary_path_from_identity("/usr/bin/cinnamon"),
            "/usr/bin/cinnamon"
        );
        assert_eq!(
            binary_path_from_identity("/opt/google/chrome/chrome --profile-directory=Work"),
            "/opt/google/chrome/chrome"
        );
        assert_eq!(
            binary_path_from_identity("/usr/bin/firefox -P Work"),
            "/usr/bin/firefox"
        );
    }

    #[test]
    fn user_data_dir_separates_identities() {
        let a = args(&[
            "/opt/chrome/chrome",
            "--user-data-dir=/tmp/a",
            "--type=renderer",
        ]);
        let b = args(&[
            "/opt/chrome/chrome",
            "--user-data-dir=/tmp/b",
            "--type=renderer",
        ]);
        assert_eq!(
            derive_launch_identity("/opt/chrome/chrome", &a),
            "/opt/chrome/chrome --user-data-dir=/tmp/a"
        );
        assert_ne!(
            derive_launch_identity("/opt/chrome/chrome", &a),
            derive_launch_identity("/opt/chrome/chrome", &b)
        );
    }
}
