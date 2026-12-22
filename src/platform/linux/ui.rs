use crate::core::db::DefinitionsDb;
use crate::core::model::{warning_message, AlertState, PieChartData, Settings};
use crate::platform::linux::proc::ProcessScanner;
use gtk4::{prelude::*, Application, ApplicationWindow, DrawingArea};
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct AppState {
    pub scanner: ProcessScanner,
    pub db: DefinitionsDb,
    pub settings: Rc<RefCell<Settings>>,
    pub charts: Rc<RefCell<Vec<PieChartData>>>,
    pub os: String,
}

pub fn run(app_state: Rc<RefCell<AppState>>) {
    let app = Application::builder()
        .application_id("com.why-slow.app")
        .build();

    app.connect_activate(move |app| {
        let state = app_state.clone();
        build_ui(app, state);
    });

    app.run();
}

fn build_ui(app: &Application, state: Rc<RefCell<AppState>>) {
    let window = ApplicationWindow::builder()
        .application(app)
        .title("Why Slow")
        .default_width(state.borrow().settings.borrow().window_width)
        .default_height(state.borrow().settings.borrow().window_height)
        .build();

    let box_ = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();

    let header = gtk4::Label::builder()
        .halign(gtk4::Align::Start)
        .build();
    header.set_markup("<span size=\"x-large\" weight=\"bold\">Why Slow</span>");
    box_.append(&header);

    let subtitle = gtk4::Label::builder()
        .label("Where are your compute resources going?")
        .halign(gtk4::Align::Start)
        .margin_bottom(8)
        .build();
    box_.append(&subtitle);

    let charts_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .hexpand(true)
        .vexpand(true)
        .build();

    let state_p = state.clone();
    let processor = make_chart_column("Processor", "Processor means how hard the computer's brain is working", state_p);
    let state_m = state.clone();
    let memory = make_chart_column("Memory", "Memory means how much working space apps are using right now", state_m);
    let state_s = state.clone();
    let storage = make_chart_column("Storage", "Storage means how much disk space is being used", state_s);

    charts_box.append(&processor);
    charts_box.append(&memory);
    charts_box.append(&storage);
    box_.append(&charts_box);

    let warn_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .margin_top(6)
        .build();
    let state_wp = state.clone();
    let warn_processor = make_warn_label("Processor", state_wp);
    let state_wm = state.clone();
    let warn_memory = make_warn_label("Memory", state_wm);
    let state_ws = state.clone();
    let warn_storage = make_warn_label("Storage", state_ws);
    warn_box.append(&warn_processor);
    warn_box.append(&warn_memory);
    warn_box.append(&warn_storage);
    box_.append(&warn_box);

    let status = gtk4::Label::builder()
        .label("Refreshing…")
        .halign(gtk4::Align::Start)
        .margin_top(6)
        .build();
    box_.append(&status);

    window.set_child(Some(&box_));
    window.present();

    let state_r = state.clone();
    let status_r = status.clone();
    let proc_area = drawing_area_of(&processor);
    let mem_area = drawing_area_of(&memory);
    let stor_area = drawing_area_of(&storage);
    let wp_r = warn_processor.clone();
    let wm_r = warn_memory.clone();
    let ws_r = warn_storage.clone();

    glib::timeout_add_seconds_local(2, move || {
        let mut state = state_r.borrow_mut();
        rebuild_charts(&mut state);
        {
            let charts = state.charts.borrow();
            update_warn(&wp_r, &charts[0]);
            update_warn(&wm_r, &charts[1]);
            update_warn(&ws_r, &charts[2]);
        }
        drop(state);
        status_r.set_label("Refreshed");
        proc_area.queue_draw();
        mem_area.queue_draw();
        stor_area.queue_draw();
        glib::ControlFlow::Continue
    });
}

fn drawing_area_of(column: &gtk4::Box) -> DrawingArea {
    column.last_child().unwrap().clone().downcast::<DrawingArea>().unwrap()
}

