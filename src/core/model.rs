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
    /// User-editable display name (defaults to launch_identity if not set).
    pub display_name: Option<String>,
    /// Whether this app has been archived (merged into another app).
    pub archived: bool,
    /// The launch_identity of the app this was merged into (if archived).
    pub merged_into: Option<String>,
    /// Binary names that form this application (US-010). Multiple processes
    /// and binaries can belong to one application.
    pub binaries: Vec<String>,
}

/// Aggregated data for one segment of a pie chart.
#[derive(Debug, Clone)]
pub struct Segment {
    pub name: String,
    pub category: ProcessCategory,
    pub cpu_percent: f64,
    pub mem_percent: f64,
    pub disk_activity_bps: u64,
    /// Stable display colour (US-013). None = fall back to index palette.
    pub colour: Option<(f64, f64, f64)>,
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
    } else if lower.contains("systemd") || lower.contains("kernel") || lower.contains("kthreadd") {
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

/// Ring-buffer moving-average smoother for chart values.
///
/// Holds the last N samples and returns their mean. Used to smooth out
/// per-refresh jitter so chart values change gradually instead of flickering.
#[derive(Debug, Clone)]
pub struct Smoother {
    /// Maximum number of samples to keep (3–5, roughly 6–10 seconds at 2s refresh).
    window: usize,
    /// Circular buffer of recent samples.
    samples: Vec<f64>,
    /// Index of the next slot to overwrite.
    next: usize,
    /// Whether the buffer has been filled at least once.
    full: bool,
}

impl Smoother {
    pub fn new(window: usize) -> Self {
        Smoother {
            window,
            samples: vec![0.0; window],
            next: 0,
            full: false,
        }
    }

    /// Add a new sample and return the current moving average.
    /// Returns None until at least one sample has been added.
    pub fn push(&mut self, value: f64) -> Option<f64> {
        self.samples[self.next] = value;
        self.next = (self.next + 1) % self.window;
        if self.next == 0 {
            self.full = true;
        }
        let count = if self.full { self.window } else { self.next };
        if count == 0 {
            None
        } else {
            Some(self.samples[..count].iter().sum::<f64>() / count as f64)
        }
    }

    /// Number of samples collected so far.
    pub fn len(&self) -> usize {
        if self.full {
            self.window
        } else {
            self.next
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Data for one pie chart (Processor / Memory / Storage).
#[derive(Debug, Clone)]
pub struct PieChartData {
    pub title: String,
    pub description: String,
    pub segments: Vec<Segment>,
    /// Normalization factor for rendering: system capacity (100% for all charts;
    /// for Storage this is the auto-determined saturation threshold).
    /// Segments are drawn relative to this value, leaving empty space for unused capacity.
    pub total: f64,
    /// Raw instantaneous utilization (percent for CPU/Memory, bytes/sec for Storage).
    pub used_percent: f64,
    /// Smoothed utilization after moving-average filtering.
    /// None until the first sample has been collected (Looking state).
    pub smoothed_percent: Option<f64>,
    pub alert_state: AlertState,
    /// Index of the specific segment that triggered an alert (e.g. an app
    /// pinned to one core, "possibly stuck"). None = whole chart / generic.
    pub alert_segment: Option<usize>,
}

/// Default memory swap alert threshold (KB/s): comfortably above the 4 KiB
/// page granularity over a 2 s refresh (~2 KB/s per page).
pub const DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC: f64 = 50.0;

/// User-configurable thresholds for auto-launch.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    pub cpu_threshold_percent: f64,
    /// Memory is alerted when the (smoothed) swap activity rate reaches this
    /// threshold, in KB/s. Default chosen comfortably above the 4 KiB page
    /// granularity over one 2 s refresh (~2 KB/s per page).
    pub mem_swap_threshold_kb_per_sec: f64,
    pub window_width: i32,
    pub window_height: i32,
    /// Minimum font size for segment labels, in points. The system font size
    /// is clamped to this value so labels stay legible.
    pub minimum_font_size_points: f64,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            cpu_threshold_percent: 85.0,
            mem_swap_threshold_kb_per_sec: DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC,
            window_width: 900,
            window_height: 600,
            minimum_font_size_points: 12.0,
        }
    }
}

/// Recover the binary path portion from a launch identity (binary path,
/// optionally followed by profile arguments such as `--profile-directory=Work`
/// or Firefox `-P Work`). Such profile arguments always start with " -".
pub fn binary_path_from_identity(identity: &str) -> &str {
    match identity.find(" -") {
        Some(idx) => &identity[..idx],
        None => identity,
    }
}

/// Clamp all threshold values to valid ranges so invalid UI input cannot
/// break threshold evaluation.
pub fn clamp_settings(settings: &Settings) -> Settings {
    Settings {
        cpu_threshold_percent: settings.cpu_threshold_percent.clamp(0.0, 100.0),
        mem_swap_threshold_kb_per_sec: settings
            .mem_swap_threshold_kb_per_sec
            .clamp(0.0, 1_000_000.0),
        window_width: settings.window_width.clamp(100, 4096),
        window_height: settings.window_height.clamp(100, 4096),
        minimum_font_size_points: settings.minimum_font_size_points.clamp(6.0, 72.0),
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

/// Specific warning text for an alerted segment (US-011), e.g.
/// "Application x is using all of a processor. Possibly stuck."
/// Falls back to the generic chart warning when no specific segment is
/// flagged, or returns None when the chart is not alerted.
pub fn segment_warning(chart: &PieChartData) -> Option<String> {
    if !chart.alert_state.is_busy() {
        return None;
    }
    if let Some(idx) = chart.alert_segment {
        if let Some(seg) = chart.segments.get(idx) {
            let name = &seg.name;
            let msg = match chart.title.as_str() {
                "Processor" => format!(
                    "Application {} is using all of a processor. Possibly stuck.",
                    name
                ),
                "Memory" => format!(
                    "Application {} is using a lot of memory. Can you close it?",
                    name
                ),
                "Storage" => format!(
                    "Application {} is using a lot of storage activity. Can you close it?",
                    name
                ),
                _ => warning_message(&chart.title)?.to_string(),
            };
            return Some(msg);
        }
    }
    warning_message(&chart.title).map(|s| s.to_string())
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
    fn segment_warning_names_stuck_application() {
        let chart = PieChartData {
            title: "Processor".to_string(),
            description: "d".to_string(),
            segments: vec![Segment {
                name: "chrome".to_string(),
                category: ProcessCategory::User,
                cpu_percent: 25.0,
                mem_percent: 0.0,
                disk_activity_bps: 0,
                colour: None,
            }],
            total: 100.0,
            used_percent: 30.0,
            smoothed_percent: Some(30.0),
            alert_state: AlertState::Busy,
            alert_segment: Some(0),
        };
        assert_eq!(
            segment_warning(&chart).as_deref(),
            Some("Application chrome is using all of a processor. Possibly stuck.")
        );
    }

    #[test]
    fn segment_warning_falls_back_to_generic_when_no_segment() {
        let chart = PieChartData {
            title: "Memory".to_string(),
            description: "d".to_string(),
            segments: vec![],
            total: 100.0,
            used_percent: 95.0,
            smoothed_percent: Some(95.0),
            alert_state: AlertState::Busy,
            alert_segment: None,
        };
        assert_eq!(
            segment_warning(&chart).as_deref(),
            Some("Working memory is fully used. Can you close some of these apps?")
        );
    }

    #[test]
    fn segment_warning_none_when_normal() {
        let chart = PieChartData {
            title: "Processor".to_string(),
            description: "d".to_string(),
            segments: vec![],
            total: 100.0,
            used_percent: 10.0,
            smoothed_percent: Some(10.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        };
        assert_eq!(segment_warning(&chart), None);
    }

    #[test]
    fn settings_defaults() {
        let s = Settings::default();
        assert_eq!(s.cpu_threshold_percent, 85.0);
        assert_eq!(s.mem_swap_threshold_kb_per_sec, 50.0);
        assert_eq!(s.window_width, 900);
        assert_eq!(s.window_height, 600);
        assert_eq!(s.minimum_font_size_points, 12.0);
    }

    #[test]
    fn clamp_settings_clamps_thresholds_to_valid_range() {
        let s = Settings {
            cpu_threshold_percent: 150.0,
            mem_swap_threshold_kb_per_sec: -5.0,
            window_width: 10_000,
            window_height: 10_000,
            minimum_font_size_points: 3.0,
        };
        let clamped = clamp_settings(&s);
        assert_eq!(clamped.cpu_threshold_percent, 100.0);
        assert_eq!(clamped.mem_swap_threshold_kb_per_sec, 0.0);
        assert_eq!(clamped.window_width, 4096);
        assert_eq!(clamped.window_height, 4096);
        assert_eq!(clamped.minimum_font_size_points, 6.0);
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

    #[test]
    fn smoother_returns_none_before_first_sample() {
        let mut s = Smoother::new(3);
        assert!(s.is_empty());
        assert_eq!(s.len(), 0);
        // Before any sample, there is no average.
        // After the first push, we return that sample as the average.
        assert_eq!(s.push(10.0).unwrap(), 10.0);
        assert_eq!(s.len(), 1);
        assert!(!s.is_empty());
    }

    #[test]
    fn smoother_averages_samples() {
        let mut s = Smoother::new(3);
        assert_eq!(s.push(10.0).unwrap(), 10.0);
        assert!((s.push(20.0).unwrap() - 15.0).abs() < 0.01);
        assert!((s.push(30.0).unwrap() - 20.0).abs() < 0.01);
        assert_eq!(s.len(), 3);
        assert!(!s.is_empty());
    }

    #[test]
    fn smoother_wraps_around_window() {
        let mut s = Smoother::new(2);
        s.push(10.0);
        s.push(20.0);
        // Window full: oldest (10.0) replaced by 30.0 → mean = (20+30)/2 = 25
        assert!((s.push(30.0).unwrap() - 25.0).abs() < 0.01);
        // Oldest (20.0) replaced by 40.0 → mean = (30+40)/2 = 35
        assert!((s.push(40.0).unwrap() - 35.0).abs() < 0.01);
    }

    #[test]
    fn smoother_single_sample_window() {
        let mut s = Smoother::new(1);
        assert_eq!(s.push(5.0).unwrap(), 5.0);
        assert_eq!(s.push(99.0).unwrap(), 99.0);
    }
}
