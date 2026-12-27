use crate::core::model::{AlertState, PieChartData, Settings};

/// Evaluate each pie chart against thresholds and set its alert state.
/// Uses smoothed_percent when available, falling back to used_percent.
/// Processor: busy when usage meets the CPU threshold.
/// Memory: busy when swapping is occurring (`swap_active`) — a percentage
/// threshold is not meaningful for memory; active swapping is what makes the
/// computer feel slow.
/// Storage: busy when usage meets the auto-determined saturation threshold
/// stored in the chart's `total` (US-012).
pub fn evaluate(charts: &mut [PieChartData], settings: &Settings, swap_active: bool) {
    for chart in charts.iter_mut() {
        let value = chart.smoothed_percent.unwrap_or(chart.used_percent);
        chart.alert_state = match chart.title.as_str() {
            "Processor" => {
                if value >= settings.cpu_threshold_percent {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            "Memory" => {
                if swap_active {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            "Storage" => {
                if chart.total > 0.0 && value >= chart.total {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            _ => AlertState::Normal,
        };
    }
}

/// Returns whether a chart should be shown as busy (red).
pub fn is_busy(chart: &PieChartData, settings: &Settings, swap_active: bool) -> bool {
    let value = chart.smoothed_percent.unwrap_or(chart.used_percent);
    match chart.title.as_str() {
        "Processor" => value >= settings.cpu_threshold_percent,
        "Memory" => swap_active,
        "Storage" => chart.total > 0.0 && value >= chart.total,
        _ => false,
    }
}

/// Tolerance around one-core CPU usage for the "pinned to one core" heuristic.
pub const PINNED_CORE_TOLERANCE: f64 = 0.85;

/// Detect an application segment that is consuming (nearly) all cycles of a
/// single processor core, i.e. ~100/ncpu percent of total CPU capacity. This
/// flags a potentially stuck application even if aggregate CPU is not high.
/// Returns the index of the pinned User segment, if any.
pub fn detect_pinned_segment(chart: &PieChartData, ncpu: usize) -> Option<usize> {
    if chart.title != "Processor" || ncpu == 0 {
        return None;
    }
    let one_core = 100.0 / ncpu as f64;
    let threshold = one_core * PINNED_CORE_TOLERANCE;
    chart
        .segments
        .iter()
        .enumerate()
        .filter(|(_, s)| s.category == crate::core::model::ProcessCategory::User)
        .find(|(_, s)| s.cpu_percent >= threshold)
        .map(|(i, _)| i)
}

/// Evaluate CPU "stuck app" scenarios (US-001): if a single application
/// segment is pinned to one core, flag the Processor chart as busy and record
/// which segment is the problem. Called after the regular `evaluate`.
pub fn evaluate_pinned_processor(chart: &mut PieChartData, ncpu: usize) {
    if let Some(idx) = detect_pinned_segment(chart, ncpu) {
        chart.alert_state = crate::core::model::AlertState::Busy;
        chart.alert_segment = Some(idx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_chart(title: &str, total: f64) -> PieChartData {
        let capacity = if title == "Storage" {
            50_000_000.0
        } else {
            100.0
        };
        PieChartData {
            title: title.to_string(),
            description: "desc".to_string(),
            segments: Vec::new(),
            total: capacity, // system capacity (auto threshold for Storage)
            used_percent: total,
            smoothed_percent: Some(total),
            alert_state: AlertState::Normal,
            alert_segment: None,
        }
    }

    fn make_storage_chart(used: f64, threshold: f64) -> PieChartData {
        PieChartData {
            title: "Storage".to_string(),
            description: "desc".to_string(),
            segments: Vec::new(),
            total: threshold,
            used_percent: used,
            smoothed_percent: Some(used),
            alert_state: AlertState::Normal,
            alert_segment: None,
        }
    }

    #[test]
    fn evaluate_processor_at_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", settings.cpu_threshold_percent)];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_processor_above_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", 99.0)];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_processor_below_threshold_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", 50.0)];
        evaluate(&mut charts, &settings, false);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_swapping_is_busy() {
        // Memory alerts because swapping is occurring.
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", 30.0)];
        evaluate(&mut charts, &settings, true);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_high_usage_but_no_swap_is_normal() {
        // A percentage threshold is not used: high memory usage without
        // swapping does not alert.
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", 99.0)];
        evaluate(&mut charts, &settings, false);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_low_usage_while_swapping_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", 5.0)];
        evaluate(&mut charts, &settings, true);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_at_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_storage_chart(50_000_000.0, 50_000_000.0)];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_above_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_storage_chart(60_000_000.0, 50_000_000.0)];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_below_threshold_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_storage_chart(10_000_000.0, 50_000_000.0)];
        evaluate(&mut charts, &settings, false);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_uses_chart_total_as_threshold() {
        // A lower auto-threshold makes 30 MB/s busy.
        let settings = Settings::default();
        let mut charts = vec![make_storage_chart(30_000_000.0, 25_000_000.0)];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy());
        // With a zero total, Storage never alerts (avoid divide-by-zero).
        let mut charts = vec![make_storage_chart(20_000_000.0, 0.0)];
        evaluate(&mut charts, &settings, false);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_unknown_title_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Unknown", 999999.0)];
        evaluate(&mut charts, &settings, false);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_sets_all_charts() {
        let settings = Settings::default();
        let mut charts = vec![
            make_chart("Processor", 95.0),
            make_chart("Memory", 30.0),
            make_chart("Storage", 10_000_000.0),
        ];
        evaluate(&mut charts, &settings, false);
        assert!(charts[0].alert_state.is_busy()); // Processor busy
        assert!(!charts[1].alert_state.is_busy()); // Memory normal
        assert!(!charts[2].alert_state.is_busy()); // Storage normal
    }

    #[test]
    fn is_busy_matches_alert_state() {
        let settings = Settings::default();
        let mut chart = make_chart("Processor", 95.0);
        assert!(is_busy(&chart, &settings, false));
        chart.alert_state = AlertState::Busy;
        assert!(chart.alert_state.is_busy());
        assert!(is_busy(&chart, &settings, false));
    }

    // --- US-001: single app pinned to one core ---

    fn cpu_segment(
        name: &str,
        cat: crate::core::model::ProcessCategory,
        cpu: f64,
    ) -> crate::core::model::Segment {
        crate::core::model::Segment {
            name: name.to_string(),
            category: cat,
            cpu_percent: cpu,
            mem_percent: 0.0,
            disk_activity_bps: 0,
            colour: None,
        }
    }

    fn proc_chart_with_segments(segments: Vec<crate::core::model::Segment>) -> PieChartData {
        PieChartData {
            title: "Processor".to_string(),
            description: "desc".to_string(),
            segments,
            total: 100.0,
            used_percent: 30.0,
            smoothed_percent: Some(30.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        }
    }

    #[test]
    fn detect_pinned_flags_app_using_one_core() {
        // 4 cores → one full core = 25% of total capacity.
        let chart = proc_chart_with_segments(vec![
            cpu_segment("System", crate::core::model::ProcessCategory::System, 2.0),
            cpu_segment("chrome", crate::core::model::ProcessCategory::User, 24.5),
        ]);
        assert_eq!(detect_pinned_segment(&chart, 4), Some(1));
    }

    #[test]
    fn detect_pinned_ignores_non_user_and_low_usage() {
        // System using a full core is not an "application".
        let chart = proc_chart_with_segments(vec![cpu_segment(
            "System",
            crate::core::model::ProcessCategory::System,
            25.0,
        )]);
        assert_eq!(detect_pinned_segment(&chart, 4), None);
        // App using less than a full core is not stuck.
        let chart = proc_chart_with_segments(vec![cpu_segment(
            "chrome",
            crate::core::model::ProcessCategory::User,
            10.0,
        )]);
        assert_eq!(detect_pinned_segment(&chart, 4), None);
    }

    #[test]
    fn evaluate_pinned_sets_busy_and_alert_segment() {
        // Even with low aggregate use (30%), a pinned app flags the chart.
        let mut chart = proc_chart_with_segments(vec![
            cpu_segment("System", crate::core::model::ProcessCategory::System, 2.0),
            cpu_segment("stuck-app", crate::core::model::ProcessCategory::User, 25.0),
        ]);
        evaluate_pinned_processor(&mut chart, 4);
        assert!(chart.alert_state.is_busy());
        assert_eq!(chart.alert_segment, Some(1));
    }

    #[test]
    fn evaluate_pinned_leaves_normal_chart_unchanged() {
        let mut chart = proc_chart_with_segments(vec![cpu_segment(
            "chrome",
            crate::core::model::ProcessCategory::User,
            5.0,
        )]);
        evaluate_pinned_processor(&mut chart, 4);
        assert!(!chart.alert_state.is_busy());
        assert_eq!(chart.alert_segment, None);
    }
}
