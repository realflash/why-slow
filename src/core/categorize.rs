use crate::core::model::{AppAllocation, ProcessCategory, ProcessInfo};

/// Find the stored allocation that a process belongs to, matching by
/// launch_identity or by binary (path or file name; US-010 says one app can
/// have many binaries — merged apps list the merged binaries here).
pub fn matching_allocation<'a>(
    proc: &ProcessInfo,
    allocations: &'a [AppAllocation],
    os: &str,
) -> Option<&'a AppAllocation> {
    let binary_name = binary_name_of(&proc.binary_path);
    allocations.iter().find(|alloc| {
        alloc.os == os
            && (alloc.launch_identity == proc.launch_identity
                || alloc.binaries.iter().any(|b| {
                    // Entries may be full binary paths (as pre-filled in the
                    // properties window) or bare binary names.
                    b == &proc.binary_path || b == binary_name
                }))
    })
}

/// Resolve the application identity a process belongs to: the launch_identity
/// of the allocation it matches (which, after a merge, is the target
/// application's identity), or the process's own launch_identity otherwise.
/// Processes of a merged application therefore share one segment.
pub fn resolve_app_identity(proc: &ProcessInfo, allocations: &[AppAllocation], os: &str) -> String {
    matching_allocation(proc, allocations, os)
        .map(|a| a.launch_identity.clone())
        .unwrap_or_else(|| proc.launch_identity.clone())
}

/// Categorise a process using stored allocations first, then fall back to
/// the definition-based rules.
pub fn categorize(proc: &ProcessInfo, allocations: &[AppAllocation], os: &str) -> ProcessCategory {
    // 1. Stored allocation override (user or system).
    if let Some(alloc) = matching_allocation(proc, allocations, os) {
        return alloc.category;
    }
    // 2. Fall back to definition-based rules.
    categorize_by_definition(proc)
}

/// File-name portion of a binary path.
fn binary_name_of(path: &str) -> &str {
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or(path)
}

