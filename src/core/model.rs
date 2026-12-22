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

/// The top resource-consuming user process, tracked so it can be ended.
#[derive(Debug, Clone)]
pub struct TopProcessInfo {
    pub pid: i32,
    pub name: String,
    pub binary_path: String,
    pub cpu_percent: f64,
    pub rss_kb: u64,
}

/// Plain-language description of what a process likely is and whether it is
/// safe to stop.
pub fn describe_top_process(name: &str, _binary_path: &str) -> (String, String) {
    let lower = name.to_lowercase();
    let (what, safe) = if lower.contains("browser")
        || lower.contains("chrome")
        || lower.contains("firefox")
        || lower.contains("edge")
        || lower.contains("safari")
    {
        (
            "A web browser. It is generally safe to close; your tabs can be restored.",
            "safe",
        )
    } else if lower.contains("code")
        || lower.contains("idea")
        || lower.contains("eclipse")
        || lower.contains("vim")
        || lower.contains("emacs")
        || lower.contains("nano")
    {
        (
            "A code editor or IDE. Save your work before closing.",
            "caution",
        )
    } else if lower.contains("terminal")
        || lower.contains("bash")
        || lower.contains("zsh")
        || lower.contains("sh")
    {
        (
            "A terminal or shell. Closing it may stop any running commands inside.",
            "caution",
        )
    } else if lower.contains("systemd")
        || lower.contains("kernel")
        || lower.contains("kthreadd")
    {
        (
            "A core system process. Do not stop it; your system may become unstable.",
            "unsafe",
        )
    } else {
        (
            "An application you started. Usually safe to close if you no longer need it.",
            "safe",
        )
    };
    (
        format!("Top user process: \"{}\" — {}.", name, what),
        safe.to_string(),
    )
}

/// Data for one pie chart (Processor / Memory / Storage).
#[derive(Debug, Clone)]
pub struct PieChartData {
    pub title: String,
    pub description: String,
    pub segments: Vec<Segment>,
    /// Normalization factor for rendering: system capacity (100% for all charts).
    /// Segments are drawn relative to this value, leaving empty space for unused capacity.
    pub total: f64,
    /// Actual utilization percentage for threshold evaluation.
    pub used_percent: f64,
    pub alert_state: AlertState,
}

/// User-configurable thresholds for auto-launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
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

/// Clamp all threshold values to valid ranges so invalid UI input cannot
/// break threshold evaluation.
pub fn clamp_settings(settings: &Settings) -> Settings {
    Settings {
        cpu_threshold_percent: settings.cpu_threshold_percent.clamp(0.0, 100.0),
        mem_threshold_percent: settings.mem_threshold_percent.clamp(0.0, 100.0),
        disk_activity_threshold_bps: settings
            .disk_activity_threshold_bps
            .clamp(0, u64::MAX),
        window_width: settings.window_width.clamp(100, 4096),
        window_height: settings.window_height.clamp(100, 4096),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_category_labels() {
        assert_eq!(ProcessCategory::User.label(), "User");
        assert_eq!(ProcessCategory::Background.label(), "Background");
        assert_eq!(ProcessCategory::System.label(), "System");
    }

    #[test]
    fn process_category_display() {
        assert_eq!(ProcessCategory::User.to_string(), "User");
        assert_eq!(ProcessCategory::Background.to_string(), "Background");
        assert_eq!(ProcessCategory::System.to_string(), "System");
    }

    #[test]
    fn override_source_display() {
        assert_eq!(OverrideSource::System.to_string(), "system");
        assert_eq!(OverrideSource::User.to_string(), "user");
    }

    #[test]
    fn alert_state_is_busy() {
        assert!(!AlertState::Normal.is_busy());
        assert!(AlertState::Busy.is_busy());
    }

    #[test]
    fn warning_message_returns_correct_messages() {
        assert_eq!(
            warning_message("Processor"),
            Some("Processors are very busy. Can you close some of these apps?")
        );
        assert_eq!(
            warning_message("Memory"),
            Some("Working memory is fully used. Can you close some of these apps?")
        );
        assert_eq!(
            warning_message("Storage"),
            Some("Data storage is very busy. Can you close some of these apps?")
        );
        assert_eq!(warning_message("Unknown"), None);
    }

    #[test]
    fn settings_defaults() {
        let s = Settings::default();
        assert_eq!(s.cpu_threshold_percent, 85.0);
        assert_eq!(s.mem_threshold_percent, 90.0);
        assert_eq!(s.disk_activity_threshold_bps, 50_000_000);
        assert_eq!(s.window_width, 900);
        assert_eq!(s.window_height, 600);
    }

    #[test]
    fn clamp_settings_clamps_thresholds_to_valid_range() {
        let s = Settings {
            cpu_threshold_percent: 150.0,
            mem_threshold_percent: -10.0,
            disk_activity_threshold_bps: u64::MAX,
            window_width: 10_000,
            window_height: 10_000,
        };
        let clamped = clamp_settings(&s);
        assert_eq!(clamped.cpu_threshold_percent, 100.0);
        assert_eq!(clamped.mem_threshold_percent, 0.0);
        assert_eq!(clamped.disk_activity_threshold_bps, u64::MAX);
        assert_eq!(clamped.window_width, 4096);
        assert_eq!(clamped.window_height, 4096);
    }

    #[test]
    fn clamp_settings_leaves_valid_settings_unchanged() {
        let s = Settings::default();
        let clamped = clamp_settings(&s);
        assert_eq!(clamped, s);
    }

    #[test]
    fn describe_top_process_browser_is_safe() {
        let (desc, safety) = describe_top_process("firefox", "/usr/bin/firefox");
        assert!(desc.contains("firefox"));
        assert!(desc.contains("browser"));
        assert_eq!(safety, "safe");
    }

    #[test]
    fn describe_top_process_system_is_unsafe() {
        let (_desc, safety) = describe_top_process("systemd", "/usr/lib/systemd/systemd");
        assert_eq!(safety, "unsafe");
    }

    #[test]
    fn describe_top_process_unknown_is_safe() {
        let (_desc, safety) = describe_top_process("someapp", "/usr/bin/someapp");
        assert_eq!(safety, "safe");
    }
}
