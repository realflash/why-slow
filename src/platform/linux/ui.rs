use crate::core::db::DefinitionsDb;
use crate::core::model::{
    warning_message, AlertState, PieChartData, ProcessCategory, Settings, Smoother, TopProcessInfo,
};
use crate::platform::linux::proc::ProcessScanner;
use gdk4 as gdk;
use gtk4::{
    prelude::*, Application, ApplicationWindow, ButtonsType, DrawingArea, GestureClick,
    MessageDialog, MessageType, ResponseType,
};
use libc;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

pub struct AppState {
    pub scanner: ProcessScanner,
    pub db: DefinitionsDb,
    pub settings: Rc<RefCell<Settings>>,
    pub charts: Rc<RefCell<Vec<PieChartData>>>,
    pub os: String,
    pub right_click_target: Rc<RefCell<Option<(String, String, String)>>>,
    pub segment_identities: Rc<RefCell<HashMap<(String, String), String>>>,
    pub top_process: Rc<RefCell<Option<TopProcessInfo>>>,
    pub smoothers: Rc<RefCell<HashMap<String, Smoother>>>,
    /// Which chart is expanded in drilldown view (None = three-pie view).
    pub drilldown_target: Rc<RefCell<Option<String>>>,
    /// Whether data collection is paused (frozen on last average).
    pub paused: Rc<RefCell<bool>>,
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

    // CSS for alert tiles: pink background when a resource chart is busy.
    let css = gtk4::CssProvider::new();
    css.load_from_data(
        ".alert-tile { background-color: rgba(1.0, 0.85, 0.85, 0.6); border-radius: 6px; }\n\
         .menubar { background: transparent; padding: 0; margin: 0; }\n\
         button.menubar-item, menubutton.menubar-item { padding: 2px 8px; margin: 0; border: none; background: none; box-shadow: none; min-height: 0; min-width: 0; }\n\
         menubutton.menubar-item:hover { background: #cde; }\n\
         menubutton.menubar-item arrow { -gtk-icon-source: none; opacity: 0; min-width: 0; min-height: 0; padding: 0; margin: 0; }\n\
         menubutton.menubar-item image.arrow, menubutton.menubar-item .arrow { -gtk-icon-source: none; opacity: 0; min-width: 0; min-height: 0; padding: 0; margin: 0; }\n\
         menubutton.menubar-item > box { padding: 0; margin: 0; }\n\
         menubutton.menubar-item button { border: none; background: none; box-shadow: none; padding: 2px 8px; margin: 0; min-height: 0; min-width: 0; }",
    );
    gtk4::StyleContext::add_provider_for_display(
        &gdk::Display::default().expect("display"),
        &css,
        gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION,
    );

    let outer = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(0)
        .margin_top(0)
        .margin_bottom(0)
        .margin_start(0)
        .margin_end(0)
        .build();

    let box_ = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(12)
        .vexpand(true)
        .margin_top(12)
        .margin_bottom(12)
        .margin_start(12)
        .margin_end(12)
        .build();

    let header = gtk4::Label::builder().halign(gtk4::Align::Start).build();
    header.set_markup("<span size=\"x-large\" weight=\"bold\">Why Slow</span>");
    box_.append(&header);

    let subtitle = gtk4::Label::builder()
        .label("Where are your compute resources going?")
        .halign(gtk4::Align::Start)
        .margin_bottom(8)
        .build();
    box_.append(&subtitle);

    // Traditional menu bar built from Gio.MenuModel menus: each top-level
    // menu is a MenuButton whose popover is a PopoverMenu backed by a
    // gio::Menu, with items bound to app-level actions.
    // Sits at the very top of the window (0px from the top edge).
    let menu_bar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(0)
        .halign(gtk4::Align::Fill)
        .margin_top(0)
        .margin_bottom(0)
        .margin_start(0)
        .margin_end(0)
        .build();
    menu_bar.add_css_class("menubar");
    outer.append(&menu_bar);

    // Pause/Resume toggle button (created now so menu items can update its label).
    // Uses an icon + text label, and is placed centre-bottom of the window.
    let pause_state = state.clone();
    let pause_icon = gtk4::Image::from_icon_name("media-playback-pause-symbolic");
    let pause_label = gtk4::Label::new(Some("Pause"));
    let pause_content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .halign(gtk4::Align::Center)
        .build();
    pause_content.append(&pause_icon);
    pause_content.append(&pause_label);
    let pause_btn = gtk4::Button::builder()
        .halign(gtk4::Align::Center)
        .margin_top(6)
        .margin_bottom(12)
        .build();
    pause_btn.set_child(Some(&pause_content));
    let pause_icon_for_menu = pause_icon.clone();
    let pause_label_for_menu = pause_label.clone();
    let pause_btn_clone = pause_btn.clone();
    let pause_icon_clone = pause_icon.clone();
    let pause_label_clone = pause_label.clone();
    pause_btn.connect_clicked(move |_| {
        let mut st = pause_state.borrow_mut();
        let currently_paused = *st.paused.borrow();
        *st.paused.borrow_mut() = !currently_paused;
        let new_label = if !currently_paused { "Resume" } else { "Pause" };
        let new_icon = if !currently_paused {
            "media-playback-start-symbolic"
        } else {
            "media-playback-pause-symbolic"
        };
        pause_icon_clone.set_icon_name(Some(new_icon));
        pause_label_clone.set_label(new_label);
    });

