use crate::core::model::{AlertState, PieChartData, Settings};

/// Evaluate each pie chart against thresholds and set its alert state.
/// Uses smoothed_percent when available, falling back to used_percent.
pub fn evaluate(charts: &mut [PieChartData], settings: &Settings) {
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
                if value >= settings.mem_threshold_percent {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            "Storage" => {
                if value >= settings.disk_activity_threshold_bps as f64 {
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
pub fn is_busy(chart: &PieChartData, settings: &Settings) -> bool {
    let value = chart.smoothed_percent.unwrap_or(chart.used_percent);
    match chart.title.as_str() {
        "Processor" => value >= settings.cpu_threshold_percent,
        "Memory" => value >= settings.mem_threshold_percent,
        "Storage" => value >= settings.disk_activity_threshold_bps as f64,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_chart(title: &str, total: f64) -> PieChartData {
        PieChartData {
            title: title.to_string(),
            description: "desc".to_string(),
            segments: Vec::new(),
            total: 100.0, // system capacity
            used_percent: total,
            smoothed_percent: Some(total),
            alert_state: AlertState::Normal,
        }
    }

    #[test]
    fn evaluate_processor_at_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", settings.cpu_threshold_percent)];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_processor_above_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", 99.0)];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_processor_below_threshold_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Processor", 50.0)];
        evaluate(&mut charts, &settings);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_at_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", settings.mem_threshold_percent)];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_above_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", 95.0)];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_memory_below_threshold_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Memory", 30.0)];
        evaluate(&mut charts, &settings);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_at_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart(
            "Storage",
            settings.disk_activity_threshold_bps as f64,
        )];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_above_threshold_is_busy() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Storage", 60_000_000.0)];
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_storage_below_threshold_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Storage", 10_000_000.0)];
        evaluate(&mut charts, &settings);
        assert!(!charts[0].alert_state.is_busy());
    }

    #[test]
    fn evaluate_unknown_title_is_normal() {
        let settings = Settings::default();
        let mut charts = vec![make_chart("Unknown", 999999.0)];
        evaluate(&mut charts, &settings);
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
        evaluate(&mut charts, &settings);
        assert!(charts[0].alert_state.is_busy()); // Processor busy
        assert!(!charts[1].alert_state.is_busy()); // Memory normal
        assert!(!charts[2].alert_state.is_busy()); // Storage normal
    }

    #[test]
    fn is_busy_matches_alert_state() {
        let settings = Settings::default();
        let mut chart = make_chart("Processor", 95.0);
        assert!(is_busy(&chart, &settings));
        chart.alert_state = AlertState::Busy;
        assert!(chart.alert_state.is_busy());
        assert!(is_busy(&chart, &settings));
    }
}