/// Resolve the display label for an application: the stored display_name if
/// set (US-010), otherwise the friendly binary file name.
pub fn display_label_for(
    launch_identity: &str,
    binary_path: &str,
    allocations: &[AppAllocation],
    os: &str,
) -> String {
    if let Some(alloc) = allocations
        .iter()
        .find(|a| a.launch_identity == launch_identity && a.os == os)
    {
        if let Some(name) = alloc.display_name.as_deref() {
            if !name.trim().is_empty() {
                return name.to_string();
            }
        }
    }
    binary_name_of(binary_path).to_string()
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
        let entry = map
            .entry(proc.launch_identity.clone())
            .or_insert(AppAggregate {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::*;

    fn make_proc(
        pid: i32,
        binary_path: &str,
        launch_identity: &str,
        has_gui: bool,
        cpu: f64,
        rss: u64,
        read_bps: u64,
        write_bps: u64,
    ) -> ProcessInfo {
        ProcessInfo {
            pid,
            binary_path: binary_path.to_string(),
            launch_identity: launch_identity.to_string(),
            cmdline: vec![launch_identity.to_string()],
            has_gui_window: has_gui,
            cpu_percent: cpu,
            rss_kb: rss,
            disk_read_bytes_per_sec: read_bps,
            disk_write_bytes_per_sec: write_bps,
        }
    }

    #[test]
    fn categorize_by_definition_gui_window_is_user() {
        let proc = make_proc(1, "/usr/bin/firefox", "firefox", true, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::User);
    }

    #[test]
    fn categorize_by_definition_usr_bin_system_no_window() {
        let proc = make_proc(1, "/usr/bin/sshd", "sshd", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::System);
    }

    #[test]
    fn categorize_by_definition_bin_system_no_window() {
        let proc = make_proc(1, "/bin/ls", "ls", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::System);
    }

    #[test]
    fn categorize_by_definition_sbin_system_no_window() {
        let proc = make_proc(1, "/sbin/init", "init", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::System);
    }

    #[test]
    fn categorize_by_definition_opt_is_background() {
        let proc = make_proc(
            1,
            "/opt/google/chrome/chrome",
            "chrome",
            false,
            10.0,
            0,
            0,
            0,
        );
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::Background);
    }

    #[test]
    fn categorize_by_definition_home_is_background() {
        let proc = make_proc(1, "/home/user/app", "app", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::Background);
    }

    #[test]
    fn categorize_by_definition_usr_local_is_system() {
        // /usr/local/ starts with /usr/, so it matches the System rule first.
        let proc = make_proc(1, "/usr/local/bin/app", "app", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::System);
    }

    #[test]
    fn categorize_by_definition_unknown_path_is_system() {
        let proc = make_proc(1, "/var/lib/something", "something", false, 10.0, 0, 0, 0);
        assert_eq!(categorize_by_definition(&proc), ProcessCategory::System);
    }

    #[test]
    fn categorize_allocation_override_takes_precedence() {
        let proc = make_proc(1, "/opt/custom/app", "app", false, 10.0, 0, 0, 0);
        // Without override → Background (/opt/)
        assert_eq!(categorize(&proc, &[], "linux"), ProcessCategory::Background);
        // With User override → User
        let allocations = vec![AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: Some(100),
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
            binaries: vec![],
        }];
        assert_eq!(
            categorize(&proc, &allocations, "linux"),
            ProcessCategory::User
        );
    }

    #[test]
    fn categorize_allocation_os_filtered() {
        let proc = make_proc(1, "/opt/custom/app", "app", false, 10.0, 0, 0, 0);
        let allocations = vec![AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::User,
            os: "windows".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
            binaries: vec![],
        }];
        // os mismatch → falls back to Background (/opt/)
        assert_eq!(
            categorize(&proc, &allocations, "linux"),
            ProcessCategory::Background
        );
    }

    #[test]
    fn group_into_apps_merges_same_identity() {
        let p1 = make_proc(1, "/usr/bin/firefox", "firefox", true, 10.0, 100, 10, 20);
        let p2 = make_proc(2, "/usr/bin/firefox", "firefox", true, 20.0, 200, 30, 40);
        let apps = group_into_apps(&[p1, p2], &[], "linux");
        assert_eq!(apps.len(), 1);
        assert_eq!(apps[0].launch_identity, "firefox");
        assert_eq!(apps[0].binary_path, "/usr/bin/firefox");
        assert_eq!(apps[0].pids, vec![1, 2]);
        assert_eq!(apps[0].total_cpu, 30.0);
        assert_eq!(apps[0].total_rss_kb, 300);
        assert_eq!(apps[0].total_disk_bps, 100);
        assert!(apps[0].has_gui_window);
        assert_eq!(apps[0].category, ProcessCategory::User);
    }

    #[test]
    fn group_into_apps_separate_profiles_stay_separate() {
        let p_default = make_proc(
            1,
            "/usr/bin/chrome",
            "chrome --profile-directory=Default",
            true,
            10.0,
            100,
            0,
            0,
        );
        let p_work = make_proc(
            1,
            "/usr/bin/chrome",
            "chrome --profile-directory=Work",
            true,
            5.0,
            50,
            0,
            0,
        );
        let apps = group_into_apps(&[p_default, p_work], &[], "linux");
        assert_eq!(apps.len(), 2);
        let identities: Vec<&str> = apps.iter().map(|a| a.launch_identity.as_str()).collect();
        assert!(identities.contains(&"chrome --profile-directory=Default"));
        assert!(identities.contains(&"chrome --profile-directory=Work"));
    }

    #[test]
    fn group_into_apps_sorted_by_cpu_descending() {
        let p_low = make_proc(1, "/a", "a", false, 5.0, 0, 0, 0);
        let p_high = make_proc(1, "/b", "b", false, 50.0, 0, 0, 0);
        let apps = group_into_apps(&[p_low, p_high], &[], "linux");
        assert_eq!(apps.len(), 2);
        assert_eq!(apps[0].launch_identity, "b");
        assert_eq!(apps[0].total_cpu, 50.0);
        assert_eq!(apps[1].launch_identity, "a");
        assert_eq!(apps[1].total_cpu, 5.0);
    }

    #[test]
    fn group_into_apps_allocation_override_applies() {
        let proc = make_proc(1, "/opt/custom/app", "app", false, 10.0, 0, 0, 0);
        let allocations = vec![AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::System,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::System,
            display_name: None,
            archived: false,
            merged_into: None,
            binaries: vec![],
        }];
        let apps = group_into_apps(&[proc], &allocations, "linux");
        assert_eq!(apps[0].category, ProcessCategory::System);
    }

    #[test]
    fn group_into_apps_empty_input() {
        let apps = group_into_apps(&[], &[], "linux");
        assert!(apps.is_empty());
    }

    // --- US-010: application properties affect categorisation/labels ---

    #[test]
    fn categorize_matches_allocation_by_binary_name() {
        // An app with multiple binaries: processes whose binary name is in the
        // app's binaries list inherit the app's category.
        let alloc = AppAllocation {
            id: None,
            launch_identity: "chrome".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: Some("Google Chrome".to_string()),
            archived: false,
            merged_into: None,
            binaries: vec!["chrome".to_string(), "chrome-sandbox".to_string()],
        };
        let proc = make_proc(
            1,
            "/opt/google/chrome/chrome-sandbox",
            "chrome-sandbox",
            false,
            1.0,
            0,
            0,
            0,
        );
        assert_eq!(
            categorize(&proc, &[alloc.clone()], "linux"),
            ProcessCategory::User
        );
        // Wrong OS doesn't match by binary either.
        assert_eq!(
            categorize(&proc, &[alloc.clone()], "windows"),
            ProcessCategory::Background
        );
    }

    #[test]
    fn categorize_matches_allocation_by_full_binary_path() {
        // The properties window pre-fills the binaries list with the full
        // binary path: a saved allocation must still match the process.
        let alloc = AppAllocation {
            id: None,
            launch_identity: "/usr/bin/cinnamon".to_string(),
            category: ProcessCategory::System,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
            binaries: vec!["/usr/bin/cinnamon".to_string()],
        };
        let proc = make_proc(1, "/usr/bin/cinnamon", "cinnamon", true, 1.0, 0, 0, 0);
        assert_eq!(
            categorize(&proc, &[alloc], "linux"),
            ProcessCategory::System
        );
    }

    #[test]
    fn display_label_prefers_display_name_then_binary() {
        let alloc = AppAllocation {
            id: None,
            launch_identity: "chrome".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: Some("Google Chrome".to_string()),
            archived: false,
            merged_into: None,
            binaries: vec![],
        };
        assert_eq!(
            display_label_for(
                "chrome",
                "/opt/google/chrome/chrome",
                &[alloc.clone()],
                "linux"
            ),
            "Google Chrome"
        );
        // No allocation → binary file name.
        assert_eq!(
            display_label_for("firefox", "/usr/bin/firefox", &[], "linux"),
            "firefox"
        );
        // Blank display name falls back to binary name.
        let blank = AppAllocation {
            display_name: Some("   ".to_string()),
            ..alloc
        };
        assert_eq!(
            display_label_for("chrome", "/opt/google/chrome/chrome", &[blank], "linux"),
            "chrome"
        );
    }

    #[test]
    fn resolve_app_identity_maps_merged_binaries_to_target_identity() {
        // After merging nxrunner.bin into the NoMachine app, processes of the
        // merged binary resolve to the target application's identity so they
        // share its segment.
        let target = AppAllocation {
            id: None,
            launch_identity: "/usr/bin/nxserver".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: Some("NoMachine".to_string()),
            archived: false,
            merged_into: None,
            binaries: vec![
                "/usr/bin/nxserver".to_string(),
                "/usr/bin/nxrunner.bin".to_string(),
            ],
        };
        let runner = make_proc(
            1,
            "/usr/bin/nxrunner.bin",
            "/usr/bin/nxrunner.bin",
            true,
            1.0,
            0,
            0,
            0,
        );
        assert_eq!(
            resolve_app_identity(&runner, &[target.clone()], "linux"),
            "/usr/bin/nxserver"
        );
        // A process whose binary isn't listed keeps its own identity.
        let other = make_proc(2, "/usr/bin/other", "other", true, 1.0, 0, 0, 0);
        assert_eq!(resolve_app_identity(&other, &[target], "linux"), "other");
    }
}