    let make_menu_button = |label: &str, menu: &gtk4::gio::Menu| -> gtk4::MenuButton {
        let popover = gtk4::PopoverMenu::from_model(Some(menu));
        let mb = gtk4::MenuButton::new();
        mb.set_label(label);
        mb.set_popover(Some(&popover));
        mb.set_has_frame(false);
        mb.add_css_class("menubar-item");
        mb
    };

    // File menu.
    let file_quit_window = window.clone();
    let file_quit_action = gtk4::gio::SimpleAction::new("quit", None);
    let file_quit_window_c = file_quit_window.clone();
    file_quit_action.connect_activate(move |_, _| {
        file_quit_window_c.close();
    });
    app.add_action(&file_quit_action);
    let file_menu = gtk4::gio::Menu::new();
    file_menu.append(Some("Quit"), Some("app.quit"));
    menu_bar.append(&make_menu_button("File", &file_menu));

    // View menu.
    let view_pause_state = state.clone();
    let view_pause_icon = pause_icon_for_menu.clone();
    let view_pause_label = pause_label_for_menu.clone();
    let view_pause_action = gtk4::gio::SimpleAction::new("pause-resume", None);
    view_pause_action.connect_activate(move |_, _| {
        let mut st = view_pause_state.borrow_mut();
        let currently_paused = *st.paused.borrow();
        *st.paused.borrow_mut() = !currently_paused;
        let new_label = if !currently_paused { "Resume" } else { "Pause" };
        let new_icon = if !currently_paused {
            "media-playback-start-symbolic"
        } else {
            "media-playback-pause-symbolic"
        };
        view_pause_icon.set_icon_name(Some(new_icon));
        view_pause_label.set_label(new_label);
    });
    app.add_action(&view_pause_action);
    let view_menu = gtk4::gio::Menu::new();
    view_menu.append(Some("Pause / Resume"), Some("app.pause-resume"));
    menu_bar.append(&make_menu_button("View", &view_menu));

    // Settings menu.
    let settings_state = state.clone();
    let settings_action = gtk4::gio::SimpleAction::new("settings", None);
    settings_action.connect_activate(move |_, _| {
        show_settings_dialog(&settings_state);
    });
    app.add_action(&settings_action);

    let alloc_state = state.clone();
    let alloc_action = gtk4::gio::SimpleAction::new("manage-allocations", None);
    alloc_action.connect_activate(move |_, _| {
        show_allocation_manager(&alloc_state);
    });
    app.add_action(&alloc_action);
    let settings_menu = gtk4::gio::Menu::new();
    settings_menu.append(Some("Settings"), Some("app.settings"));
    settings_menu.append(Some("Manage Allocations"), Some("app.manage-allocations"));
    menu_bar.append(&make_menu_button("Settings", &settings_menu));

    // Help menu.
    let help_state = state.clone();
    let about_action = gtk4::gio::SimpleAction::new("about", None);
    about_action.connect_activate(move |_, _| {
        show_about_dialog(&help_state);
    });
    app.add_action(&about_action);
    let help_menu = gtk4::gio::Menu::new();
    help_menu.append(Some("About"), Some("app.about"));
    menu_bar.append(&make_menu_button("Help", &help_menu));

    // Pause/Resume toggle button: placed centre-bottom of the window.
    // (Appended to `outer` after the content box, below.)

    let end_btn = gtk4::Button::with_label("End Top Process");
    end_btn.set_halign(gtk4::Align::Start);
    end_btn.set_sensitive(false);
    let end_state = state.clone();
    end_btn.connect_clicked(move |_| {
        show_end_process_confirmation(&end_state);
    });
    box_.append(&end_btn);

    // Store end button ref so rebuild_charts can enable/disable it.
    let end_btn_clone = end_btn.clone();
    let end_state_cb = state.clone();
    glib::timeout_add_seconds_local(2, move || {
        let state = end_state_cb.borrow();
        let has_top = state.top_process.borrow().is_some();
        drop(state);
        end_btn_clone.set_sensitive(has_top);
        glib::ControlFlow::Continue
    });

    let charts_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .hexpand(true)
        .vexpand(true)
        .build();

    let state_p = state.clone();
    let processor = make_chart_column(
        "Processor",
        "Does the work your applications request. Apps share processors.",
        state_p,
    );
    let state_m = state.clone();
    let memory = make_chart_column(
        "Memory",
        "Working memory in use. Apps share memory.",
        state_m,
    );
    let state_s = state.clone();
    let storage = make_chart_column(
        "Storage",
        "How busy your storage devices are saving and loading data. Apps share storage device(s).",
        state_s,
    );