fn make_chart_column(
    title: &str,
    description: &str,
    state: Rc<RefCell<AppState>>,
) -> gtk4::Box {
    let area = DrawingArea::builder()
        .width_request(280)
        .height_request(280)
        .hexpand(true)
        .vexpand(true)
        .build();

    let title_s = title.to_string();
    let desc_s = description.to_string();
    area.set_draw_func(move |_area, cr, width, height| {
        let state = state.borrow();
        let charts = state.charts.borrow();
        let chart = charts.iter().find(|c| c.title == title_s);
        if let Some(chart) = chart {
            draw_pie_chart(cr, width as f64, height as f64, chart);
        } else {
            draw_placeholder(cr, width as f64, height as f64, &title_s);
        }
    });

    let title_label = gtk4::Label::builder()
        .label(title)
        .halign(gtk4::Align::Center)
        .margin_bottom(4)
        .build();
    title_label.set_markup(&format!("<span size=\"large\" weight=\"bold\">{}</span>", title));

    let desc_label = gtk4::Label::builder()
        .label(desc_s)
        .halign(gtk4::Align::Center)
        .margin_bottom(6)
        .wrap(true)
        .width_chars(22)
        .build();
    desc_label.set_opacity(0.7);

    let column = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .vexpand(true)
        .build();
    column.append(&title_label);
    column.append(&desc_label);
    column.append(&area);
    column
}

fn make_warn_label(title: &str, state: Rc<RefCell<AppState>>) -> gtk4::Label {
    let label = gtk4::Label::builder()
        .label("")
        .halign(gtk4::Align::Center)
        .wrap(true)
        .width_chars(22)
        .build();
    let label_clone = label.clone();
    let title_s = title.to_string();
    let state_c = state.clone();
    glib::timeout_add_seconds_local(2, move || {
        let state = state_c.borrow();
        let charts = state.charts.borrow();
        let chart = charts.iter().find(|c| c.title == title_s);
        let busy = chart.map_or(false, |c| c.alert_state.is_busy());
        drop(charts);
        drop(state);
        if busy {
            if let Some(msg) = warning_message(&title_s) {
                label_clone.set_markup(&format!("<span color=\"red\" weight=\"bold\">{}</span>", msg));
            }
        } else {
            label_clone.set_label("");
        }
        glib::ControlFlow::Continue
    });
    label
}

fn update_warn(label: &gtk4::Label, chart: &PieChartData) {
    if chart.alert_state.is_busy() {
        if let Some(msg) = warning_message(&chart.title) {
            label.set_markup(&format!("<span color=\"red\" weight=\"bold\">{}</span>", msg));
        }
    } else {
        label.set_label("");
    }
}

fn rebuild_charts(state: &mut AppState) {
    use crate::core::categorize::categorize;
    use crate::core::evaluate::evaluate;
    let allocations = match state.db.load_allocations(&state.os) {
        Ok(a) => a,
        Err(_) => Vec::new(),
    };
    let processes = state.scanner.scan();

    let mut sys_cpu = 0.0f64;
    let mut bg_cpu = 0.0f64;
    let mut sys_mem = 0u64;
    let mut bg_mem = 0u64;
    let mut sys_disk = 0u64;
    let mut bg_disk = 0u64;

    // Aggregate user processes by app (binary basename) so that dozens of
    // helper processes do not each become their own slice.
    let mut user_apps: HashMap<String, (f64, u64, u64)> = HashMap::new();

    let total_disk_bps: u64 = processes
        .iter()
        .map(|p| p.disk_read_bytes_per_sec + p.disk_write_bytes_per_sec)
        .sum();
    let total_used_mem_kb: u64 = processes.iter().map(|p| p.rss_kb).sum();
    let (mem_total_kb, mem_available_kb) = crate::platform::linux::proc::read_system_memory_kb();
    // Fall back to observed usage if /proc/meminfo is unavailable.
    let mem_denom_kb = if mem_total_kb > 0 { mem_total_kb } else { total_used_mem_kb };

    for proc in &processes {
        let cat = categorize(proc, &allocations, &state.os);
        let disk = proc.disk_read_bytes_per_sec + proc.disk_write_bytes_per_sec;
        match cat {
            crate::core::model::ProcessCategory::System => {
                sys_cpu += proc.cpu_percent;
                sys_mem += proc.rss_kb;
                sys_disk += disk;
            }
            crate::core::model::ProcessCategory::Background => {
                bg_cpu += proc.cpu_percent;
                bg_mem += proc.rss_kb;
                bg_disk += disk;
            }
            crate::core::model::ProcessCategory::User => {
                let app = app_label(&proc.binary_path);
                let entry = user_apps.entry(app).or_insert((0.0, 0, 0));
                entry.0 += proc.cpu_percent;
                entry.1 += proc.rss_kb;
                entry.2 += disk;
            }
        }
    }

    let mut user_apps: Vec<(String, f64, u64, u64)> = user_apps
        .into_iter()
        .map(|(name, (cpu, mem, disk))| (name, cpu, mem, disk))
        .collect();
    // Per stories.md, every user app is its own segment. Order by CPU so the
    // heaviest apps are drawn first; the pie itself is order-independent.
    user_apps.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    let user_proc: Vec<(String, f64)> =
        user_apps.iter().map(|(n, c, _, _)| (n.clone(), *c)).collect();
    // Memory is expressed as a percentage of total system RAM.
    let user_mem: Vec<(String, f64, u64)> = user_apps
        .iter()
        .map(|(n, _, m, _)| {
            let pct = if mem_denom_kb > 0 { (*m as f64 / mem_denom_kb as f64) * 100.0 } else { 0.0 };
            (n.clone(), pct, *m)
        })
        .collect();
    let user_disk: Vec<(String, u64)> =
        user_apps.iter().map(|(n, _, _, d)| (n.clone(), *d)).collect();

    let total_cpu: f64 = processes.iter().map(|p| p.cpu_percent).sum();

    let mut charts = state.charts.borrow_mut();
    charts.clear();
    charts.push(PieChartData {
        title: "Processor".into(),
        description: "Processor means how hard the computer's brain is working".into(),
        segments: build_segments(&user_proc, sys_cpu, bg_cpu, total_cpu),
        total: total_cpu,
        alert_state: AlertState::Normal,
    });
    // Show what fraction of physical RAM is in use. Summing per-process RSS
    // double-counts shared pages and can exceed physical RAM, so use the
    // kernel's own accounting: MemTotal - MemAvailable.
    let mem_used_pct = if mem_denom_kb > 0 && mem_total_kb > 0 {
        (((mem_total_kb - mem_available_kb.min(mem_total_kb)) as f64 / mem_total_kb as f64) * 100.0)
            .clamp(0.0, 100.0)
    } else {
        0.0
    };
    charts.push(PieChartData {
        title: "Memory".into(),
        description: "Memory means how much working space apps are using right now".into(),
        segments: build_mem_segments(&user_mem, sys_mem as f64, bg_mem as f64, mem_denom_kb),
        total: mem_used_pct,
        alert_state: AlertState::Normal,
    });
    charts.push(PieChartData {
        title: "Storage".into(),
        description: "Storage means how much disk space is being used".into(),
        segments: build_disk_segments(&user_disk, sys_disk as f64, bg_disk as f64, total_disk_bps as f64),
        total: total_disk_bps as f64,
        alert_state: AlertState::Normal,
    });
    evaluate(&mut charts, &state.settings.borrow());
}

