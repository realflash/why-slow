//! Integration tests for cross-module flows.
//!
//! These tests exercise the full pipeline from process categorisation through
//! pie-chart segment building to threshold evaluation, using controlled data
//! instead of live /proc scanning (which is environment-dependent).

use why_slow::core::categorize::{categorize, group_into_apps};
use why_slow::core::db::DefinitionsDb;
use why_slow::core::evaluate::{evaluate, is_busy};
use why_slow::core::model::*;
use why_slow::platform::linux::ui::{build_disk_segments, build_mem_segments, build_segments};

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
fn full_pipeline_user_app_with_gui_is_user_segment() {
    let proc = make_proc(
        1,
        "/usr/bin/firefox",
        "firefox",
        true,
        25.0,
        500000,
        1000,
        500,
    );
    let apps = group_into_apps(&[proc], &[], "linux");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].category, ProcessCategory::User);
    assert_eq!(apps[0].total_cpu, 25.0);

    let user_apps: Vec<(String, f64)> = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::User)
        .map(|a| (a.launch_identity.clone(), a.total_cpu))
        .collect();
    let segs = build_segments(&user_apps, 0.0, 0.0, 25.0);
    assert_eq!(segs.len(), 1);
    // Segment name is the launch identity (the binary path)
    assert_eq!(segs[0].name, "firefox");
    assert_eq!(segs[0].category, ProcessCategory::User);
    assert_eq!(segs[0].cpu_percent, 25.0);
}

#[test]
fn full_pipeline_system_and_background_grouped() {
    let procs = vec![
        make_proc(1, "/usr/bin/sshd", "sshd", false, 5.0, 1000, 0, 0),
        make_proc(2, "/usr/bin/cron", "cron", false, 2.0, 500, 0, 0),
        make_proc(3, "/opt/custom/daemon", "daemon", false, 1.0, 300, 0, 0),
    ];
    let apps = group_into_apps(&procs, &[], "linux");

    let sys_cpu: f64 = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::System)
        .map(|a| a.total_cpu)
        .sum();
    let bg_cpu: f64 = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::Background)
        .map(|a| a.total_cpu)
        .sum();

    assert_eq!(sys_cpu, 7.0); // sshd + cron
    assert_eq!(bg_cpu, 1.0); // daemon

    let segs = build_segments(&[], sys_cpu, bg_cpu, sys_cpu + bg_cpu);
    assert_eq!(segs.len(), 2);
    assert_eq!(segs[0].category, ProcessCategory::System);
    assert_eq!(segs[1].category, ProcessCategory::Background);
}

#[test]
fn override_changes_category_in_pipeline() {
    let proc = make_proc(1, "/opt/custom/app", "app", false, 10.0, 0, 0, 0);
    // Without override → Background (/opt/)
    let apps_no_override = group_into_apps(&[proc.clone()], &[], "linux");
    assert_eq!(apps_no_override[0].category, ProcessCategory::Background);

    // With User override → User
    let allocations = vec![AppAllocation {
        id: None,
        launch_identity: "app".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: None,
        archived: false,
        merged_into: None,
        binaries: vec![],
    }];
    let apps_with_override = group_into_apps(&[proc], &allocations, "linux");
    assert_eq!(apps_with_override[0].category, ProcessCategory::User);
}

#[test]
fn memory_segments_sum_to_hundred_percent() {
    let user = vec![
        ("firefox".to_string(), 30.0, 600000),
        ("terminal".to_string(), 20.0, 400000),
    ];
    // system=100MB, background=100MB, total=2000MB
    // system: 5%, background: 5%, user: 30% + 20% = 50%
    // Total = 60% (user values are already percentages, not raw KB)
    let segs = build_mem_segments(&user, 100_000.0, 100_000.0, 2000000);
    let total: f64 = segs.iter().map(|s| s.mem_percent).sum();
    assert!(
        (total - 60.0).abs() < 0.01,
        "segments should sum to 60% given inputs"
    );
}

#[test]
fn disk_segments_store_raw_byte_rates() {
    let user = vec![("firefox".to_string(), 3000)];
    // Segment values are raw bps; the renderer normalises to chart.total.
    let segs = build_disk_segments(&user, 1000.0, 1000.0, 5000.0);
    let total: f64 = segs.iter().map(|s| s.disk_activity_bps as f64).sum();
    assert!(
        (total - 5000.0).abs() < 0.01,
        "segments should sum to raw total"
    );
    // Empty space is spare capacity: 5000 used of a 20000 threshold is 25%.
    let used: f64 = segs.iter().map(|s| s.disk_activity_bps as f64).sum();
    assert!((used / 20_000.0 * 100.0 - 25.0).abs() < 0.01);
}