    charts_box.append(&processor);
    charts_box.append(&memory);
    charts_box.append(&storage);
    box_.append(&charts_box);

    // Close/return button for drilldown view (hidden by default).
    let close_drill_btn = gtk4::Button::with_label("Return to all charts");
    close_drill_btn.set_halign(gtk4::Align::Start);
    let close_state = state.clone();
    close_drill_btn.connect_clicked(move |_| {
        close_state
            .borrow_mut()
            .drilldown_target
            .borrow_mut()
            .take();
    });
    close_drill_btn.set_visible(false);
    box_.append(&close_drill_btn);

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

    outer.append(&box_);
    outer.append(&pause_btn);
    window.set_child(Some(&outer));
    window.present();

    let state_r = state.clone();
    let proc_area = drawing_area_of(&processor);
    let mem_area = drawing_area_of(&memory);
    let stor_area = drawing_area_of(&storage);
    let processor_col = processor.clone();
    let memory_col = memory.clone();
    let storage_col = storage.clone();
    let close_btn = close_drill_btn.clone();
    let wp_r = warn_processor.clone();
    let wm_r = warn_memory.clone();
    let ws_r = warn_storage.clone();

    glib::timeout_add_seconds_local(2, move || {
        let mut state = state_r.borrow_mut();
        if !*state.paused.borrow() {
            rebuild_charts(&mut state);
            {
                let charts = state.charts.borrow();
                update_warn(&wp_r, &charts[0]);
                update_warn(&wm_r, &charts[1]);
                update_warn(&ws_r, &charts[2]);
            }
        }
        // Update drilldown visibility regardless of pause state.
        let target = state.drilldown_target.borrow().clone();
        drop(state);
        processor_col.set_visible(target.as_ref().map_or(true, |t| t == "Processor"));
        memory_col.set_visible(target.as_ref().map_or(true, |t| t == "Memory"));
        storage_col.set_visible(target.as_ref().map_or(true, |t| t == "Storage"));
        close_btn.set_visible(target.is_some());
        // When expanded, make the visible chart fill available space.
        if let Some(ref t) = target {
            // Reset all to normal size first.
            proc_area.set_width_request(280);
            proc_area.set_height_request(280);
            mem_area.set_width_request(280);
            mem_area.set_height_request(280);
            stor_area.set_width_request(280);
            stor_area.set_height_request(280);
            // Expand the target chart.
            match t.as_str() {
                "Processor" => {
                    proc_area.set_width_request(600);
                    proc_area.set_height_request(600);
                }
                "Memory" => {
                    mem_area.set_width_request(600);
                    mem_area.set_height_request(600);
                }
                "Storage" => {
                    stor_area.set_width_request(600);
                    stor_area.set_height_request(600);
                }
                _ => {}
            }
        } else {
            proc_area.set_width_request(280);
            proc_area.set_height_request(280);
            mem_area.set_width_request(280);
            mem_area.set_height_request(280);
            stor_area.set_width_request(280);
            stor_area.set_height_request(280);
        }
        proc_area.queue_draw();
        mem_area.queue_draw();
        stor_area.queue_draw();

        // Toggle pink alert-tile CSS class on each chart column.
        let state_guard = state_r.borrow();
        let charts = state_guard.charts.borrow();
        for (col, chart) in [
            (&processor_col, &charts[0]),
            (&memory_col, &charts[1]),
            (&storage_col, &charts[2]),
        ] {
            if chart.alert_state.is_busy() {
                col.style_context().add_class("alert-tile");
            } else {
                col.style_context().remove_class("alert-tile");
            }
        }
        drop(charts);
        drop(state_guard);

        glib::ControlFlow::Continue
    });
}

fn drawing_area_of(column: &gtk4::Box) -> DrawingArea {
    column
        .last_child()
        .unwrap()
        .clone()
        .downcast::<DrawingArea>()
        .unwrap()
}

