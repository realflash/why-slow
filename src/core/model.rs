use serde::{Deserialize, Serialize};

/// A category a process can belong to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessCategory {
    User,
    Background,
    System,
}

impl ProcessCategory {
    pub fn label(self) -> &'static str {
        match self {
            ProcessCategory::User => "User",
            ProcessCategory::Background => "Background",
            ProcessCategory::System => "System",
        }
    }
}

/// Source of a category assignment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum OverrideSource {
    System,
    User,
}

/// A single running process observed from /proc.
#[derive(Debug, Clone)]
pub struct ProcessInfo {
    pub pid: i32,
    pub binary_path: String,
    pub launch_identity: String,
    pub cmdline: Vec<String>,
    pub has_gui_window: bool,
    pub cpu_percent: f64,
    pub rss_kb: u64,
    pub disk_read_bytes_per_sec: u64,
    pub disk_write_bytes_per_sec: u64,
}

/// A stored allocation record for an app/binary.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppAllocation {
    pub id: Option<i64>,
    pub launch_identity: String,
    pub category: ProcessCategory,
    pub os: String,
    pub normal_ram_mb: Option<u64>,
    pub override_source: OverrideSource,
}

/// Aggregated data for one segment of a pie chart.
#[derive(Debug, Clone)]
pub struct Segment {
    pub name: String,
    pub category: ProcessCategory,
    pub cpu_percent: f64,
    pub mem_percent: f64,
    pub disk_activity_bps: u64,
}

/// Data for one pie chart (Processor / Memory / Storage).
#[derive(Debug, Clone)]
pub struct PieChartData {
    pub title: String,
    pub description: String,
    pub segments: Vec<Segment>,
    pub total: f64,
    pub alert_state: AlertState,
}

/// User-configurable thresholds for auto-launch.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    pub cpu_threshold_percent: f64,
    pub mem_threshold_percent: f64,
    pub disk_activity_threshold_bps: u64,
    pub window_width: i32,
    pub window_height: i32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cpu_threshold_percent: 85.0,
            mem_threshold_percent: 90.0,
            disk_activity_threshold_bps: 50_000_000,
            window_width: 900,
            window_height: 600,
        }
    }
}

/// Result of threshold evaluation for a chart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlertState {
    Normal,
    Busy,
}

impl AlertState {
    pub fn is_busy(self) -> bool {
        matches!(self, AlertState::Busy)
    }
}

/// Warning message to show under a busy chart.
pub fn warning_message(title: &str) -> Option<&'static str> {
    match title {
        "Processor" => Some("Processors are very busy. Can you close some of these apps?"),
        "Memory" => Some("Working memory is fully used. Can you close some of these apps?"),
        "Storage" => Some("Data storage is very busy. Can you close some of these apps?"),
        _ => None,
    }
}
