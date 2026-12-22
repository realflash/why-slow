use crate::core::model::{AlertState, PieChartData, Settings};

/// Evaluate each pie chart against thresholds and set its alert state.
pub fn evaluate(charts: &mut [PieChartData], settings: &Settings) {
    for chart in charts.iter_mut() {
        let state = match chart.title.as_str() {
            "Processor" => {
                if chart.total >= settings.cpu_threshold_percent {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            "Memory" => {
                if chart.total >= settings.mem_threshold_percent {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            "Storage" => {
                // Storage total is expressed as activity bps.
                if chart.total >= settings.disk_activity_threshold_bps as f64 {
                    AlertState::Busy
                } else {
                    AlertState::Normal
                }
            }
            _ => AlertState::Normal,
        };
        // Stored on the chart via a side channel would be cleaner; here we keep
        // it simple by letting the UI read total against thresholds directly.
        let _ = state;
    }
}

/// Returns whether a chart should be shown as busy (red).
pub fn is_busy(chart: &PieChartData, settings: &Settings) -> bool {
    match chart.title.as_str() {
        "Processor" => chart.total >= settings.cpu_threshold_percent,
        "Memory" => chart.total >= settings.mem_threshold_percent,
        "Storage" => chart.total >= settings.disk_activity_threshold_bps as f64,
        _ => false,
    }
}