fn make_chart_column(title: &str, description: &str, state: Rc<RefCell<AppState>>) -> gtk4::Box {
    let area = DrawingArea::builder()
        .width_request(280)
        .height_request(280)
        .hexpand(true)
        .vexpand(true)
        .build();

    let title_s = title.to_string();
    let desc_s = description.to_string();
    let draw_state = state.clone();
    let draw_title = title_s.clone();
    area.set_draw_func(move |_area, cr, width, height| {
        let state = draw_state.borrow();
        let charts = state.charts.borrow();
        let chart = charts.iter().find(|c| c.title == draw_title);
        if let Some(chart) = chart {
            draw_pie_chart(cr, width as f64, height as f64, chart);
        } else {
            draw_placeholder(cr, width as f64, height as f64, &draw_title);
        }
    });

    // Click (left or right) on the pie toggles drilldown view for this chart.
    let click_state = state.clone();
    let click_title = title_s.clone();
    let click = GestureClick::new();
    click.connect_pressed(move |_gesture, _n_press, _x, _y| {
        let mut state = click_state.borrow_mut();
        let current = state.drilldown_target.borrow().clone();
        *state.drilldown_target.borrow_mut() = if current.as_ref() == Some(&click_title) {
            None
        } else {
            Some(click_title.clone())
        };
    });
    area.add_controller(click);

    let title_label = gtk4::Label::builder()
        .label(title)
        .halign(gtk4::Align::Center)
        .margin_bottom(4)
        .build();
    title_label.set_markup(&format!(
        "<span size=\"large\" weight=\"bold\">{}</span>",
        title
    ));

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
                label_clone.set_markup(&format!(
                    "<span color=\"red\" weight=\"bold\">{}</span>",
                    msg
                ));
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
            label.set_markup(&format!(
                "<span color=\"red\" weight=\"bold\">{}</span>",
                msg
            ));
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

    // Aggregate user processes by launch_identity so that separately-launched
    // profiles (e.g. Chrome work/personal) stay as distinct segments.
    let mut user_apps: HashMap<String, (String, f64, u64, u64)> = HashMap::new();
    // (chart_title, segment_name) -> launch_identity, for right-click context menu.
    let mut segment_identities: HashMap<(String, String), String> = HashMap::new();

    let total_disk_bps: u64 = processes
        .iter()
        .map(|p| p.disk_read_bytes_per_sec + p.disk_write_bytes_per_sec)
        .sum();
    let total_used_mem_kb: u64 = processes.iter().map(|p| p.rss_kb).sum();
    let (mem_total_kb, mem_available_kb) = crate::platform::linux::proc::read_system_memory_kb();
    // Fall back to observed usage if /proc/meminfo is unavailable.
    let mem_denom_kb = if mem_total_kb > 0 {
        mem_total_kb
    } else {
        total_used_mem_kb
    };

    for proc in &processes {
        let cat = categorize(proc, &allocations, &state.os);
        let disk = proc.disk_read_bytes_per_sec + proc.disk_write_bytes_per_sec;
        let app_name = app_label(&proc.binary_path);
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
                let entry = user_apps.entry(proc.launch_identity.clone()).or_insert((
                    app_name.clone(),
                    0.0,
                    0,
                    0,
                ));
                entry.1 += proc.cpu_percent;
                entry.2 += proc.rss_kb;
                entry.3 += disk;
            }
        }
    }

    let mut user_apps: Vec<(String, String, f64, u64, u64)> = user_apps
        .into_iter()
        .map(|(li, (name, cpu, mem, disk))| (li, name, cpu, mem, disk))
        .collect();
    // Per stories.md, every user app is its own segment. Order by CPU so the
    // heaviest apps are drawn first; the pie itself is order-independent.
    user_apps.sort_by(|a, b| b.2.partial_cmp(&a.2).unwrap_or(std::cmp::Ordering::Equal));

    // Identify the single top user process (by CPU) so it can be ended.
    let mut top_process: Option<TopProcessInfo> = None;
    for proc in &processes {
        if categorize(proc, &allocations, &state.os) != ProcessCategory::User {
            continue;
        }
        let candidate = TopProcessInfo {
            pid: proc.pid,
            name: app_label(&proc.binary_path),
            binary_path: proc.binary_path.clone(),
            cpu_percent: proc.cpu_percent,
            rss_kb: proc.rss_kb,
        };
        let replace = top_process
            .as_ref()
            .map_or(true, |cur| proc.cpu_percent > cur.cpu_percent);
        if replace {
            top_process = Some(candidate);
        }
    }
    *state.top_process.borrow_mut() = top_process;

    // Record segment -> launch_identity mapping for context menu hit-testing.
    for (li, name, _, _, _) in &user_apps {
        segment_identities.insert(("Processor".to_string(), name.clone()), li.clone());
        segment_identities.insert(("Memory".to_string(), name.clone()), li.clone());
        segment_identities.insert(("Storage".to_string(), name.clone()), li.clone());
    }

    let user_proc: Vec<(String, f64)> = user_apps
        .iter()
        .map(|(_, n, c, _, _)| (n.clone(), *c))
        .collect();
    // Memory is expressed as a percentage of total system RAM.
    let user_mem: Vec<(String, f64, u64)> = user_apps
        .iter()
        .map(|(_, n, _, m, _)| {
            let pct = if mem_denom_kb > 0 {
                (*m as f64 / mem_denom_kb as f64) * 100.0
            } else {
                0.0
            };
            (n.clone(), pct, *m)
        })
        .collect();
    let user_disk: Vec<(String, u64)> = user_apps
        .iter()
        .map(|(_, n, _, _, d)| (n.clone(), *d))
        .collect();

    let total_cpu: f64 = processes.iter().map(|p| p.cpu_percent).sum();

    let mut charts = state.charts.borrow_mut();
    charts.clear();
    charts.push(PieChartData {
        title: "Processor".into(),
        description: "Does the work your applications request. Apps share processors.".into(),
        segments: build_segments(&user_proc, sys_cpu, bg_cpu, total_cpu),
        total: 100.0,
        used_percent: total_cpu,
        smoothed_percent: None,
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
        description: "Working memory in use. Apps share memory.".into(),
        segments: build_mem_segments(&user_mem, sys_mem as f64, bg_mem as f64, mem_denom_kb),
        total: 100.0,
        used_percent: mem_used_pct,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
    });
    charts.push(PieChartData {
        title: "Storage".into(),
        description: "How busy your storage devices are saving and loading data. Apps share storage device(s).".into(),
        segments: build_disk_segments(
            &user_disk,
            sys_disk as f64,
            bg_disk as f64,
            total_disk_bps as f64,
        ),
        total: total_disk_bps as f64,
        used_percent: total_disk_bps as f64,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
    });

    // Smooth each chart's raw used_percent via its moving-average smoother.
    // Smoothed values start as None (Looking state) until the first sample.
    {
        let mut smoothers = state.smoothers.borrow_mut();
        for chart in charts.iter_mut() {
            if let Some(smoother) = smoothers.get_mut(&chart.title) {
                chart.smoothed_percent = smoother.push(chart.used_percent);
            }
        }
    }

    // Auto-compute disk saturation threshold from system info (US-012).
    state.settings.borrow_mut().disk_activity_threshold_bps = state.scanner.disk_saturation_bps();

    evaluate(&mut charts, &state.settings.borrow());

    // Persist segment -> launch_identity mapping for context menu hit-testing.
    *state.segment_identities.borrow_mut() = segment_identities;
}

