use crate::core::model::{AppAllocation, ProcessCategory, ProcessInfo};

/// Categorise a process using stored allocations first, then fall back to
/// the definition-based rules.
pub fn categorize(
    proc: &ProcessInfo,
    allocations: &[AppAllocation],
    os: &str,
) -> ProcessCategory {
    // 1. Stored allocation override (user or system).
    for alloc in allocations {
        if alloc.launch_identity == proc.launch_identity && alloc.os == os {
            return alloc.category;
        }
    }
    // 2. Fall back to definition-based rules.
    categorize_by_definition(proc)
}

/// Definition-based rules (from stories.md):
/// - User: started from a menu, has a GUI window.
/// - Background: installed process, systray icon possible, no open window.
///   System: installed with the OS, not optional from the user's point of view.
fn categorize_by_definition(proc: &ProcessInfo) -> ProcessCategory {
    if proc.has_gui_window {
        return ProcessCategory::User;
    }
    // Heuristics for system vs background when no GUI window.
    let path = proc.binary_path.to_lowercase();
    if path.starts_with("/usr/") || path.starts_with("/bin/") || path.starts_with("/sbin/") {
        // System binaries installed with the OS.
        return ProcessCategory::System;
    }
    if path.starts_with("/opt/") || path.starts_with("/home/") || path.starts_with("/usr/local/") {
        return ProcessCategory::Background;
    }
    ProcessCategory::System
}

/// Group a list of processes into app records keyed by launch_identity.
/// Multiple windows of the same app collapse into one record.
/// Independently launched profiles (e.g. Chrome --profile-directory) stay separate.
/// Uses stored allocations override, falling back to definition-based rules.
pub fn group_into_apps(
    processes: &[ProcessInfo],
    allocations: &[AppAllocation],
    os: &str,
) -> Vec<AppAggregate> {
    use std::collections::HashMap;
    let mut map: HashMap<String, AppAggregate> = HashMap::new();
    for proc in processes {
        let cat = categorize(proc, allocations, os);
        let entry = map.entry(proc.launch_identity.clone()).or_insert(AppAggregate {
            launch_identity: proc.launch_identity.clone(),
            binary_path: proc.binary_path.clone(),
            category: cat,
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
    apps.sort_by(|a, b| b.total_cpu.partial_cmp(&a.total_cpu).unwrap_or(std::cmp::Ordering::Equal));
    apps
}

#[derive(Debug, Clone)]
pub struct AppAggregate {
    pub launch_identity: String,
    pub binary_path: String,
    pub category: ProcessCategory,
    pub pids: Vec<i32>,
    pub total_cpu: f64,
    pub total_rss_kb: u64,
    pub total_disk_bps: u64,
    pub has_gui_window: bool,
}