/// Friendly app label: the executable's file name.
fn app_label(binary_path: &str) -> String {
    std::path::Path::new(binary_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| binary_path.to_string())
}

fn build_segments(user: &[(String, f64)], sys: f64, bg: f64, _total: f64) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if sys > 0.0 {
        out.push(make_seg("System", crate::core::model::ProcessCategory::System, sys, 0.0, 0));
    }
    if bg > 0.0 {
        out.push(make_seg("Background processes", crate::core::model::ProcessCategory::Background, bg, 0.0, 0));
    }
    for (name, cpu) in user {
        out.push(make_seg(name, crate::core::model::ProcessCategory::User, *cpu, 0.0, 0));
    }
    out
}

fn build_mem_segments(user: &[(String, f64, u64)], sys: f64, bg: f64, total_kb: u64) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if total_kb > 0 {
        if sys > 0.0 {
            let pct = (sys / total_kb as f64) * 100.0;
            out.push(make_seg("System", crate::core::model::ProcessCategory::System, 0.0, pct, 0));
        }
        if bg > 0.0 {
            let pct = (bg / total_kb as f64) * 100.0;
            out.push(make_seg("Background processes", crate::core::model::ProcessCategory::Background, 0.0, pct, 0));
        }
    }
    for (name, pct, _) in user {
        out.push(make_seg(name, crate::core::model::ProcessCategory::User, 0.0, *pct, 0));
    }
    out
}

fn build_disk_segments(user: &[(String, u64)], sys: f64, bg: f64, total: f64) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if total > 0.0 {
        if sys > 0.0 {
            let pct = (sys / total) * 100.0;
            out.push(make_seg("System", crate::core::model::ProcessCategory::System, 0.0, 0.0, pct as u64));
        }
        if bg > 0.0 {
            let pct = (bg / total) * 100.0;
            out.push(make_seg("Background processes", crate::core::model::ProcessCategory::Background, 0.0, 0.0, pct as u64));
        }
    }
    for (name, bps) in user {
        let pct = if total > 0.0 { (*bps as f64 / total) * 100.0 } else { 0.0 };
        out.push(make_seg(name, crate::core::model::ProcessCategory::User, 0.0, 0.0, pct as u64));
    }
    out
}