/// Friendly app label: the executable's file name.
fn app_label(binary_path: &str) -> String {
    std::path::Path::new(binary_path)
        .file_name()
        .map(|s| s.to_string_lossy().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| binary_path.to_string())
}

pub fn build_segments(
    user: &[(String, f64)],
    sys: f64,
    bg: f64,
    _total: f64,
) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if sys > 0.0 {
        out.push(make_seg(
            "System",
            crate::core::model::ProcessCategory::System,
            sys,
            0.0,
            0,
        ));
    }
    if bg > 0.0 {
        out.push(make_seg(
            "Background processes",
            crate::core::model::ProcessCategory::Background,
            bg,
            0.0,
            0,
        ));
    }
    for (name, cpu) in user {
        out.push(make_seg(
            name,
            crate::core::model::ProcessCategory::User,
            *cpu,
            0.0,
            0,
        ));
    }
    out
}

pub fn build_mem_segments(
    user: &[(String, f64, u64)],
    sys: f64,
    bg: f64,
    total_kb: u64,
) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if total_kb > 0 {
        if sys > 0.0 {
            let pct = (sys / total_kb as f64) * 100.0;
            out.push(make_seg(
                "System",
                crate::core::model::ProcessCategory::System,
                0.0,
                pct,
                0,
            ));
        }
        if bg > 0.0 {
            let pct = (bg / total_kb as f64) * 100.0;
            out.push(make_seg(
                "Background processes",
                crate::core::model::ProcessCategory::Background,
                0.0,
                pct,
                0,
            ));
        }
    }
    for (name, pct, _) in user {
        out.push(make_seg(
            name,
            crate::core::model::ProcessCategory::User,
            0.0,
            *pct,
            0,
        ));
    }
    out
}

pub fn build_disk_segments(
    user: &[(String, u64)],
    sys: f64,
    bg: f64,
    total: f64,
) -> Vec<crate::core::model::Segment> {
    let mut out = Vec::new();
    if total > 0.0 {
        if sys > 0.0 {
            let pct = (sys / total) * 100.0;
            out.push(make_seg(
                "System",
                crate::core::model::ProcessCategory::System,
                0.0,
                0.0,
                pct as u64,
            ));
        }
        if bg > 0.0 {
            let pct = (bg / total) * 100.0;
            out.push(make_seg(
                "Background processes",
                crate::core::model::ProcessCategory::Background,
                0.0,
                0.0,
                pct as u64,
            ));
        }
    }
    for (name, bps) in user {
        let pct = if total > 0.0 {
            (*bps as f64 / total) * 100.0
        } else {
            0.0
        };
        out.push(make_seg(
            name,
            crate::core::model::ProcessCategory::User,
            0.0,
            0.0,
            pct as u64,
        ));
    }
    out
}