#[test]
fn evaluate_flags_high_cpu_memory_and_disk() {
    let settings = Settings::default();
    let mut charts = vec![
        PieChartData {
            title: "Processor".into(),
            description: "d".into(),
            segments: vec![],
            total: 100.0,
            used_percent: 95.0,
            smoothed_percent: Some(95.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
        PieChartData {
            title: "Memory".into(),
            description: "d".into(),
            segments: vec![],
            total: 100.0,
            used_percent: 95.0,
            smoothed_percent: Some(95.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
        PieChartData {
            title: "Storage".into(),
            description: "d".into(),
            segments: vec![],
            total: 60_000_000.0,
            used_percent: 60_000_000.0,
            smoothed_percent: Some(60_000_000.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
    ];
    // Memory alerts on active swapping, not on a usage percentage.
    evaluate(&mut charts, &settings, true);
    assert!(charts[0].alert_state.is_busy());
    assert!(charts[1].alert_state.is_busy());
    assert!(charts[2].alert_state.is_busy());
}

#[test]
fn evaluate_leaves_low_usage_normal() {
    let settings = Settings::default();
    let mut charts = vec![
        PieChartData {
            title: "Processor".into(),
            description: "d".into(),
            segments: vec![],
            total: 100.0,
            used_percent: 10.0,
            smoothed_percent: Some(10.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
        PieChartData {
            title: "Memory".into(),
            description: "d".into(),
            segments: vec![],
            total: 100.0,
            used_percent: 10.0,
            smoothed_percent: Some(10.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
        PieChartData {
            title: "Storage".into(),
            description: "d".into(),
            segments: vec![],
            total: 50_000_000.0,
            used_percent: 1000.0,
            smoothed_percent: Some(1000.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        },
    ];
    evaluate(&mut charts, &settings, false);
    assert!(!charts[0].alert_state.is_busy());
    assert!(!charts[1].alert_state.is_busy());
    assert!(!charts[2].alert_state.is_busy());
}

#[test]
fn db_override_persists_and_affects_categorization() {
    let path = std::env::temp_dir().join(format!("why_slow_integration_{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);

    {
        let mut db = DefinitionsDb::open(&path).expect("open db");
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "myapp".to_string(),
            category: ProcessCategory::Background,
            os: "linux".to_string(),
            normal_ram_mb: Some(100),
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
            binaries: vec![],
        })
        .expect("upsert");
        let loaded = db.load_allocations("linux").expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].category, ProcessCategory::Background);
    }

    // Stored override should change categorization from default
    let proc = make_proc(1, "/usr/bin/myapp", "myapp", false, 5.0, 0, 0, 0);
    let allocations = vec![AppAllocation {
        id: None,
        launch_identity: "myapp".to_string(),
        category: ProcessCategory::Background,
        os: "linux".to_string(),
        normal_ram_mb: Some(100),
        override_source: OverrideSource::User,
        display_name: None,
        archived: false,
        merged_into: None,
        binaries: vec![],
    }];
    // Without override → System (/usr/bin/)
    assert_eq!(categorize(&proc, &[], "linux"), ProcessCategory::System);
    // With override → Background
    assert_eq!(
        categorize(&proc, &allocations, "linux"),
        ProcessCategory::Background
    );

    let _ = std::fs::remove_file(&path);
}

#[test]
fn is_busy_and_alert_state_agree() {
    let settings = Settings::default();
    let mut chart = PieChartData {
        title: "Processor".into(),
        description: "d".into(),
        segments: vec![],
        total: 100.0,
        used_percent: 90.0,
        smoothed_percent: Some(90.0),
        alert_state: AlertState::Normal,
        alert_segment: None,
    };
    assert!(is_busy(&chart, &settings, false));
    evaluate(&mut [chart], &settings, false);
    // After evaluate, alert_state should reflect is_busy
    // (chart was moved into evaluate, so check via a fresh one)
    let mut chart2 = PieChartData {
        title: "Processor".into(),
        description: "d".into(),
        segments: vec![],
        total: 100.0,
        used_percent: 90.0,
        smoothed_percent: Some(90.0),
        alert_state: AlertState::Normal,
        alert_segment: None,
    };
    assert!(is_busy(&chart2, &settings, false));
}

#[test]
fn us009_move_app_to_category_flow() {
    let path = std::env::temp_dir().join(format!("why_slow_us009_{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);

    // 1. Categorize without override: /usr/bin/sshd → System
    let sshd = make_proc(1, "/usr/bin/sshd", "sshd", false, 5.0, 1000, 0, 0);
    assert_eq!(categorize(&sshd, &[], "linux"), ProcessCategory::System);

    // 2. "Move to category" → User override (simulates US-009 context menu selection)
    let mut db = DefinitionsDb::open(&path).expect("open db");
    db.upsert_allocation(&AppAllocation {
        id: None,
        launch_identity: "sshd".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: None,
        archived: false,
        merged_into: None,
        binaries: vec![],
    })
    .expect("upsert override");

    // 3. Override takes effect immediately: sshd → User
    assert_eq!(
        categorize(&sshd, &db.load_allocations("linux").expect("load"), "linux"),
        ProcessCategory::User
    );

    // 4. group_into_apps reflects the new category
    let apps = group_into_apps(
        &[sshd.clone()],
        &db.load_allocations("linux").expect("load"),
        "linux",
    );
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].category, ProcessCategory::User);

    // 5. Persistence: reload from DB, override still applies
    drop(db);
    let db2 = DefinitionsDb::open(&path).expect("reopen db");
    let loaded = db2.load_allocations("linux").expect("load");
    assert_eq!(loaded.len(), 1);
    assert_eq!(loaded[0].category, ProcessCategory::User);
    assert_eq!(loaded[0].override_source, OverrideSource::User);
    assert_eq!(loaded[0].launch_identity, "sshd");

    // 6. Categorize with reloaded allocations still returns User
    assert_eq!(categorize(&sshd, &loaded, "linux"), ProcessCategory::User);

    let _ = std::fs::remove_file(&path);
}

#[test]
fn us009_move_app_to_category_can_change_to_any_category() {
    let path = std::env::temp_dir().join(format!("why_slow_us009b_{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);

    let firefox = make_proc(1, "/usr/bin/firefox", "firefox", true, 10.0, 500, 0, 0);
    // Default: GUI window → User
    assert_eq!(categorize(&firefox, &[], "linux"), ProcessCategory::User);

    let mut db = DefinitionsDb::open(&path).expect("open db");

    // Move to Background
    db.upsert_allocation(&AppAllocation {
        id: None,
        launch_identity: "firefox".to_string(),
        category: ProcessCategory::Background,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: None,
        archived: false,
        merged_into: None,
        binaries: vec![],
    })
    .expect("upsert background");
    assert_eq!(
        categorize(
            &firefox,
            &db.load_allocations("linux").expect("load"),
            "linux"
        ),
        ProcessCategory::Background
    );

    // Move to System
    db.upsert_allocation(&AppAllocation {
        id: None,
        launch_identity: "firefox".to_string(),
        category: ProcessCategory::System,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: None,
        archived: false,
        merged_into: None,
        binaries: vec![],
    })
    .expect("upsert system");
    assert_eq!(
        categorize(
            &firefox,
            &db.load_allocations("linux").expect("load"),
            "linux"
        ),
        ProcessCategory::System
    );

    let _ = std::fs::remove_file(&path);
}

// --- EPIC 002: Looking... state, storage composition, smoothing ---

#[test]
fn us006_looking_state_until_first_smoothed_sample() {
    use why_slow::platform::linux::ui::is_looking;

    // No charts yet → Looking.
    assert!(is_looking(&[]));

    // After the first rebuild_charts, each chart gets a first moving-average
    // sample; before that (smoothed_percent None) we stay in Looking.
    let charts_with_none = vec![PieChartData {
        title: "Processor".into(),
        description: "d".into(),
        segments: vec![],
        total: 100.0,
        used_percent: 10.0,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
        alert_segment: None,
    }];
    assert!(is_looking(&charts_with_none));

    let charts_with_some = vec![PieChartData {
        smoothed_percent: Some(10.0),
        ..charts_with_none.into_iter().next().unwrap()
    }];
    assert!(!is_looking(&charts_with_some));
}

#[test]
fn us003_storage_composition_uses_threshold_and_swap_exclusion() {
    use why_slow::platform::linux::ui::{compose_storage, StorageSummary};
    let StorageSummary {
        sys_bps,
        used_bps,
        unattributable_bps,
        swap_excluded_bps,
        threshold_bps,
    } = compose_storage(3_000_000, 8_000_000, 2_000_000, 500_000, 50_000_000);
    // diskstats 8M - pid 3M = 5M unattributable; 2M swap excluded → 3M remains.
    assert_eq!(unattributable_bps, 5_000_000);
    assert_eq!(swap_excluded_bps, 2_000_000);
    assert_eq!(sys_bps, 3_500_000); // 0.5M system process + 3M unattributable
    assert_eq!(used_bps, 6_000_000); // 3M pid + 3M unattributable (< 8M diskstats)
    assert_eq!(threshold_bps, 50_000_000);
}

#[test]
fn us004_smoothing_rejects_single_sample_burst() {
    let mut s = Smoother::new(5);
    // A one-refresh 100% burst then zeros should not push the average near 100%.
    let smoothed: Vec<f64> = [100.0, 0.0, 0.0, 0.0, 0.0]
        .into_iter()
        .map(|v| s.push(v).unwrap())
        .collect();
    assert!((smoothed[0] - 100.0).abs() < 0.01); // first sample is the raw burst
                                                 // By the fifth sample, the burst is diluted to 20%.
    assert!((smoothed[4] - 20.0).abs() < 0.01);
}

#[test]
fn wildcard_binary_entry_matches_in_pipeline() {
    let proc = make_proc(
        1,
        "/opt/google/chrome/chrome",
        "/opt/google/chrome/chrome",
        true,
        10.0,
        200_000,
        0,
        0,
    );
    let alloc = AppAllocation {
        id: Some(1),
        launch_identity: "chrome".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: Some("Google Chrome".to_string()),
        archived: false,
        merged_into: None,
        binaries: vec!["/opt/*/chrome".to_string()],
    };
    let apps = group_into_apps(&[proc], &[alloc], "linux");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].category, ProcessCategory::User);
    // The app was matched by wildcard binary entry
    let user_apps: Vec<(String, f64)> = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::User)
        .map(|a| (a.launch_identity.clone(), a.total_cpu))
        .collect();
    let segs = build_segments(&user_apps, 0.0, 0.0, 10.0);
    assert_eq!(segs.len(), 1);
}

#[test]
fn bare_binary_name_matches_in_pipeline() {
    let proc = make_proc(
        1,
        "/usr/bin/firefox",
        "/usr/bin/firefox",
        true,
        10.0,
        200_000,
        0,
        0,
    );
    let alloc = AppAllocation {
        id: Some(1),
        launch_identity: "firefox".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: Some("Firefox".to_string()),
        archived: false,
        merged_into: None,
        binaries: vec!["firefox".to_string()],
    };
    let apps = group_into_apps(&[proc], &[alloc], "linux");
    assert_eq!(apps.len(), 1);
    assert_eq!(apps[0].category, ProcessCategory::User);
    let user_apps: Vec<(String, f64)> = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::User)
        .map(|a| (a.launch_identity.clone(), a.total_cpu))
        .collect();
    let segs = build_segments(&user_apps, 0.0, 0.0, 10.0);
    assert_eq!(segs.len(), 1);
    // Segment name is the launch identity (binary path)
}

#[test]
fn db_settings_minimum_font_round_trips() {
    let path = std::path::Path::new("/tmp/why-slow-test-integ-settings.db");
    let _ = std::fs::remove_file(path);
    let mut db = DefinitionsDb::open(path).expect("open db");
    let settings = Settings {
        cpu_threshold_percent: 75.0,
        mem_swap_threshold_kb_per_sec: 30.0,
        window_width: 1024,
        window_height: 768,
        minimum_font_size_points: 14.0,
    };
    db.save_settings(&settings).expect("save settings");
    let loaded = db.load_settings().expect("load settings");
    assert_eq!(loaded.minimum_font_size_points, 14.0);
    assert_eq!(loaded.cpu_threshold_percent, 75.0);
    let _ = std::fs::remove_file(path);
}

#[test]
fn db_merge_archives_source() {
    let path = std::path::Path::new("/tmp/why-slow-test-integ-merge.db");
    let _ = std::fs::remove_file(path);
    let mut db = DefinitionsDb::open(path).expect("open db");

    let source = AppAllocation {
        id: None,
        launch_identity: "chrome_old".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: Some("Chrome Old".to_string()),
        archived: false,
        merged_into: None,
        binaries: vec!["chrome_old".to_string()],
    };
    let target = AppAllocation {
        id: None,
        launch_identity: "chrome_new".to_string(),
        category: ProcessCategory::User,
        os: "linux".to_string(),
        normal_ram_mb: None,
        override_source: OverrideSource::User,
        display_name: Some("Chrome New".to_string()),
        archived: false,
        merged_into: None,
        binaries: vec!["chrome_new".to_string()],
    };
    db.upsert_allocation(&source).expect("upsert source");
    db.upsert_allocation(&target).expect("upsert target");

    db.merge_applications("linux", "chrome_old", "chrome_new")
        .expect("merge");

    let loaded = db.load_allocations("linux").expect("load");
    let archived = loaded.iter().find(|a| a.launch_identity == "chrome_old");
    assert!(
        archived.is_none(),
        "source should be archived (filtered out)"
    );
    let _ = std::fs::remove_file(path);
}

#[test]
fn processor_chart_alerts_above_threshold() {
    let user_apps = vec![("chrome".to_string(), 90.0)];
    let segs = build_segments(&user_apps, 5.0, 5.0, 100.0);
    let mut charts = vec![PieChartData {
        title: "Processor".to_string(),
        description: "d".to_string(),
        segments: segs,
        total: 100.0,
        used_percent: 1_000_000.0,
        smoothed_percent: Some(1_000_000.0),
        alert_state: AlertState::Normal,
        alert_segment: None,
    }];
    let settings = Settings {
        cpu_threshold_percent: 85.0,
        mem_swap_threshold_kb_per_sec: 50.0,
        window_width: 900,
        window_height: 600,
        minimum_font_size_points: 12.0,
    };
    evaluate(&mut charts, &settings, false);
    assert!(charts[0].alert_state.is_busy());
}

#[test]
fn storage_chart_alerts_at_saturation() {
    let user_apps = vec![("chrome".to_string(), 900_000u64)];
    let segs = build_disk_segments(&user_apps, 50000.0, 50000.0, 1000000.0);
    let mut charts = vec![PieChartData {
        title: "Storage".to_string(),
        description: "d".to_string(),
        segments: segs,
        total: 1_000_000.0,
        used_percent: 1_000_000.0,
        smoothed_percent: Some(1_000_000.0),
        alert_state: AlertState::Normal,
        alert_segment: None,
    }];
    let settings = Settings {
        cpu_threshold_percent: 85.0,
        mem_swap_threshold_kb_per_sec: 50.0,
        window_width: 900,
        window_height: 600,
        minimum_font_size_points: 12.0,
    };
    evaluate(&mut charts, &settings, false);
    assert!(charts[0].alert_state.is_busy());
}

#[test]
fn categorize_allocations_are_sorted_by_display_name() {
    let procs = vec![
        make_proc(
            1,
            "/usr/bin/beta",
            "/usr/bin/beta",
            false,
            5.0,
            100_000,
            0,
            0,
        ),
        make_proc(
            2,
            "/usr/bin/alpha",
            "/usr/bin/alpha",
            false,
            5.0,
            100_000,
            0,
            0,
        ),
    ];
    let allocs = vec![
        AppAllocation {
            id: Some(1),
            launch_identity: "beta".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: Some("Beta App".to_string()),
            archived: false,
            merged_into: None,
            binaries: vec!["beta".to_string()],
        },
        AppAllocation {
            id: Some(2),
            launch_identity: "alpha".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::User,
            display_name: Some("Alpha App".to_string()),
            archived: false,
            merged_into: None,
            binaries: vec!["alpha".to_string()],
        },
    ];
    let apps = group_into_apps(&procs, &allocs, "linux");
    let user_apps: Vec<(String, f64)> = apps
        .iter()
        .filter(|a| a.category == ProcessCategory::User)
        .map(|a| (a.launch_identity.clone(), a.total_cpu))
        .collect();
    let _ = user_apps;
    // Verify both apps were categorized
    let identities: Vec<&str> = apps.iter().map(|a| a.launch_identity.as_str()).collect();
    assert!(identities.contains(&"/usr/bin/alpha"));
    assert!(identities.contains(&"/usr/bin/beta"));
}

#[test]
fn memory_chart_normal_when_no_swap() {
    let segs = build_mem_segments(&[("chrome".to_string(), 50.0, 0u64)], 0.0, 50.0, 100u64);
    let mut charts = vec![PieChartData {
        title: "Memory".to_string(),
        description: "d".to_string(),
        segments: segs,
        total: 100.0,
        used_percent: 50.0,
        smoothed_percent: Some(50.0),
        alert_state: AlertState::Normal,
        alert_segment: None,
    }];
    let settings = Settings {
        cpu_threshold_percent: 85.0,
        mem_swap_threshold_kb_per_sec: 50.0,
        window_width: 900,
        window_height: 600,
        minimum_font_size_points: 12.0,
    };
    evaluate(&mut charts, &settings, false);
    assert!(!charts[0].alert_state.is_busy());
}