fn make_seg(name: &str, cat: crate::core::model::ProcessCategory, cpu: f64, mem: f64, disk: u64) -> crate::core::model::Segment {
    crate::core::model::Segment {
        name: name.to_string(),
        category: cat,
        cpu_percent: cpu,
        mem_percent: mem,
        disk_activity_bps: disk,
    }
}

fn draw_pie_chart(cr: &cairo::Context, width: f64, height: f64, chart: &PieChartData) {
    let center_x = width / 2.0;
    let center_y = height / 2.0 - 8.0;
    let radius = width.min(height) * 0.32;

    let colors: &[(f64, f64, f64)] = &[
        (0.20, 0.60, 1.00),
        (0.30, 0.75, 0.30),
        (0.80, 0.40, 0.90),
        (1.00, 0.65, 0.00),
        (0.60, 0.40, 0.90),
        (0.05, 0.70, 0.90),
        (0.90, 0.20, 0.20),
        (0.90, 0.70, 0.00),
    ];

    let total: f64 = match chart.title.as_str() {
        "Memory" => chart.segments.iter().map(|s| s.mem_percent).sum(),
        "Storage" => chart.segments.iter().map(|s| s.disk_activity_bps as f64).sum(),
        _ => chart.segments.iter().map(|s| s.cpu_percent).sum(),
    };
    if total <= 0.0 {
        draw_placeholder(cr, width, height, &chart.title);
        return;
    }

    let mut start_angle = -std::f64::consts::PI / 2.0;
    for (i, seg) in chart.segments.iter().enumerate() {
        let value = match chart.title.as_str() {
            "Memory" => seg.mem_percent,
            "Storage" => seg.disk_activity_bps as f64,
            _ => seg.cpu_percent,
        };
        let sweep = (value / total) * 2.0 * std::f64::consts::PI;
        if sweep <= 0.0 {
            continue;
        }
        let (r, g, b) = colors[i % colors.len()];
        cr.set_source_rgb(r, g, b);
        // A pie wedge needs an explicit line to the centre and a close_path;
        // arc() alone only traces the outer edge, producing a floating arc.
        cr.move_to(center_x, center_y);
        cr.arc(center_x, center_y, radius, start_angle, start_angle + sweep);
        cr.close_path();
        let _ = cr.fill();
        start_angle += sweep;
    }

    let mut start_angle = -std::f64::consts::PI / 2.0;
    for seg in chart.segments.iter() {
        let value = match chart.title.as_str() {
            "Memory" => seg.mem_percent,
            "Storage" => seg.disk_activity_bps as f64,
            _ => seg.cpu_percent,
        };
        let sweep = (value / total) * 2.0 * std::f64::consts::PI;
        // Skip tiny slices: their labels would overlap into an unreadable mess.
        if sweep < 0.18 {
            start_angle += sweep;
            continue;
        }
        let mid = start_angle + sweep / 2.0;
        let lx = center_x + (radius + 14.0) * mid.cos();
        let ly = center_y + (radius + 14.0) * mid.sin();
        cr.set_source_rgb(0.15, 0.15, 0.15);
        cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
        cr.set_font_size(10.0);
        let label = short_name(&seg.name);
        let extents = cr.text_extents(&label).expect("text extents");
        let w = extents.width();
        let h = extents.height();
        cr.move_to(lx - w / 2.0, ly + h / 4.0);
        let _ = cr.show_text(&label);
        start_angle += sweep;
    }
}

/// Short, human-readable label for a segment: the executable's file name,
/// truncated so long paths/args do not overlap across the pie.
fn short_name(name: &str) -> String {
    let base = std::path::Path::new(name)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| name.to_string());
    if base.chars().count() > 16 {
        let truncated: String = base.chars().take(14).collect();
        format!("{}…", truncated)
    } else {
        base
    }
}

fn draw_placeholder(cr: &cairo::Context, width: f64, height: f64, title: &str) {
    cr.set_source_rgb(0.82, 0.82, 0.82);
    let _ = cr.arc(width / 2.0, height / 2.0 - 8.0, width.min(height) * 0.28, 0.0, 2.0 * std::f64::consts::PI);
    let _ = cr.fill();
    cr.set_source_rgb(0.45, 0.45, 0.45);
    cr.select_font_face("Sans", cairo::FontSlant::Normal, cairo::FontWeight::Normal);
    cr.set_font_size(13.0);
    let extents = cr.text_extents(title).expect("text extents");
    let w = extents.width();
    let h = extents.height();
    cr.move_to(width / 2.0 - w / 2.0, height / 2.0 - 8.0 + h / 4.0);
    let _ = cr.show_text(title);
}