fn make_seg(
    name: &str,
    cat: crate::core::model::ProcessCategory,
    cpu: f64,
    mem: f64,
    disk: u64,
) -> crate::core::model::Segment {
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

    let total: f64 = chart.total;
    if total <= 0.0 {
        draw_placeholder(cr, width, height, &chart.title);
        return;
    }

    let mut start_angle = -std::f64::consts::PI / 2.0;
    // When chart is alerted, color the largest segment red (the problem segment).
    let alerted = chart.alert_state.is_busy();
    let max_idx = if alerted {
        chart
            .segments
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let v = match chart.title.as_str() {
                    "Memory" => s.mem_percent,
                    "Storage" => s.disk_activity_bps as f64,
                    _ => s.cpu_percent,
                };
                (i, v)
            })
            .max_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal))
            .map(|(i, _)| i)
    } else {
        None
    };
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
        let (r, g, b) = if alerted && max_idx == Some(i) {
            // Red for the problem segment.
            (0.90, 0.20, 0.20)
        } else {
            colors[i % colors.len()]
        };
        cr.set_source_rgb(r, g, b);
        // A pie wedge needs an explicit line to the centre and a close_path;
        // arc() alone only traces the outer edge, producing a floating arc.
        cr.move_to(center_x, center_y);
        cr.arc(center_x, center_y, radius, start_angle, start_angle + sweep);
        cr.close_path();
        let _ = cr.fill();
        start_angle += sweep;
    }

    // Always draw the circumference outline of the pie, regardless of
    // how much is used, so the user can see the full capacity circle.
    cr.set_source_rgb(0.6, 0.6, 0.6);
    cr.set_line_width(1.5);
    cr.arc(center_x, center_y, radius, 0.0, 2.0 * std::f64::consts::PI);
    let _ = cr.stroke();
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
    let _ = cr.arc(
        width / 2.0,
        height / 2.0 - 8.0,
        width.min(height) * 0.28,
        0.0,
        2.0 * std::f64::consts::PI,
    );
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

/// Determine which pie segment (if any) is under the given screen coordinates.
/// Returns the segment name if a segment is under the position.

/// Show a confirmation dialog to end the top resource-consuming process.
/// On confirmation, sends SIGTERM to the process's pid.
fn show_end_process_confirmation(state: &Rc<RefCell<AppState>>) {
    let info = state.borrow().top_process.borrow().clone();
    let Some(info) = info else {
        return;
    };

    let dialog = MessageDialog::builder()
        .modal(true)
        .destroy_with_parent(true)
        .message_type(MessageType::Question)
        .buttons(ButtonsType::Cancel)
        .text(&format!(
            "End process \"{}\" (PID {})?",
            info.name, info.pid
        ))
        .secondary_text(&format!(
            "This will send a termination signal to \"{}\" (PID {}). Any unsaved work may be lost.",
            info.name, info.pid
        ))
        .build();
    dialog.add_button("End Process", ResponseType::Apply);
    dialog.add_button("Cancel", ResponseType::Cancel);

    let state_kill = state.clone();
    let pid = info.pid;
    dialog.connect_response(move |dlg, response| {
        if response == ResponseType::Apply {
            unsafe {
                libc::kill(pid, libc::SIGTERM);
            }
            let mut state = state_kill.borrow_mut();
            *state.top_process.borrow_mut() = None;
            rebuild_charts(&mut *state);
        }
        dlg.close();
    });

    dialog.present();
}

/// Show an about dialog with app information.
fn show_about_dialog(_state: &Rc<RefCell<AppState>>) {
    let dialog = gtk4::MessageDialog::builder()
        .modal(true)
        .destroy_with_parent(true)
        .message_type(gtk4::MessageType::Info)
        .buttons(gtk4::ButtonsType::Ok)
        .title("About Why Slow")
        .text("Why Slow")
        .secondary_text("A lightweight GTK4 app that shows Processor, Memory, and Storage usage as pie charts to help you understand why your computer is slow.")
        .build();
    dialog.present();
}

/// Show a dialog to view and manage stored process allocations (US-007).
/// Allows editing category and normal RAM, and deleting allocations.
fn show_allocation_manager(state: &Rc<RefCell<AppState>>) {
    let allocations = match state.borrow().db.load_allocations(&state.borrow().os) {
        Ok(a) => a,
        Err(_) => Vec::new(),
    };

    let dialog = gtk4::Dialog::builder()
        .title("Manage Allocations")
        .modal(true)
        .destroy_with_parent(true)
        .default_width(600)
        .default_height(400)
        .build();

    let content = dialog.content_area();
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_spacing(8);

    let hint = gtk4::Label::builder()
        .label("Stored category overrides. Changing a category takes effect on the next refresh.")
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    content.append(&hint);

    let scrolled = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .build();
    content.append(&scrolled);

    let list_box = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::None)
        .build();
    scrolled.set_child(Some(&list_box));

    let state_ref = state.clone();
    for alloc in allocations {
        let row = gtk4::ListBoxRow::builder()
            .activatable(false)
            .selectable(false)
            .build();
        let row_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Vertical)
            .spacing(4)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(8)
            .margin_end(8)
            .build();

        let id_label = gtk4::Label::builder()
            .label(&alloc.launch_identity)
            .halign(gtk4::Align::Start)
            .build();
        id_label.set_markup(&format!("<b>{}</b>", alloc.launch_identity));
        row_box.append(&id_label);

        let cat_label = gtk4::Label::builder()
            .label(&format!("Category: {}", alloc.category.label()))
            .halign(gtk4::Align::Start)
            .build();
        row_box.append(&cat_label);

        let ram_label = gtk4::Label::builder()
            .label(&format!(
                "Normal RAM: {}",
                alloc
                    .normal_ram_mb
                    .map_or_else(|| "not set".to_string(), |m| format!("{} MB", m))
            ))
            .halign(gtk4::Align::Start)
            .build();
        row_box.append(&ram_label);

        let btn_box = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .hexpand(true)
            .halign(gtk4::Align::End)
            .build();

        for (cat_label_txt, cat) in [
            ("User", ProcessCategory::User),
            ("Background", ProcessCategory::Background),
            ("System", ProcessCategory::System),
        ] {
            let s = state_ref.clone();
            let li = alloc.launch_identity.clone();
            let os = state_ref.borrow().os.clone();
            let btn = gtk4::Button::with_label(cat_label_txt);
            btn.connect_clicked(move |_| {
                let mut st = s.borrow_mut();
                let _ = st.db.upsert_allocation(&crate::core::model::AppAllocation {
                    id: None,
                    launch_identity: li.clone(),
                    category: cat,
                    os: os.clone(),
                    normal_ram_mb: None,
                    override_source: crate::core::model::OverrideSource::User,
                    display_name: None,
                    archived: false,
                    merged_into: None,
                });
                rebuild_charts(&mut *st);
            });
            btn_box.append(&btn);
        }

        let del_state = state_ref.clone();
        let del_li = alloc.launch_identity.clone();
        let del_os = state_ref.borrow().os.clone();
        let del_btn = gtk4::Button::with_label("Delete");
        del_btn.add_css_class("destructive");
        del_btn.connect_clicked(move |_| {
            let mut st = del_state.borrow_mut();
            let _ = st.db.delete_allocation(&del_li, &del_os);
            rebuild_charts(&mut *st);
        });
        btn_box.append(&del_btn);

        row_box.append(&btn_box);
        row.set_child(Some(&row_box));
        list_box.append(&row);
    }

    let close_btn = gtk4::Button::with_label("Close");
    let dlg_close = dialog.clone();
    close_btn.connect_clicked(move |_| {
        dlg_close.close();
    });
    content.append(&close_btn);

    dialog.present();
}

/// Show a settings dialog for adjusting auto-launch thresholds.
/// Values are clamped to valid ranges, persisted to the DB, and applied
/// immediately to the running app.
fn show_settings_dialog(state: &Rc<RefCell<AppState>>) {
    let current = state.borrow().settings.borrow().clone();

    let dialog = gtk4::Dialog::builder()
        .title("Settings")
        .modal(true)
        .destroy_with_parent(true)
        .build();

    let content = dialog.content_area();
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_spacing(8);

    let add_row = |label: &str, value: &str| -> gtk4::Entry {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(8)
            .build();
        let lbl = gtk4::Label::builder()
            .label(label)
            .halign(gtk4::Align::Start)
            .build();
        lbl.set_width_chars(22);
        let entry = gtk4::Entry::builder().text(value).build();
        entry.set_width_chars(10);
        row.append(&lbl);
        row.append(&entry);
        content.append(&row);
        entry
    };

    let cpu_entry = add_row(
        "CPU threshold (%):",
        &current.cpu_threshold_percent.to_string(),
    );
    let mem_entry = add_row(
        "Memory threshold (%):",
        &current.mem_threshold_percent.to_string(),
    );

    let btn_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .hexpand(true)
        .halign(gtk4::Align::End)
        .build();
    content.append(&btn_box);

    let cancel_btn = gtk4::Button::with_label("Cancel");
    let dialog_clone = dialog.clone();
    cancel_btn.connect_clicked(move |_| {
        dialog_clone.close();
    });
    btn_box.append(&cancel_btn);

    let save_state = state.clone();
    let dialog_save = dialog.clone();
    let save_btn = gtk4::Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    save_btn.connect_clicked(move |_| {
        let cpu = cpu_entry
            .text()
            .as_str()
            .parse::<f64>()
            .unwrap_or(current.cpu_threshold_percent);
        let mem = mem_entry
            .text()
            .as_str()
            .parse::<f64>()
            .unwrap_or(current.mem_threshold_percent);

        let new_settings = crate::core::model::clamp_settings(&Settings {
            cpu_threshold_percent: cpu,
            mem_threshold_percent: mem,
            disk_activity_threshold_bps: current.disk_activity_threshold_bps,
            window_width: current.window_width,
            window_height: current.window_height,
        });

        let mut state = save_state.borrow_mut();
        let _ = state.db.save_settings(&new_settings);
        *state.settings.borrow_mut() = new_settings;
        drop(state);
        rebuild_charts(&mut save_state.borrow_mut());
        dialog_save.close();
    });
    btn_box.append(&save_btn);

    dialog.present();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::*;

    #[test]
    fn app_label_returns_file_name() {
        assert_eq!(app_label("/usr/bin/firefox"), "firefox");
        assert_eq!(app_label("/opt/google/chrome/chrome"), "chrome");
        assert_eq!(app_label("/home/user/my app"), "my app");
        assert_eq!(app_label(""), "");
    }

    #[test]
    fn short_name_truncates_long_names() {
        let long = "this_is_a_very_long_process_name";
        let short = short_name(long);
        assert_eq!(short, "this_is_a_very…");
        assert!(short.len() <= long.len());
    }

    #[test]
    fn short_name_keeps_short_names() {
        assert_eq!(short_name("firefox"), "firefox");
        assert_eq!(short_name("chrome"), "chrome");
        // Exactly 16 chars → not truncated
        let exactly16 = "abcdefghijklmnop";
        assert_eq!(short_name(exactly16), exactly16);
        // 17 chars → truncated
        let seventeen = "abcdefghijklmnopq";
        assert_eq!(short_name(seventeen), "abcdefghijklmn…");
    }

    #[test]
    fn short_name_uses_file_name_for_paths() {
        // file_name() returns everything after the last /, then truncates.
        assert_eq!(
            short_name("/opt/google/chrome/chrome --type=renderer"),
            "chrome --type=…"
        );
    }

    #[test]
    fn make_seg_creates_correct_segment() {
        let seg = make_seg("test", ProcessCategory::User, 10.0, 20.0, 300);
        assert_eq!(seg.name, "test");
        assert_eq!(seg.category, ProcessCategory::User);
        assert_eq!(seg.cpu_percent, 10.0);
        assert_eq!(seg.mem_percent, 20.0);
        assert_eq!(seg.disk_activity_bps, 300);
    }

    #[test]
    fn build_segments_produces_system_background_user() {
        let user = vec![("firefox".to_string(), 15.0)];
        let segs = build_segments(&user, 5.0, 10.0, 30.0);
        assert_eq!(segs.len(), 3);
        assert_eq!(segs[0].name, "System");
        assert_eq!(segs[0].category, ProcessCategory::System);
        assert_eq!(segs[0].cpu_percent, 5.0);
        assert_eq!(segs[1].name, "Background processes");
        assert_eq!(segs[1].category, ProcessCategory::Background);
        assert_eq!(segs[1].cpu_percent, 10.0);
        assert_eq!(segs[2].name, "firefox");
        assert_eq!(segs[2].category, ProcessCategory::User);
        assert_eq!(segs[2].cpu_percent, 15.0);
    }

    #[test]
    fn build_segments_omits_zero_categories() {
        let user: Vec<(String, f64)> = Vec::new();
        let segs = build_segments(&user, 0.0, 0.0, 0.0);
        assert!(segs.is_empty());
    }

    #[test]
    fn build_segments_only_system() {
        let user: Vec<(String, f64)> = Vec::new();
        let segs = build_segments(&user, 7.0, 0.0, 7.0);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].category, ProcessCategory::System);
        assert_eq!(segs[0].cpu_percent, 7.0);
    }

    #[test]
    fn build_mem_segments_normalizes_to_percentages() {
        let user = vec![("firefox".to_string(), 50.0, 1000)];
        let segs = build_mem_segments(&user, 500.0, 500.0, 2000);
        // System: 500/2000 * 100 = 25%
        // Background: 500/2000 * 100 = 25%
        // User: 50% (passed in directly)
        let system = segs
            .iter()
            .find(|s| s.category == ProcessCategory::System)
            .unwrap();
        assert!((system.mem_percent - 25.0).abs() < 0.01);
        let bg = segs
            .iter()
            .find(|s| s.category == ProcessCategory::Background)
            .unwrap();
        assert!((bg.mem_percent - 25.0).abs() < 0.01);
        let ff = segs
            .iter()
            .find(|s| s.category == ProcessCategory::User)
            .unwrap();
        assert!((ff.mem_percent - 50.0).abs() < 0.01);
    }

    #[test]
    fn build_mem_segments_zero_total_omits_system_background() {
        let user = vec![("firefox".to_string(), 50.0, 1000)];
        let segs = build_mem_segments(&user, 0.0, 0.0, 0);
        // total_kb == 0 → system/bg omitted, only user remains
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].category, ProcessCategory::User);
    }

    #[test]
    fn build_disk_segments_normalizes_to_percentages() {
        let user = vec![("firefox".to_string(), 3000)];
        let segs = build_disk_segments(&user, 1000.0, 1000.0, 5000.0);
        // System: 1000/5000 * 100 = 20%
        // Background: 1000/5000 * 100 = 20%
        // User: 3000/5000 * 100 = 60%
        let system = segs
            .iter()
            .find(|s| s.category == ProcessCategory::System)
            .unwrap();
        assert!((system.disk_activity_bps as f64 - 20.0).abs() < 0.01);
        let bg = segs
            .iter()
            .find(|s| s.category == ProcessCategory::Background)
            .unwrap();
        assert!((bg.disk_activity_bps as f64 - 20.0).abs() < 0.01);
        let ff = segs
            .iter()
            .find(|s| s.category == ProcessCategory::User)
            .unwrap();
        assert!((ff.disk_activity_bps as f64 - 60.0).abs() < 0.01);
    }

    #[test]
    fn build_disk_segments_zero_total_omits_system_background() {
        let user = vec![("firefox".to_string(), 3000)];
        let segs = build_disk_segments(&user, 0.0, 0.0, 0.0);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].category, ProcessCategory::User);
    }
}
