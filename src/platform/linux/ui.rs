use crate::core::db::DefinitionsDb;
use crate::core::model::{
    AlertState, AppAllocation, PieChartData, ProcessCategory, Settings, Smoother,
};
use crate::platform::linux::proc::ProcessScanner;
use gdk4 as gdk;
use gtk4::{prelude::*, Application, ApplicationWindow, DrawingArea, GestureClick};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

pub struct AppState {
    pub scanner: ProcessScanner,
    pub db: DefinitionsDb,
    pub settings: Rc<RefCell<Settings>>,
    pub charts: Rc<RefCell<Vec<PieChartData>>>,
    pub os: String,
    pub right_click_target: Rc<RefCell<Option<(String, String, String)>>>,
    pub segment_identities: Rc<RefCell<HashMap<String, Vec<Option<String>>>>>,
    /// Stacked label bounding boxes (drill-down mode) keyed by chart title:
    /// ((x, y, width, height), launch identity) for hit testing / clickable labels.
    pub label_boxes: Rc<RefCell<HashMap<String, Vec<((i32, i32, i32, i32), Option<String>)>>>>,
    /// Stable display order of user applications per chart (US-013):
    /// (chart title, (identity, name)). Each chart keeps its own slot order so
    /// segments don't jump around; the order is established at startup by that
    /// chart's metric (Processor: CPU, Memory: memory, Storage: disk) and then
    /// preserved. Existing applications keep their slot; new ones are appended.
    pub segment_orders: Rc<RefCell<HashMap<String, Vec<(String, String)>>>>,
    /// Stable colour per user application identity (US-013).
    pub segment_colours: Rc<RefCell<HashMap<String, (f64, f64, f64)>>>,
    pub smoothers: Rc<RefCell<HashMap<String, Smoother>>>,
    /// Which chart is expanded in drilldown view (None = three-pie view).
    pub drilldown_target: Rc<RefCell<Option<String>>>,
    /// Whether data collection is paused (frozen on last average).
    pub paused: Rc<RefCell<bool>>,
    /// The main application window, used as the transient parent of dialogs.
    pub main_window: Rc<RefCell<Option<gtk4::Window>>>,
}

pub fn run(app_state: Rc<RefCell<AppState>>) {
    // Tests running alongside a real app instance can override the D-Bus
    // application id to avoid single-instance activation forwarding.
    let app_id =
        std::env::var("WHY_SLOW_APP_ID").unwrap_or_else(|_| "com.why-slow.app".to_string());
    let app = Application::builder().application_id(app_id).build();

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
    *state.borrow().main_window.borrow_mut() = Some(window.clone().upcast::<gtk4::Window>());

    // CSS for alert tiles: pink background when a resource chart is busy.
    let css = gtk4::CssProvider::new();
    css.load_from_data(
        ".alert-tile { background-color: rgba(255, 217, 217, 0.6); border-radius: 6px; }\n\
         .chart-tile { padding-top: 8px; }\n\
         button.pause-button:backdrop, button.pause-button:backdrop label, button.pause-button:backdrop image { color: #2e3436; }\n\
         .menubar { background-color: rgba(0, 0, 0, 0.06); padding: 0; margin: 0; }\n\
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

    let header = gtk4::Label::builder().halign(gtk4::Align::Center).build();
    header.set_markup("<span size=\"x-large\" weight=\"bold\">Why Slow</span>");
    box_.append(&header);

    let subtitle = gtk4::Label::builder()
        .label("Where are your compute resources going?")
        .halign(gtk4::Align::Center)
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
    let pause_btn = gtk4::Button::builder().halign(gtk4::Align::Center).build();
    pause_btn.set_child(Some(&pause_content));
    // Keep the Pause button at full contrast when the window is in the GTK
    // `:backdrop` state (unfocused at startup), instead of the theme dimming
    // the label/icon to grey. See the `.pause-button:backdrop` CSS rule.
    pause_btn.add_css_class("pause-button");
    let pause_icon_for_menu = pause_icon.clone();
    let pause_label_for_menu = pause_label.clone();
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
        hide_menu_button_arrow(&mb);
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
    // Startup "Looking..." state (US-006): shown before the first moving-average
    // sample exists, in place of the pie charts.
    charts_box.set_visible(false);
    box_.append(&charts_box);

    let looking_label = gtk4::Label::builder()
        .label("Looking...")
        .halign(gtk4::Align::Center)
        .valign(gtk4::Align::Center)
        .hexpand(true)
        .vexpand(true)
        .build();
    box_.append(&looking_label);

    let state_wp = state.clone();
    let warn_processor = make_warn_label("Processor", state_wp);
    let state_wm = state.clone();
    let warn_memory = make_warn_label("Memory", state_wm);
    let state_ws = state.clone();
    let warn_storage = make_warn_label("Storage", state_ws);
    // Each warning sits centred inside the bottom of its own chart tile.
    processor.append(&warn_processor);
    memory.append(&warn_memory);
    storage.append(&warn_storage);

    // Close/return button for drilldown view (hidden by default). Sits next
    // to the Pause button at the bottom centre so drilldown gets the full
    // vertical space for the chart.
    let close_icon = gtk4::Image::from_icon_name("go-previous-symbolic");
    let close_label = gtk4::Label::new(Some("Return to all charts"));
    let close_content = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(6)
        .halign(gtk4::Align::Center)
        .build();
    close_content.append(&close_icon);
    close_content.append(&close_label);
    let close_drill_btn = gtk4::Button::builder().halign(gtk4::Align::Center).build();
    close_drill_btn.set_child(Some(&close_content));
    close_drill_btn.add_css_class("pause-button");
    let close_state = state.clone();
    close_drill_btn.connect_clicked(move |_| {
        close_state
            .borrow_mut()
            .drilldown_target
            .borrow_mut()
            .take();
    });
    close_drill_btn.set_visible(false);

    let bottom_bar = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(24)
        .halign(gtk4::Align::Center)
        .margin_top(6)
        .margin_bottom(12)
        .build();
    bottom_bar.append(&close_drill_btn);
    bottom_bar.append(&pause_btn);

    outer.append(&box_);
    outer.append(&bottom_bar);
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
    let charts_box_r = charts_box.clone();
    let looking_r = looking_label.clone();
    let header_r = header.clone();
    let subtitle_r = subtitle.clone();

    glib::timeout_add_seconds_local(2, move || {
        let mut state = state_r.borrow_mut();
        if should_collect_sample(*state.paused.borrow()) {
            rebuild_charts(&mut state);
            {
                let charts = state.charts.borrow();
                update_warn(&wp_r, &charts[0]);
                update_warn(&wm_r, &charts[1]);
                update_warn(&ws_r, &charts[2]);
            }
            // DEBUG HOOK (env-gated, default off): auto-drill into a chart so
            // the stacked-label positioning logs can be captured headlessly.
            if std::env::var_os("WHY_SLOW_AUTO_DRILLDOWN").is_some()
                && state.drilldown_target.borrow().is_none()
            {
                *state.drilldown_target.borrow_mut() = Some("Memory".to_string());
                mem_area.queue_draw();
                log::info!("auto-drilled into Memory (debug hook)");
            }
        }
        // Startup Looking... state (US-006): show only once a first moving
        // average exists for every chart.
        let looking = {
            let charts = state.charts.borrow();
            is_looking(&charts)
        };
        // Update drilldown visibility regardless of pause state.
        let target = state.drilldown_target.borrow().clone();
        drop(state);
        charts_box_r.set_visible(!looking);
        looking_r.set_visible(looking);
        // In drilldown, hide the app header/subtitle so the expanded chart
        // can make full use of the window height.
        header_r.set_visible(target.is_none());
        subtitle_r.set_visible(target.is_none());
        if looking {
            return glib::ControlFlow::Continue;
        }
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
                    // No fixed height minimum: let the chart expand to fill
                    // the space left above the bottom button bar.
                    proc_area.set_height_request(-1);
                }
                "Memory" => {
                    mem_area.set_width_request(600);
                    mem_area.set_height_request(-1);
                }
                "Storage" => {
                    stor_area.set_width_request(600);
                    stor_area.set_height_request(-1);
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

        // Toggle pink alert-tile CSS class on each chart column (the tile).
        let state_guard = state_r.borrow();
        let charts = state_guard.charts.borrow();
        for (col, chart) in [
            (&processor_col, &charts[0]),
            (&memory_col, &charts[1]),
            (&storage_col, &charts[2]),
        ] {
            if chart.alert_state.is_busy() {
                col.add_css_class("alert-tile");
            } else {
                col.remove_css_class("alert-tile");
            }
        }
        drop(charts);
        drop(state_guard);

        glib::ControlFlow::Continue
    });
}

/// Hide the built-in dropdown arrow of a MenuButton so the item's left and
/// right padding are balanced (GTK's internal GtkBuiltinIcon is 16px wide and
/// cannot be shrunk via CSS alone).
fn hide_menu_button_arrow(mb: &gtk4::MenuButton) {
    fn walk(w: &gtk4::Widget) {
        if w.type_().name() == "GtkBuiltinIcon" {
            w.set_visible(false);
        }
        let mut child = w.first_child();
        while let Some(c) = child {
            walk(&c);
            child = c.next_sibling();
        }
    }
    let w: &gtk4::Widget = mb.upcast_ref();
    walk(w);
}

fn drawing_area_of(column: &gtk4::Box) -> DrawingArea {
    let mut child = column.first_child();
    while let Some(w) = child {
        if let Ok(area) = w.clone().downcast::<DrawingArea>() {
            return area;
        }
        child = w.next_sibling();
    }
    panic!("chart column has no DrawingArea child");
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
        let chart = charts.iter().find(|c| c.title == draw_title).cloned();
        if let Some(chart) = chart {
            let settings = state.settings.borrow().clone();
            let in_drilldown =
                state.drilldown_target.borrow().as_deref() == Some(draw_title.as_str());
            let identities = state
                .segment_identities
                .borrow()
                .get(&draw_title)
                .cloned()
                .unwrap_or_default();
            drop(charts);
            drop(state);
            let label_boxes = draw_pie_chart(
                cr,
                width as f64,
                height as f64,
                &chart,
                &settings,
                in_drilldown,
                &identities,
            );
            if !label_boxes.is_empty() {
                let mut state_mut = draw_state.borrow_mut();
                let mut lb = state_mut.label_boxes.borrow_mut();
                for (b, id) in &label_boxes {
                    log::debug!(
                        "  label_box stored: title={} identity={:?} box=({}, {}, {}, {})",
                        draw_title,
                        id,
                        b.0,
                        b.1,
                        b.2,
                        b.3
                    );
                }
                lb.insert(draw_title.clone(), label_boxes);
            } else {
                let mut state_mut = draw_state.borrow_mut();
                let mut lb = state_mut.label_boxes.borrow_mut();
                lb.remove(&draw_title);
                log::debug!("  label_box cleared: title={}", draw_title);
            }
        } else {
            let settings = state.settings.borrow().clone();
            drop(charts);
            drop(state);
            draw_placeholder(cr, width as f64, height as f64, &draw_title, &settings);
        }
    });

    // Click (left or right): at top level toggles drilldown for this chart;
    // in drill-down, clicking a segment opens the Application properties
    // window (US-010) while clicking elsewhere (or the chart again) returns
    // to the three-pie view.
    let click_state = state.clone();
    let click_title = title_s.clone();
    let click_area = area.clone();
    let click = GestureClick::new();
    // Button 0 = any button, so both left- and right-click drill down (US-008)
    // and open the Application properties window (US-010).
    click.set_button(0);
    click.connect_pressed(move |_gesture, _n_press, x, y| {
        let width = click_area.width() as f64;
        let height = click_area.height() as f64;
        let mut state = click_state.borrow_mut();
        let in_drilldown = state.drilldown_target.borrow().as_deref() == Some(click_title.as_str());
        log::debug!(
            "click: title={} in_drilldown={} x={} y={} size={}x{}",
            click_title,
            in_drilldown,
            x,
            y,
            width,
            height
        );
        if in_drilldown {
            // Try to hit a stacked label first: labels are clickable just like
            // segments (US-003 of Epic 4).
            let label_hit = state
                .label_boxes
                .borrow()
                .get(&click_title)
                .and_then(|boxes| {
                    boxes.iter().find_map(|((lx, ly, lw, lh), identity)| {
                        let hit = x >= *lx as f64
                            && x < (*lx + *lw) as f64
                            && y >= *ly as f64
                            && y < (*ly + *lh) as f64;
                        if hit {
                            log::debug!(
                                "  label hit: identity={:?} box=({}, {}, {}, {}) click=({}, {})",
                                identity,
                                lx,
                                ly,
                                lw,
                                lh,
                                x,
                                y
                            );
                        } else {
                            log::trace!(
                                "  label miss: identity={:?} box=({}, {}, {}, {}) click=({}, {})",
                                identity,
                                lx,
                                ly,
                                lw,
                                lh,
                                x,
                                y
                            );
                        }
                        if hit {
                            identity.clone()
                        } else {
                            None
                        }
                    })
                });
            if let Some(identity) = label_hit {
                let state_rc = click_state.clone();
                drop(state);
                log::debug!("  opening properties for label-hit identity={:?}", identity);
                show_application_properties(&state_rc, &identity);
                return;
            }
            // Fall through to segment hit testing.
            let hit = {
                let charts = state.charts.borrow();
                charts
                    .iter()
                    .find(|c| c.title == click_title)
                    .and_then(|chart| segment_at_position(chart, x, y, width, height))
            };
            if let Some(idx) = hit {
                let identity = state
                    .segment_identities
                    .borrow()
                    .get(&click_title)
                    .and_then(|ids| ids.get(idx).cloned().flatten());
                if let Some(identity) = identity {
                    // Open the Application properties window for this app.
                    let state_rc = click_state.clone();
                    drop(state);
                    log::debug!(
                        "  opening properties for segment-hit idx={} identity={:?}",
                        idx,
                        identity
                    );
                    show_application_properties(&state_rc, &identity);
                    return;
                }
            }
            log::debug!("  no click target matched");
        } else {
            let new_target = toggle_drilldown(
                state.drilldown_target.borrow().clone().as_deref(),
                &click_title,
            );
            *state.drilldown_target.borrow_mut() = new_target;
        }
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

    // The highlight tile is the whole chart column (title + description +
    // pie). The tile has top padding so the title isn't flush with the top
    // edge of the pink highlight.
    let column = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .hexpand(true)
        .vexpand(true)
        .build();
    column.add_css_class("chart-tile");
    column.append(&title_label);
    column.append(&desc_label);
    column.append(&area);
    column
}

/// Build the bold warning markup for a chart, or None if there is nothing to
/// show.
fn warn_markup(chart: &PieChartData) -> Option<String> {
    if let Some(msg) = crate::core::model::segment_warning(chart) {
        return Some(format!(
            "<span color=\"red\" weight=\"bold\">{}</span>",
            msg
        ));
    }
    None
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
        let markup = charts
            .iter()
            .find(|c| c.title == title_s)
            .and_then(warn_markup);
        drop(charts);
        drop(state);
        match markup {
            Some(m) => label_clone.set_markup(&m),
            None => label_clone.set_label(""),
        }
        glib::ControlFlow::Continue
    });
    label
}

fn update_warn(label: &gtk4::Label, chart: &PieChartData) {
    match warn_markup(chart) {
        Some(m) => label.set_markup(&m),
        None => label.set_label(""),
    }
}

/// Whether the periodic refresh should collect a new sample (US-009: when
/// paused, no new /proc samples are collected and the last average is frozen).
pub fn should_collect_sample(paused: bool) -> bool {
    !paused
}

/// Toggle the pause flag and return the new paused state (US-009).
pub fn toggled_pause(paused: bool) -> bool {
    !paused
}

/// Toggle the drilldown target: clicking the currently expanded chart (or
/// any chart while expanded) returns to the three-pie view; otherwise the
/// clicked chart becomes the drilldown target (US-008).
pub fn toggle_drilldown(current: Option<&str>, clicked: &str) -> Option<String> {
    match current {
        Some(t) if t == clicked => None,
        _ => Some(clicked.to_string()),
    }
}

/// True while any chart still lacks its first moving-average sample (US-006).
pub fn is_looking(charts: &[PieChartData]) -> bool {
    charts.is_empty() || charts.iter().any(|c| c.smoothed_percent.is_none())
}

/// Whether the smoothed swap activity rate reaches the configured threshold
/// (US-002). `smoothed_kb_per_sec` is the moving average of the per-refresh
/// swap rate; `threshold_kb_per_sec` is the user setting.
pub fn swap_alert_active(smoothed_kb_per_sec: f64, threshold_kb_per_sec: f64) -> bool {
    smoothed_kb_per_sec >= threshold_kb_per_sec
}

fn rebuild_charts(state: &mut AppState) {
    // Clear stale label boxes so click targets don't linger after segments
    // disappear.
    state.label_boxes.borrow_mut().clear();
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
        // The application this process belongs to: if a stored allocation
        // matches (by launch identity or binary, e.g. after a merge), use that
        // application's identity so merged processes share one segment.
        let app_identity =
            crate::core::categorize::resolve_app_identity(proc, &allocations, &state.os);
        // US-010: user-editable display name overrides the binary label.
        let app_name = crate::core::categorize::display_label_for(
            &app_identity,
            &proc.binary_path,
            &allocations,
            &state.os,
        );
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
                let entry =
                    user_apps
                        .entry(app_identity.clone())
                        .or_insert((app_name.clone(), 0.0, 0, 0));
                entry.1 += proc.cpu_percent;
                entry.2 += proc.rss_kb;
                entry.3 += disk;
            }
        }
    }

    // US-013: per-chart stable user-application orders so segments don't jump
    // around between refreshes. Each chart is sorted by its own metric at
    // startup (Processor: CPU, Memory: memory RSS, Storage: disk I/O) and then
    // preserves slots; absent apps keep their slot at zero usage. Colours are
    // keyed by identity so each chart can look its apps' colours up directly.
    let proc_ordered: Vec<(String, String, f64, u64, u64)> = {
        let mut orders = state.segment_orders.borrow_mut();
        apply_segment_order(
            &mut orders.entry("Processor".into()).or_default(),
            &user_apps,
            |a| a.1,
        )
    };
    let mem_ordered: Vec<(String, String, f64, u64, u64)> = {
        let mut orders = state.segment_orders.borrow_mut();
        apply_segment_order(
            &mut orders.entry("Memory".into()).or_default(),
            &user_apps,
            |a| a.2 as f64,
        )
    };
    let disk_ordered: Vec<(String, String, f64, u64, u64)> = {
        let mut orders = state.segment_orders.borrow_mut();
        apply_segment_order(
            &mut orders.entry("Storage".into()).or_default(),
            &user_apps,
            |a| a.3 as f64,
        )
    };
    let proc_ids: Vec<String> = proc_ordered.iter().map(|(id, ..)| id.clone()).collect();
    // Stable colour per user application identity (Processor order is the
    // reference for assigning colours to new apps; existing colours are kept).
    let segment_colours = {
        let mut current = state.segment_colours.borrow().clone();
        current.retain(|id, _| proc_ids.iter().any(|i| i == id));
        let assigned = assign_segment_colours(&current, &proc_ids);
        *state.segment_colours.borrow_mut() = assigned.clone();
        assigned
    };

    // Smoothed CPU per app identity (Processor metric). Smoother state is per
    // app, so iteration order doesn't change the result.
    let smoothed_cpu: HashMap<String, f64> = {
        let mut sm = state.smoothers.borrow_mut();
        let mut map = HashMap::new();
        for (id, name, cpu, _, _) in &proc_ordered {
            let key = format!("Processor:{name}");
            let smoother = sm.entry(key).or_insert_with(|| Smoother::new(5));
            let smoothed = smoother.push(*cpu).unwrap_or(*cpu);
            map.insert(id.clone(), smoothed);
        }
        map
    };
    // Assign each chart's User segments their stable colour by identity: the
    // n-th User segment corresponds to the n-th id in that chart's order.
    let colour_by_identity =
        |segments: &mut Vec<crate::core::model::Segment>,
         ids: &[String],
         colours: &HashMap<String, (f64, f64, f64)>| {
            let mut next = 0usize;
            for seg in segments.iter_mut() {
                if seg.category == ProcessCategory::User {
                    if let Some(id) = ids.get(next) {
                        seg.colour = colours.get(id).copied();
                    }
                    next += 1;
                }
            }
        };

    // Per-chart User lists, in that chart's metric order.
    let proc_user: Vec<(String, f64)> = proc_ordered
        .iter()
        .map(|(id, n, c, _, _)| (n.clone(), *smoothed_cpu.get(id).unwrap_or(c)))
        .collect();
    let mem_user: Vec<(String, f64, u64)> = mem_ordered
        .iter()
        .map(|(_id, n, _, m, _)| {
            let pct = if mem_denom_kb > 0 {
                (*m as f64 / mem_denom_kb as f64) * 100.0
            } else {
                0.0
            };
            (n.clone(), pct, *m)
        })
        .collect();
    let disk_user: Vec<(String, u64)> = disk_ordered
        .iter()
        .map(|(_id, n, _, _, d)| (n.clone(), *d))
        .collect();
    let mem_ids: Vec<String> = mem_ordered.iter().map(|(id, ..)| id.clone()).collect();
    let disk_ids: Vec<String> = disk_ordered.iter().map(|(id, ..)| id.clone()).collect();

    let total_cpu: f64 = processes.iter().map(|p| p.cpu_percent).sum();

    let mut proc_segments = build_segments(&proc_user, sys_cpu, bg_cpu, total_cpu);
    colour_by_identity(&mut proc_segments, &proc_ids, &segment_colours);
    let mut mem_segments =
        build_mem_segments(&mem_user, sys_mem as f64, bg_mem as f64, mem_denom_kb);
    colour_by_identity(&mut mem_segments, &mem_ids, &segment_colours);

    let mut charts = state.charts.borrow_mut();
    charts.clear();
    charts.push(PieChartData {
        title: "Processor".into(),
        description: "Does the work your applications request. Apps share processors.".into(),
        segments: proc_segments,
        total: 100.0,
        used_percent: total_cpu,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
        alert_segment: None,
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
        segments: mem_segments,
        total: 100.0,
        used_percent: mem_used_pct,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
        alert_segment: None,
    });
    // Storage (US-003): pie 100% = auto-determined saturation threshold.
    // Unattributable disk activity (kernel I/O not seen in /proc/<pid>/io)
    // becomes the System segment; total usage is the higher of per-process
    // I/O and /proc/diskstats. Swap activity is excluded from the busy
    // determination and points the user at the Memory chart instead.
    let storage = compose_storage(
        total_disk_bps,
        state.scanner.diskstats_bps(),
        state.scanner.swap_bps(),
        sys_disk,
        state.scanner.disk_saturation_bps().max(1),
    );
    let mut disk_segments = build_disk_segments(
        &disk_user,
        storage.sys_bps as f64,
        bg_disk as f64,
        storage.threshold_bps as f64,
    );
    colour_by_identity(&mut disk_segments, &disk_ids, &segment_colours);
    charts.push(PieChartData {
        title: "Storage".into(),
        description: "How busy your storage devices are saving and loading data. Apps share storage device(s).".into(),
        segments: disk_segments,
        total: storage.threshold_bps as f64,
        used_percent: storage.used_bps as f64,
        smoothed_percent: None,
        alert_state: AlertState::Normal,
        alert_segment: None,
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

    // Evaluate alerts (Storage uses the auto threshold stored in chart.total).
    // Memory alerts when sustained swap activity reaches the configured
    // threshold (US-002): active swapping is what makes the computer feel
    // slow. The raw per-tick rate moves in 4 KiB page steps (one page over a
    // 2 s refresh ≈ 2 KB/s), so compare the moving average against a
    // threshold comfortably above that granularity.
    let swap_kb_per_sec = state.scanner.swap_bps() as f64 / 1024.0;
    let smoothed_swap_kb_per_sec = {
        let mut smoothers = state.smoothers.borrow_mut();
        let smoother = smoothers
            .entry("MemorySwap".to_string())
            .or_insert_with(|| Smoother::new(5));
        smoother.push(swap_kb_per_sec).unwrap_or(swap_kb_per_sec)
    };
    let swap_active = swap_alert_active(
        smoothed_swap_kb_per_sec,
        state.settings.borrow().mem_swap_threshold_kb_per_sec,
    );
    evaluate(&mut charts, &state.settings.borrow(), swap_active);
    // US-001: flag a single application pinned to one core (possibly stuck).
    {
        use crate::core::evaluate::evaluate_pinned_processor;
        let ncpu = crate::platform::linux::proc::num_cpus();
        if let Some(proc_chart) = charts.iter_mut().find(|c| c.title == "Processor") {
            evaluate_pinned_processor(proc_chart, ncpu);
        }
    }

    // Persist per-segment launch identities (by chart and segment index) for
    // the Application properties hit-test. Each chart's User segments appear in
    // that chart's own metric order, so identities are mapped per chart.
    let mut seg_ids: HashMap<String, Vec<Option<String>>> = HashMap::new();
    let identity_list = |ordered: &[(String, String, f64, u64, u64)]| -> Vec<String> {
        ordered.iter().map(|(id, ..)| id.clone()).collect()
    };
    seg_ids.insert(
        "Processor".to_string(),
        identities_for_segments(&charts[0].segments, &identity_list(&proc_ordered)),
    );
    seg_ids.insert(
        "Memory".to_string(),
        identities_for_segments(&charts[1].segments, &identity_list(&mem_ordered)),
    );
    seg_ids.insert(
        "Storage".to_string(),
        identities_for_segments(&charts[2].segments, &identity_list(&disk_ordered)),
    );
    *state.segment_identities.borrow_mut() = seg_ids;
}

/// Map each chart segment to the launch identity of its application.
/// Non-user segments (System, Background processes) get None. User segments
/// appear in the chart in the same order as `user_identities`.
pub fn identities_for_segments(
    segments: &[crate::core::model::Segment],
    user_identities: &[String],
) -> Vec<Option<String>> {
    let mut next = 0usize;
    segments
        .iter()
        .map(|seg| {
            if seg.category == ProcessCategory::User {
                let id = user_identities.get(next).cloned();
                next += 1;
                id
            } else {
                None
            }
        })
        .collect()
}

/// Parse a GTK/Pango font name (e.g. "Sans 10", "Cantarell 11", "Sans 12px")
/// into its pixel size at 96 dpi. Sizes without a unit are points
/// (1 pt = 96/72 px); sizes with a "px" suffix are used as-is. Falls back to
/// Pango's default 10 pt if no size is present.
pub fn font_name_size_px(font_name: &str) -> f64 {
    let fd = gtk4::pango::FontDescription::from_string(font_name);
    let size = fd.size();
    if size > 0 {
        let value = size as f64 / gtk4::pango::SCALE as f64;
        if fd.is_size_absolute() {
            value
        } else {
            value * 96.0 / 72.0
        }
    } else {
        10.0 * 96.0 / 72.0
    }
}

/// The system default UI font family and pixel size, from GtkSettings
/// (`gtk-font-name`), so cairo-drawn text matches the rest of the UI and
/// honours the desktop's font/accessibility settings.
pub fn system_ui_font() -> (String, f64) {
    // gtk4::Settings::default() panics if GTK has not been initialised (e.g.
    // in plain unit tests); fall back to the default font in that case.
    let name = if gtk4::is_initialized() {
        gtk4::Settings::default()
            .and_then(|s| s.gtk_font_name())
            .map(|s| s.to_string())
            .unwrap_or_else(|| "Sans 10".to_string())
    } else {
        "Sans 10".to_string()
    };
    let fd = gtk4::pango::FontDescription::from_string(&name);
    let family = fd
        .family()
        .map(|f| f.to_string())
        .filter(|f| !f.is_empty())
        .unwrap_or_else(|| "Sans".to_string());
    (family, font_name_size_px(&name))
}

/// Pixel size of the system default UI font.
pub fn system_font_size_px() -> f64 {
    system_ui_font().1
}

/// Effective font size for segment labels, in pixels. The system font size
/// (from GTK settings) is converted to points and clamped to the configured
/// minimum font size (default 12 pt) so labels stay legible, then converted
/// back to pixels for Cairo.
pub fn effective_font_size_px(settings: &crate::core::model::Settings) -> f64 {
    let raw_px = system_font_size_px();
    let raw_points = raw_px * 72.0 / 96.0;
    let clamped_points = raw_points.max(settings.minimum_font_size_points);
    clamped_points * 96.0 / 72.0
}

/// Distance (px) from the pie edge to the centre of a segment label.
pub fn label_offset_px(font_px: f64) -> f64 {
    font_px + 4.0
}

/// Room (px) to reserve inside the drawing area around the pie so the
/// outside labels fit: the label offset plus its text height and margin.
pub fn label_room_px(font_px: f64) -> f64 {
    16.0 + 1.75 * font_px
}

/// Pie circle centre and radius for a drawing area of the given size, with a
/// given label font size. The pie fills the available space (leaving room
/// for labels around it).
pub fn pie_geometry_for(width: f64, height: f64, font_px: f64) -> (f64, f64, f64) {
    let cx = width / 2.0;
    let cy = height / 2.0 - 8.0;
    let radius = (width.min(height) / 2.0 - label_room_px(font_px)).max(10.0);
    (cx, cy, radius)
}

/// Pie circle centre and radius for a drawing area of the given size, using
/// the system default UI font size for the label room.
pub fn pie_geometry(width: f64, height: f64) -> (f64, f64, f64) {
    pie_geometry_for(width, height, system_font_size_px())
}

/// Determine which pie segment (if any) is under the given coordinates in a
/// drawing area of the given size. Mirrors `draw_pie_chart` geometry.
pub fn segment_at_position(
    chart: &PieChartData,
    x: f64,
    y: f64,
    width: f64,
    height: f64,
) -> Option<usize> {
    let (cx, cy, radius) = pie_geometry(width, height);
    let dx = x - cx;
    let dy = y - cy;
    if dx * dx + dy * dy > radius * radius {
        return None;
    }
    if chart.total <= 0.0 {
        return None;
    }
    // Angle relative to the top-of-pie start angle (-PI/2), in [0, 2*PI).
    let mut angle = dy.atan2(dx) + std::f64::consts::PI / 2.0;
    if angle < 0.0 {
        angle += 2.0 * std::f64::consts::PI;
    }
    let mut acc = 0.0;
    for (i, seg) in chart.segments.iter().enumerate() {
        let v = match chart.title.as_str() {
            "Memory" => seg.mem_percent,
            "Storage" => seg.disk_activity_bps as f64,
            _ => seg.cpu_percent,
        };
        let sweep = (v / chart.total) * 2.0 * std::f64::consts::PI;
        if angle >= acc && angle < acc + sweep {
            return Some(i);
        }
        acc += sweep;
    }
    None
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

/// Computed storage-chart values per US-003.
#[derive(Debug, Clone, PartialEq)]
pub struct StorageSummary {
    /// System-attributed disk bytes/sec (classified system processes plus
    /// unattributable kernel/diskstats I/O).
    pub sys_bps: u64,
    /// Total disk usage for the chart (the higher of per-process I/O and
    /// /proc/diskstats, excluding swap-related activity).
    pub used_bps: u64,
    /// Unattributable I/O that was classified as System.
    pub unattributable_bps: u64,
    /// Swap-related activity excluded from the busy determination.
    pub swap_excluded_bps: u64,
    /// The auto-determined saturation threshold (pie 100%).
    pub threshold_bps: u64,
}

/// Compose the Storage pie values from per-process I/O, system diskstats,
/// swap activity, the System-process I/O total, and the saturation threshold.
pub fn compose_storage(
    pid_disk_bps: u64,
    diskstats_bps: u64,
    swap_bps: u64,
    sys_process_bps: u64,
    threshold_bps: u64,
) -> StorageSummary {
    // Unattributable = disk activity seen in /proc/diskstats but not in any
    // process's /proc/<pid>/io (kernel readahead, metadata, kernel threads).
    let unattributable = diskstats_bps.saturating_sub(pid_disk_bps);
    // Exclude swap-related activity from the busy determination.
    let swap_excluded = swap_bps.min(unattributable);
    let effective_unattributable = unattributable.saturating_sub(swap_excluded);
    // The System segment includes unattributable I/O.
    let sys_bps = sys_process_bps.saturating_add(effective_unattributable);
    // Higher of the two sources: pid I/O + any excess unattributable I/O.
    let used_bps = pid_disk_bps.saturating_add(effective_unattributable);
    StorageSummary {
        sys_bps,
        used_bps,
        unattributable_bps: unattributable,
        swap_excluded_bps: swap_excluded,
        threshold_bps,
    }
}

pub fn build_disk_segments(
    user: &[(String, u64)],
    sys: f64,
    bg: f64,
    total: f64,
) -> Vec<crate::core::model::Segment> {
    // Segment values are stored as raw bytes/sec; the pie is normalised to
    // `total` (the system saturation threshold) by the renderer, so empty
    // space is spare disk bandwidth.
    let mut out = Vec::new();
    if total > 0.0 {
        if sys > 0.0 {
            out.push(make_seg(
                "System",
                crate::core::model::ProcessCategory::System,
                0.0,
                0.0,
                sys as u64,
            ));
        }
        if bg > 0.0 {
            out.push(make_seg(
                "Background processes",
                crate::core::model::ProcessCategory::Background,
                0.0,
                0.0,
                bg as u64,
            ));
        }
    }
    for (name, bps) in user {
        out.push(make_seg(
            name,
            crate::core::model::ProcessCategory::User,
            0.0,
            0.0,
            *bps,
        ));
    }
    out
}

/// Fixed colour of the System segment (blue-ish).
pub const SYSTEM_COLOUR: (f64, f64, f64) = (0.20, 0.60, 1.00);
/// Fixed colour of the Background segment (green-ish).
pub const BACKGROUND_COLOUR: (f64, f64, f64) = (0.30, 0.75, 0.30);
/// Alert colour (red) used only for alerted segments (US-011).
pub const ALERT_RED: (f64, f64, f64) = (0.90, 0.20, 0.20);

/// Palette for user application segments (US-013). Excludes the System and
/// Background colours and red. When these run out, generated colours are used.
pub const USER_PALETTE: &[(f64, f64, f64)] = &[
    (0.80, 0.40, 0.90),
    (1.00, 0.65, 0.00),
    (0.60, 0.40, 0.90),
    (0.05, 0.70, 0.90),
    (0.55, 0.55, 0.20),
    (0.90, 0.70, 0.00),
    (0.85, 0.45, 0.55),
    (0.40, 0.80, 0.65),
    (0.75, 0.50, 0.30),
];

/// Convert HSV (h in degrees, s and v in 0..=1) to RGB.
fn hsv_to_rgb(h: f64, s: f64, v: f64) -> (f64, f64, f64) {
    let c = v * s;
    let h6 = (h / 60.0) % 6.0;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let (r, g, b) = if h6 < 1.0 {
        (c, x, 0.0)
    } else if h6 < 2.0 {
        (x, c, 0.0)
    } else if h6 < 3.0 {
        (0.0, c, x)
    } else if h6 < 4.0 {
        (0.0, x, c)
    } else if h6 < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    let m = v - c;
    (r + m, g + m, b + m)
}

/// Generate a fresh distinct colour for app number `index` (US-013), used
/// once the fixed palette has been exhausted. Golden-angle hue spacing keeps
/// successive generated colours visually distinct.
pub fn generated_colour(index: usize) -> (f64, f64, f64) {
    let hue = (index as f64 * 137.508 + 20.0) % 360.0;
    hsv_to_rgb(hue, 0.65, 0.85)
}

/// Assign stable colours to user applications in display order (US-013).
/// Existing colours are kept; a new application gets a palette colour that
/// differs from its immediate neighbours and is not already in use (or a
/// generated colour if the palette is exhausted).
pub fn assign_segment_colours(
    existing: &HashMap<String, (f64, f64, f64)>,
    order: &[String],
) -> HashMap<String, (f64, f64, f64)> {
    let mut result: HashMap<String, (f64, f64, f64)> = HashMap::new();
    let mut used: Vec<(f64, f64, f64)> = Vec::new();
    for id in order {
        if let Some(c) = existing.get(id) {
            result.insert(id.clone(), *c);
            used.push(*c);
        }
    }
    let mut generated_index = 0usize;
    for (i, id) in order.iter().enumerate() {
        if result.contains_key(id) {
            continue;
        }
        let prev = if i > 0 {
            result.get(&order[i - 1]).copied()
        } else {
            None
        };
        let next = order.get(i + 1).and_then(|n| result.get(n).copied());
        let forbidden = |c: (f64, f64, f64)| -> bool {
            prev == Some(c)
                || next == Some(c)
                || used.contains(&c)
                || c == SYSTEM_COLOUR
                || c == BACKGROUND_COLOUR
                || c == ALERT_RED
        };
        let mut chosen = USER_PALETTE.iter().copied().find(|c| !forbidden(*c));
        while chosen.is_none() {
            let c = generated_colour(generated_index);
            generated_index += 1;
            if !forbidden(c) {
                chosen = Some(c);
            }
        }
        let c = chosen.expect("colour chosen");
        result.insert(id.clone(), c);
        used.push(c);
    }
    result
}

/// Update a persistent user-application order (US-013) with the applications
/// currently present and return the ordered list with their usage values.
///
/// * Existing applications keep their position.
/// * New applications are appended (deterministic order by display name, then
///   identity), so existing applications don't move.
/// * Applications that are momentarily absent keep their slot: they are
///   returned with zero usage (so their wedge is empty but position/colour
///   are retained when they return).
/// Update a persistent per-chart user-application order (US-013) with the
/// applications currently present and return the ordered list with their usage
/// values.
///
/// * Existing applications keep their position.
/// * New applications are appended in `metric` order (descending), tiebreaker
///   display_name ascending, then identity, so existing applications don't
///   move. On a fresh start (empty order) every app is new and the whole User
///   category is sorted by the chart's metric.
/// * Applications that are momentarily absent keep their slot: they are
///   returned with zero usage (so their wedge is empty but position/colour
///   are retained when they return).
///
/// `metric` is the per-app usage value for the chart being drawn: CPU
/// (`t.1`) for Processor, memory RSS KB (`t.2`) for Memory, and disk I/O
/// (`t.3`) for Storage.
pub fn apply_segment_order(
    order: &mut Vec<(String, String)>,
    apps: &HashMap<String, (String, f64, u64, u64)>,
    metric: impl Fn(&(String, f64, u64, u64)) -> f64,
) -> Vec<(String, String, f64, u64, u64)> {
    let mut new_ids: Vec<String> = apps
        .keys()
        .filter(|id| !order.iter().any(|(i, _)| i == *id))
        .cloned()
        .collect();
    // New apps (and, on a fresh start, all apps) are appended sorted by the
    // chart's metric descending, tiebreaker display_name ascending, then
    // identity. Existing slots are never moved by this sort.
    new_ids.sort_by(|a, b| {
        let ma = metric(apps.get(a).unwrap());
        let mb = metric(apps.get(b).unwrap());
        let na = apps.get(a).map(|t| t.0.clone()).unwrap_or_default();
        let nb = apps.get(b).map(|t| t.0.clone()).unwrap_or_default();
        mb.partial_cmp(&ma)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(na.cmp(&nb))
            .then(a.cmp(b))
    });
    for id in new_ids {
        let name = apps[&id].0.clone();
        order.push((id, name));
    }
    order
        .iter()
        .map(|(id, stored_name)| match apps.get(id) {
            Some((name, cpu, mem, disk)) => (id.clone(), name.clone(), *cpu, *mem, *disk),
            None => (id.clone(), stored_name.clone(), 0.0, 0, 0),
        })
        .collect()
}

fn make_seg(
    name: &str,
    cat: crate::core::model::ProcessCategory,
    cpu: f64,
    mem: f64,
    disk: u64,
) -> crate::core::model::Segment {
    let colour = match cat {
        crate::core::model::ProcessCategory::System => Some(SYSTEM_COLOUR),
        crate::core::model::ProcessCategory::Background => Some(BACKGROUND_COLOUR),
        crate::core::model::ProcessCategory::User => None,
    };
    crate::core::model::Segment {
        name: name.to_string(),
        category: cat,
        cpu_percent: cpu,
        mem_percent: mem,
        disk_activity_bps: disk,
        colour,
    }
}

/// Compute (segment index, start angle, sweep angle) for every positive-width
/// wedge of a chart, starting at the top of the pie (-PI/2) and going
/// clockwise. Shared by the wedge and label drawing so labels sit on their
/// wedges.
pub fn wedge_angles(chart: &PieChartData) -> Vec<(usize, f64, f64)> {
    let total = chart.total;
    if total <= 0.0 {
        return Vec::new();
    }
    let mut start = -std::f64::consts::PI / 2.0;
    let mut out = Vec::new();
    for (i, seg) in chart.segments.iter().enumerate() {
        let value = match chart.title.as_str() {
            "Memory" => seg.mem_percent,
            "Storage" => seg.disk_activity_bps as f64,
            _ => seg.cpu_percent,
        };
        let sweep = (value / total) * 2.0 * std::f64::consts::PI;
        if sweep > 0.0 {
            out.push((i, start, sweep));
        }
        start += sweep;
    }
    out
}

/// Minimum wedge sweep (radians) before a segment gets a label. Tiny slices
/// are skipped so their labels don't overlap into an unreadable mess — except
/// the Background category, which must always be labelled when rendered.
pub const MIN_LABEL_SWEEP: f64 = 0.18;

/// Whether a segment wedge should be labelled. The Background category always
/// gets a label whenever it is rendered (positive sweep); other tiny slices
/// are still skipped.
pub fn segment_has_label(seg: &crate::core::model::Segment, sweep: f64) -> bool {
    if sweep <= 0.0 {
        return false;
    }
    seg.category == ProcessCategory::Background || sweep >= MIN_LABEL_SWEEP
}

fn draw_pie_chart(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    chart: &PieChartData,
    settings: &crate::core::model::Settings,
    in_drilldown: bool,
    identities: &[Option<String>],
) -> Vec<((i32, i32, i32, i32), Option<String>)> {
    let font_px = effective_font_size_px(settings);
    let (center_x, center_y, radius) = pie_geometry_for(width, height, font_px);

    let colors: &[(f64, f64, f64)] = &[
        SYSTEM_COLOUR,
        BACKGROUND_COLOUR,
        USER_PALETTE[0],
        USER_PALETTE[1],
        USER_PALETTE[2],
        USER_PALETTE[3],
        USER_PALETTE[4],
        USER_PALETTE[5],
    ];

    let total: f64 = chart.total;
    if total <= 0.0 {
        draw_placeholder(cr, width, height, &chart.title, settings);
        return Vec::new();
    }

    // When chart is alerted, color the problem segment red: the specific
    // alerted segment if known (e.g. a pinned/stuck app), else the largest.
    let alerted = chart.alert_state.is_busy();
    let max_idx = if alerted {
        chart.alert_segment.or_else(|| {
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
        })
    } else {
        None
    };
    let wedges = wedge_angles(chart);
    for &(i, start, sweep) in &wedges {
        let (r, g, b) = if alerted && max_idx == Some(i) {
            // Red for the problem segment.
            ALERT_RED
        } else {
            // Stable per-segment colour (US-013); fall back to the palette by
            // index only when no colour has been assigned.
            chart.segments[i].colour.unwrap_or(colors[i % colors.len()])
        };
        cr.set_source_rgb(r, g, b);
        // A pie wedge needs an explicit line to the centre and a close_path;
        // arc() alone only traces the outer edge, producing a floating arc.
        cr.move_to(center_x, center_y);
        cr.arc(center_x, center_y, radius, start, start + sweep);
        cr.close_path();
        let _ = cr.fill();
    }

    // Always draw the circumference outline of the pie, regardless of
    // how much is used, so the user can see the full capacity circle.
    cr.set_source_rgb(0.6, 0.6, 0.6);
    cr.set_line_width(1.5);
    cr.arc(center_x, center_y, radius, 0.0, 2.0 * std::f64::consts::PI);
    let _ = cr.stroke();

    // Labels.
    let (font_family, _) = system_ui_font();
    let font_px = effective_font_size_px(settings);

    if in_drilldown {
        // Drill-down mode: stack labels on the left and right sides of the
        // drawing area (left-justified on the left, right-justified on the
        // right), draw leader lines to their wedges, and show full names
        // without truncation. Returns label bounding boxes for hit testing.
        let mut left_side: Vec<(usize, f64, String, f64, f64, f64, f64)> = Vec::new(); // (idx, wedge_y, label, w, h, x_bearing, x_advance)
        let mut right_side: Vec<(usize, f64, String, f64, f64, f64, f64)> = Vec::new();

        for &(i, start, sweep) in &wedges {
            let seg = &chart.segments[i];
            // Skip zero-size segments (no visible wedge).
            if sweep <= 0.0 {
                continue;
            }
            // In drill-down mode, every segment gets a label (even tiny ones);
            // in the three-pie view, tiny non-background segments are skipped.
            if !in_drilldown && !segment_has_label(seg, sweep) {
                continue;
            }
            let mid = start + sweep / 2.0;
            let label = seg.name.clone();
            // Set font before measuring so extents use the correct size.
            cr.select_font_face(
                &font_family,
                cairo::FontSlant::Normal,
                cairo::FontWeight::Normal,
            );
            cr.set_font_size(font_px);
            let extents = cr.text_extents(&label).expect("text extents");
            let w = extents.width();
            let h = extents.height();
            let xb = extents.x_bearing();
            let yb = extents.y_bearing();
            let wedge_y = center_y + radius * mid.sin();
            if mid.cos() < 0.0 {
                left_side.push((i, wedge_y, label, w, h, xb, yb));
            } else {
                right_side.push((i, wedge_y, label, w, h, xb, yb));
            }
        }

        // Sort each side by the vertical centre of its wedge so labels stack
        // in wedge order.
        left_side.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));
        right_side.sort_by(|a, b| a.1.partial_cmp(&b.1).unwrap_or(std::cmp::Ordering::Equal));

        let margin = 8.0; // keep labels within canvas vertically
        let mut label_boxes: Vec<((i32, i32, i32, i32), Option<String>)> = Vec::new();

        // Vertical stack lines sit between the pie edge and canvas edges.
        // Left labels left-align to stack_line_x_left (text starts at line,
        // extends rightward toward pie). Right labels right-align to
        // stack_line_x_right (text ends at line, extends leftward toward pie).
        // A leader line spans from the text's pie-side edge + gap to the wedge
        // midpoint on the pie circumference.
        let padding = 16.0;
        let max_gap_left = center_x - radius - padding;
        let max_gap_right = (width - center_x) - radius - padding;
        let max_gap = max_gap_left.min(max_gap_right);
        let stack_line_gap = if max_gap >= 200.0 { 200.0 } else { max_gap };
        let label_line_gap = 10.0; // space between stack line and label text
        let stack_line_x_left = center_x - radius - stack_line_gap;
        let stack_line_x_right = center_x + radius + stack_line_gap;

        // Draw stacked labels on one side of the pie.
        let mut draw_stacked =
            |side: &mut Vec<(usize, f64, String, f64, f64, f64, f64)>,
             align_left: bool,
             label_boxes: &mut Vec<((i32, i32, i32, i32), Option<String>)>| {
                let mut placed: Vec<(f64, f64)> = Vec::new(); // (box_top, box_bottom) of placed label boxes
                let pad = 4.0; // clickable area extends pad beyond text on each side
                               // If this side has more labels than fit vertically, hide the
                               // smallest-sweep labels (keeping the largest visible) so the
                               // remainder can be placed without overlap. Without this the
                               // greedy placer runs out of room and piles labels on top of
                               // each other at the bottom of the canvas.
                let sweep_map: HashMap<usize, f64> = wedge_angles(chart)
                    .iter()
                    .map(|&(idx, _, sw)| (idx, sw))
                    .collect();
                let items: Vec<(usize, f64, f64)> = side
                    .iter()
                    .map(|it| (it.0, it.4, *sweep_map.get(&it.0).unwrap_or(&0.0)))
                    .collect();
                let box_h = |h: f64| h + 2.0 * pad;
                let available = height - 2.0 * margin;
                let mut hidden: HashSet<usize> = HashSet::new();
                loop {
                    let kept: Vec<(usize, f64, f64)> = items
                        .iter()
                        .copied()
                        .filter(|it| !hidden.contains(&it.0))
                        .collect();
                    let need: f64 = kept.iter().map(|it| box_h(it.1)).sum::<f64>()
                        + 2.0 * (kept.len().saturating_sub(1)) as f64;
                    if need <= available || kept.len() <= 1 {
                        break;
                    }
                    let victim = kept
                        .iter()
                        .min_by(|a, b| {
                            a.2.partial_cmp(&b.2)
                                .unwrap_or(std::cmp::Ordering::Equal)
                                .then(a.0.cmp(&b.0))
                        })
                        .copied()
                        .unwrap();
                    hidden.insert(victim.0);
                    let name = side
                        .iter()
                        .find(|it| it.0 == victim.0)
                        .map(|it| it.2.clone())
                        .unwrap_or_default();
                    log::debug!(
                        "label '{name}': HIDDEN (overflow: {} labels need {:.0}px, only {:.0}px available); hiding smallest-sweep",
                        kept.len(),
                        need,
                        available
                    );
                }
                for (i, wedge_y, label, w, h, xb, yb) in side.iter() {
                    if hidden.contains(i) {
                        continue;
                    }
                    let identity = identities.get(*i).and_then(|o| o.clone());

                    let x = if align_left {
                        // Left-align label to stack line: text starts at justification line.
                        stack_line_x_left - xb
                    } else {
                        // Right-align label to stack line: text ends at justification line.
                        stack_line_x_right - xb - w
                    };

                    // Default: label vertically centred on its wedge's midpoint.
                    // Baseline is at y + h/4, text occupies [y + h/4 + yb, y + h/4 + yb + h].
                    let mut y = wedge_y - h / 2.0;
                    let side_tag = if align_left { "L" } else { "R" };
                    log::debug!(
                        "label '{label}' (idx {i}, side {side_tag} wedge_y={wedge_y:.1}, h={h:.1}, yb={yb:.1}): initial y={y:.1}"
                    );

                    // Shift down to avoid overlapping previously placed label boxes.
                    // Box bounds extend pad beyond text on each side, so overlap is
                    // checked on box bounds (not text bounds) to keep click targets
                    // from colliding.
                    let mut attempts = 0;
                    let mut placed_ok = false;
                    loop {
                        let text_top = y + h / 4.0 + *yb;
                        let text_bottom = text_top + h;
                        let box_top = text_top - pad;
                        let box_bottom = text_bottom + pad;
                        let overlaps: Vec<(f64, f64)> = placed
                            .iter()
                            .copied()
                            .filter(|(pt, pb)| box_top < *pb + 2.0 && box_bottom + 2.0 > *pt)
                            .collect();
                        if overlaps.is_empty() {
                            placed_ok = true;
                            break;
                        }
                        let max_pb = overlaps.iter().map(|(_, pb)| *pb).fold(f64::MIN, f64::max);
                        // To clear all overlapping boxes: text_top_new >= max_pb + 2.0 + pad
                        let text_top_down = max_pb + 2.0 + pad;
                        let box_bottom_down = text_top_down + h + pad;
                        if text_top_down > text_top && box_bottom_down < height - margin {
                            y = text_top_down - h / 4.0 - *yb;
                            log::debug!(
                                "label '{label}': shift DOWN -> y={y:.1} (box_top={:.1}, box_bottom={:.1}) clearing {} box(es), max_pb={max_pb:.1}",
                                y + h / 4.0 + *yb - pad,
                                y + h / 4.0 + *yb + h + pad,
                                overlaps.len()
                            );
                        } else {
                            let min_pt =
                                overlaps.iter().map(|(pt, _)| *pt).fold(f64::MAX, f64::min);
                            // To place above: text_top_new + h + pad <= min_pt - 2.0
                            let text_top_up = min_pt - 2.0 - h - pad;
                            let box_top_up = text_top_up - pad;
                            if text_top_up < text_top && box_top_up > margin {
                                y = text_top_up - h / 4.0 - *yb;
                                log::debug!(
                                    "label '{label}': shift UP -> y={y:.1} (box_top={:.1}, box_bottom={:.1}) clearing {} box(es), min_pt={min_pt:.1}",
                                    y + h / 4.0 + *yb - pad,
                                    y + h / 4.0 + *yb + h + pad,
                                    overlaps.len()
                                );
                            } else {
                                log::debug!(
                                    "label '{label}': GAVE UP shifting (no space; min_pt={min_pt:.1}, margin={margin:.1}, height={height:.1}); will scan for a free slot or hide"
                                );
                                break;
                            }
                        }
                        attempts += 1;
                        if attempts > 100 {
                            log::debug!(
                                "label '{label}': GAVE UP at 100 iterations (last y={y:.1}, overlaps={} boxes); will scan for a free slot or hide",
                                overlaps.len()
                            );
                            break;
                        }
                    }
                    if !placed_ok {
                        // Safety: the greedy couldn't find a spot (e.g. it oscillated
                        // between two boxes). Scan for a free, fully on-canvas box
                        // position by BOX TOP (not by y), so a negative y bearing
                        // can't push the box off-canvas; if none, hide it.
                        let bh = h + 2.0 * pad;
                        let max_bt = (height - margin - bh).max(margin);
                        let mut bt = margin;
                        let mut placed_y: Option<f64> = None;
                        while bt <= max_bt + 1e-9 {
                            let bb = bt + bh;
                            let free = !placed
                                .iter()
                                .any(|(pt, pb)| bt < *pb + 2.0 && bb + 2.0 > *pt);
                            if free {
                                placed_y = Some(bt - h / 4.0 - *yb + pad);
                                break;
                            }
                            bt += 1.0;
                        }
                        match placed_y {
                            Some(yy) => y = yy,
                            None => {
                                log::debug!(
                                    "label '{label}': HIDDEN — no free on-canvas slot (capacity full)"
                                );
                                continue;
                            }
                        }
                    }
                    // Clamp the box (not y) into the canvas and re-verify; if the
                    // clamp would cause an overlap, hide rather than pile on.
                    let bh = h + 2.0 * pad;
                    let min_bt = margin;
                    let max_bt = (height - margin - bh).max(margin);
                    let mut box_top = y + h / 4.0 + *yb - pad;
                    if box_top < min_bt || box_top > max_bt {
                        box_top = box_top.clamp(min_bt, max_bt);
                        y = box_top - h / 4.0 - *yb + pad;
                    }
                    let final_box_top = y + h / 4.0 + *yb - pad;
                    let final_box_bottom = final_box_top + bh;
                    let overlaps_now: Vec<(f64, f64)> = placed
                        .iter()
                        .copied()
                        .filter(|(pt, pb)| {
                            final_box_top < *pb + 2.0 && final_box_bottom + 2.0 > *pt
                        })
                        .collect();
                    if !overlaps_now.is_empty() {
                        log::debug!(
                            "label '{label}': HIDDEN — placement/clamp overlaps {} box(es) at box_top={final_box_top:.1}",
                            overlaps_now.len()
                        );
                        continue;
                    }
                    log::debug!(
                        "label '{label}': FINAL y={y:.1} box_top={final_box_top:.1} box_bottom={final_box_bottom:.1} size=({w:.1}x{h:.1}) overlaps_with=[] (of {} placed)",
                        placed.len()
                    );

                    // Leader line from the label edge nearest the pie to the wedge
                    // midpoint on the circumference.
                    let mid = wedge_angles(chart)
                        .iter()
                        .find(|(idx, _, _)| *idx == *i)
                        .map(|(_, start, sweep)| start + sweep / 2.0)
                        .unwrap_or(0.0);
                    let wedge_x = center_x + radius * mid.cos();
                    let wedge_y_pt = center_y + radius * mid.sin();
                    let (line_start_x, line_start_y) = if align_left {
                        // Line starts at text right edge + gap, goes to pie.
                        (x + xb + w + label_line_gap, y + h / 4.0 + *yb / 2.0)
                    } else {
                        // Line ends at text left edge - gap, comes from pie.
                        (x + xb - label_line_gap, y + h / 4.0 + *yb / 2.0)
                    };
                    cr.set_source_rgb(0.15, 0.15, 0.15);
                    cr.set_line_width(0.5);
                    cr.move_to(line_start_x, line_start_y);
                    cr.line_to(wedge_x, wedge_y_pt);
                    let _ = cr.stroke();

                    // Draw the label.
                    cr.set_source_rgb(0.15, 0.15, 0.15);
                    cr.select_font_face(
                        &font_family,
                        cairo::FontSlant::Normal,
                        cairo::FontWeight::Normal,
                    );
                    cr.set_font_size(font_px);
                    cr.move_to(x, y + h / 4.0);
                    let _ = cr.show_text(&label);

                    // Store the label box (with padding) for hit testing.
                    // Box bounds match what overlap avoidance tracked so click
                    // targets never collide.
                    let text_top = y + h / 4.0 + *yb;
                    let text_bottom = text_top + h;
                    let rect = (
                        (x + xb - pad) as i32,
                        (text_top - pad) as i32,
                        (w + 2.0 * pad) as i32,
                        (text_bottom - text_top + 2.0 * pad) as i32,
                    );
                    label_boxes.push((rect, identity));

                    placed.push((text_top - pad, text_bottom + pad));
                }
                // Summary of every placed box on this side and pairwise overlaps.
                log::debug!(
                    "=== stacked labels ({}) done: {} boxes ===",
                    if align_left { "left" } else { "right" },
                    placed.len()
                );
                for (n, &(bt, bb)) in placed.iter().enumerate() {
                    let overlapping_with: Vec<usize> = placed
                        .iter()
                        .enumerate()
                        .filter(|&(m, &(ot, ob))| m != n && bt < ob + 2.0 && bb + 2.0 > ot)
                        .map(|(m, _)| m)
                        .collect();
                    log::debug!(
                        "  box[{n}]: top={bt:.1} bottom={bb:.1} overlaps_boxes={overlapping_with:?}",
                        n = n,
                        bt = bt,
                        bb = bb,
                        overlapping_with = overlapping_with
                    );
                }
            };

        let mut left_side_mut = left_side;
        let mut right_side_mut = right_side;
        draw_stacked(&mut left_side_mut, true, &mut label_boxes);
        draw_stacked(&mut right_side_mut, false, &mut label_boxes);

        return label_boxes;
    }

    // Three-pie view: labels sit on their wedge edges (existing behaviour).
    // Full names in drill-down were handled above; here we truncate.
    let label_offset = label_offset_px(font_px);
    for &(i, start, sweep) in &wedges {
        let seg = &chart.segments[i];
        if !segment_has_label(seg, sweep) {
            continue;
        }
        let mid = start + sweep / 2.0;
        let lx = center_x + (radius + label_offset) * mid.cos();
        let ly = center_y + (radius + label_offset) * mid.sin();
        cr.set_source_rgb(0.15, 0.15, 0.15);
        cr.select_font_face(
            &font_family,
            cairo::FontSlant::Normal,
            cairo::FontWeight::Normal,
        );
        cr.set_font_size(font_px);
        // In drill-down mode the chart fills a wide area with plenty of
        // lateral space, so show the full segment name without truncation.
        // In the three-pie view, truncate long names so labels don't overlap.
        let label = if in_drilldown {
            seg.name.clone()
        } else {
            short_name(&seg.name)
        };
        let extents = cr.text_extents(&label).expect("text extents");
        let w = extents.width();
        let h = extents.height();
        // Keep labels inside the drawing area so they aren't clipped at the
        // tile edge now that the pie fills most of the area.
        let half = w / 2.0 + 2.0;
        let lx = if half * 2.0 <= width {
            lx.clamp(half, width - half)
        } else {
            center_x
        };
        cr.move_to(lx - w / 2.0, ly + h / 4.0);
        let _ = cr.show_text(&label);
    }

    Vec::new()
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

fn draw_placeholder(
    cr: &cairo::Context,
    width: f64,
    height: f64,
    title: &str,
    settings: &crate::core::model::Settings,
) {
    let font_px = effective_font_size_px(settings);
    let (cx, cy, radius) = pie_geometry_for(width, height, font_px);
    cr.set_source_rgb(0.82, 0.82, 0.82);
    let _ = cr.arc(cx, cy, radius, 0.0, 2.0 * std::f64::consts::PI);
    let _ = cr.fill();
    cr.set_source_rgb(0.45, 0.45, 0.45);
    let (font_family, _) = system_ui_font();
    cr.select_font_face(
        &font_family,
        cairo::FontSlant::Normal,
        cairo::FontWeight::Normal,
    );
    cr.set_font_size(font_px);
    let extents = cr.text_extents(title).expect("text extents");
    let w = extents.width();
    let h = extents.height();
    cr.move_to(width / 2.0 - w / 2.0, cy + h / 4.0);
    let _ = cr.show_text(title);
}

/// Determine which pie segment (if any) is under the given screen coordinates.
/// Returns the segment name if a segment is under the position.

/// Make a dialog transient for the main application window, so GTK doesn't
/// warn "GtkDialog mapped without a transient parent".
fn set_transient_parent<W: IsA<gtk4::Window>>(dialog: &W, state: &Rc<RefCell<AppState>>) {
    if let Some(win) = state.borrow().main_window.borrow().clone() {
        dialog.set_transient_for(Some(&win));
    }
}

/// Show an about dialog with app information.
fn show_about_dialog(state: &Rc<RefCell<AppState>>) {
    let dialog = gtk4::MessageDialog::builder()
        .modal(true)
        .destroy_with_parent(true)
        .message_type(gtk4::MessageType::Info)
        .buttons(gtk4::ButtonsType::Ok)
        .title("About Why Slow")
        .text("Why Slow")
        .secondary_text("A lightweight GTK4 app that shows Processor, Memory, and Storage usage as pie charts to help you understand why your computer is slow.")
        .build();
    set_transient_parent(&dialog, state);
    dialog.present();
}

/// App definitions dialog (US-006): the shared app list (System/Background
/// checkboxes off by default, scrollable list ordered by display name, filter
/// box, single selection). Selecting an entry opens the Application properties
/// editing window (same as from a drilldown segment).
fn show_allocation_manager(state: &Rc<RefCell<AppState>>) {
    let os = state.borrow().os.clone();
    let allocations = state.borrow().db.load_allocations(&os).unwrap_or_default();

    let dialog = gtk4::Dialog::builder()
        .title("App definitions")
        .modal(true)
        .destroy_with_parent(true)
        .default_width(600)
        .default_height(480)
        .build();
    set_transient_parent(&dialog, state);
    let content = dialog.content_area();
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_spacing(8);

    let hint = gtk4::Label::builder()
        .label("Select an application to edit its definition.")
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    content.append(&hint);

    let (panel_box, panel) = build_app_list_panel(&allocations);
    content.append(&panel_box);

    let close_btn = gtk4::Button::with_label("Close");
    close_btn.set_halign(gtk4::Align::End);
    let dlg_close = dialog.clone();
    close_btn.connect_clicked(move |_| {
        dlg_close.close();
    });
    content.append(&close_btn);

    // Selecting an entry opens the Application properties editing window.
    // Once it closes, refresh the definitions list with current data.
    {
        let state_sel = state.clone();
        let rows_sel = panel.rows.clone();
        let list = panel.list_box.clone();
        let dlg_refresh = dialog.clone();
        panel.list_box.connect_row_selected(move |list, row| {
            let Some(row) = row else { return };
            let idx = row.index() as usize;
            let Some((alloc, _, _)) = rows_sel.get(idx) else {
                return;
            };
            let identity = alloc.launch_identity.clone();
            // Clear selection so the entry can be selected again later.
            list.unselect_all();
            let st = state_sel.clone();
            let props = show_application_properties(&st, &identity);
            let st_closed = state_sel.clone();
            let dlg_c = dlg_refresh.clone();
            props.connect_destroy(move |_| {
                // Only refresh while the app's main window is still open (not
                // during application shutdown).
                let main_alive = st_closed
                    .borrow()
                    .main_window
                    .borrow()
                    .as_ref()
                    .map(|w| w.is_visible())
                    .unwrap_or(false);
                if !main_alive {
                    return;
                }
                // Refresh the definitions dialog: close and reopen with the
                // latest allocations (names/categories may have changed).
                close_dialog(&dlg_c);
                show_allocation_manager(&st_closed);
            });
        });
        let _ = list;
    }

    dialog.present();
    panel.filter_entry.grab_focus();
}

/// Default display name for the Application properties window: just the
/// binary name (file name of the binary path), not the full path/launch
/// identity. E.g. "/usr/bin/cinnamon" → "cinnamon";
/// "/opt/google/chrome/chrome --profile-directory=Work" → "chrome".
pub fn default_display_name(launch_identity: &str) -> String {
    let path = crate::platform::linux::proc::binary_path_from_identity(launch_identity);
    std::path::Path::new(path)
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(path)
        .to_string()
}

/// Show the Application properties window for an application (US-010):
/// editable display name, category drop-down, binary list (add/edit/delete),
/// Merge, Save, and Cancel.
fn show_application_properties(
    state: &Rc<RefCell<AppState>>,
    launch_identity: &str,
) -> gtk4::Dialog {
    let os = state.borrow().os.clone();
    let allocations = state.borrow().db.load_allocations(&os).unwrap_or_default();
    let existing = allocations
        .iter()
        .find(|a| a.launch_identity == launch_identity)
        .cloned();

    let initial_name = existing
        .as_ref()
        .and_then(|a| a.display_name.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| default_display_name(launch_identity));
    let initial_category = existing
        .as_ref()
        .map(|a| a.category)
        .unwrap_or(ProcessCategory::User);
    let initial_binaries = match existing
        .as_ref()
        .map(|a| a.binaries.clone())
        .filter(|b| !b.is_empty())
    {
        Some(binaries) => binaries,
        // Default the binary list to the application's binary path so there
        // is something meaningful to save (and match against).
        None => vec![
            crate::platform::linux::proc::binary_path_from_identity(launch_identity).to_string(),
        ],
    };

    let dialog = gtk4::Dialog::builder()
        .title(format!("Application properties: {}", initial_name))
        .modal(true)
        .destroy_with_parent(true)
        .default_width(520)
        .default_height(420)
        .build();
    set_transient_parent(&dialog, state);
    let content = dialog.content_area();
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_spacing(8);

    // Display name.
    let name_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let name_lbl = gtk4::Label::builder()
        .label("Display name:")
        .halign(gtk4::Align::Start)
        .width_chars(16)
        .build();
    let name_entry = gtk4::Entry::builder()
        .text(&initial_name)
        .hexpand(true)
        .build();
    name_row.append(&name_lbl);
    name_row.append(&name_entry);
    content.append(&name_row);

    // Category drop-down.
    let cat_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .build();
    let cat_lbl = gtk4::Label::builder()
        .label("Category:")
        .halign(gtk4::Align::Start)
        .width_chars(16)
        .build();
    let cat_dd = gtk4::DropDown::from_strings(&["User", "Background", "System"]);
    let cat_pos = match initial_category {
        ProcessCategory::User => 0,
        ProcessCategory::Background => 1,
        ProcessCategory::System => 2,
    };
    cat_dd.set_selected(cat_pos);
    cat_row.append(&cat_lbl);
    cat_row.append(&cat_dd);
    content.append(&cat_row);

    // Binary list.
    let bin_lbl = gtk4::Label::builder()
        .label("Binaries that form this application:")
        .halign(gtk4::Align::Start)
        .build();
    content.append(&bin_lbl);

    let binaries_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(4)
        .build();
    content.append(&binaries_box);

    fn add_binary_row(binaries_box: &gtk4::Box, text: &str) {
        let row = gtk4::Box::builder()
            .orientation(gtk4::Orientation::Horizontal)
            .spacing(6)
            .build();
        let entry = gtk4::Entry::builder().text(text).hexpand(true).build();
        let remove = gtk4::Button::with_label("Remove");
        let row_clone = row.clone();
        remove.connect_clicked(move |_| {
            if let Some(parent) = row_clone.parent() {
                if let Ok(parent_box) = parent.downcast::<gtk4::Box>() {
                    parent_box.remove(&row_clone);
                }
            }
        });
        row.append(&entry);
        row.append(&remove);
        binaries_box.append(&row);
    }
    for b in &initial_binaries {
        add_binary_row(&binaries_box, b);
    }
    let add_bin_btn = gtk4::Button::with_label("Add binary");
    let binaries_box_add = binaries_box.clone();
    add_bin_btn.connect_clicked(move |_| {
        add_binary_row(&binaries_box_add, "");
    });
    content.append(&add_bin_btn);

    // Buttons: Merge..., Cancel, Save.
    let btn_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk4::Align::End)
        .build();

    let merge_btn = gtk4::Button::with_label("Merge…");
    let merge_state = state.clone();
    let merge_identity = launch_identity.to_string();
    let merge_dialog = dialog.clone();
    merge_btn.connect_clicked(move |_| {
        close_dialog(&merge_dialog);
        show_merge_targets_dialog(&merge_state, &merge_identity);
    });
    btn_box.append(&merge_btn);

    let cancel_btn = gtk4::Button::with_label("Cancel");
    let cancel_dialog = dialog.clone();
    cancel_btn.connect_clicked(move |_| {
        close_dialog(&cancel_dialog);
    });
    btn_box.append(&cancel_btn);

    let save_btn = gtk4::Button::with_label("Save");
    save_btn.add_css_class("suggested-action");
    let save_state = state.clone();
    let save_dialog = dialog.clone();
    let save_identity = launch_identity.to_string();
    let save_os = os.clone();
    save_btn.connect_clicked(move |_| {
        let name = name_entry.text().to_string();
        let category = match cat_dd.selected() {
            1 => ProcessCategory::Background,
            2 => ProcessCategory::System,
            _ => ProcessCategory::User,
        };
        // Collect binary entries from the binaries box rows.
        let mut binaries: Vec<String> = Vec::new();
        let mut row = binaries_box.first_child();
        while let Some(widget) = row {
            if let Ok(row_box) = widget.clone().downcast::<gtk4::Box>() {
                if let Some(entry) = row_box.first_child() {
                    if let Ok(entry) = entry.downcast::<gtk4::Entry>() {
                        let val = entry.text().trim().to_string();
                        if !val.is_empty() {
                            binaries.push(val);
                        }
                    }
                }
            }
            row = widget.next_sibling();
        }
        let mut st = save_state.borrow_mut();
        if let Err(e) = st.db.upsert_allocation(&crate::core::model::AppAllocation {
            id: None,
            launch_identity: save_identity.clone(),
            category,
            os: save_os.clone(),
            normal_ram_mb: existing.as_ref().and_then(|a| a.normal_ram_mb),
            override_source: crate::core::model::OverrideSource::User,
            display_name: if name.trim().is_empty() {
                None
            } else {
                Some(name)
            },
            archived: false,
            merged_into: None,
            binaries,
        }) {
            eprintln!("[why-slow] failed to save application properties: {e}");
        }
        rebuild_charts(&mut *st);
        drop(st);
        close_dialog(&save_dialog);
    });
    btn_box.append(&save_btn);
    content.append(&btn_box);

    dialog.present();
    dialog
}

/// Display label for an app-list entry (US-003): the display name if set,
/// else the binary name (file name of the launch identity's binary path).
pub fn app_list_label(alloc: &AppAllocation) -> String {
    if let Some(name) = alloc.display_name.as_deref() {
        if !name.trim().is_empty() {
            return name.to_string();
        }
    }
    default_display_name(&alloc.launch_identity)
}

/// Whether an allocation passes the System/Background visibility checkboxes
/// (US-001/US-002). User entries are always visible.
pub fn app_visible_with_checkboxes(
    alloc: &AppAllocation,
    show_system: bool,
    show_background: bool,
) -> bool {
    match alloc.category {
        ProcessCategory::System => show_system,
        ProcessCategory::Background => show_background,
        ProcessCategory::User => true,
    }
}

/// Filter matching (US-004): case-insensitive substring match against the
/// display label, any binary name, or any binary path in the binary list.
pub fn app_matches_filter(alloc: &AppAllocation, label: &str, filter: &str) -> bool {
    let f = filter.trim().to_lowercase();
    if f.is_empty() {
        return true;
    }
    let contains = |s: &str| s.to_lowercase().contains(&f);
    if contains(label) {
        return true;
    }
    alloc.binaries.iter().any(|b| {
        if contains(b) {
            return true;
        }
        // Also match on the binary name component of a path entry.
        let name = std::path::Path::new(b)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or(b);
        contains(name)
    })
}

/// Sorted app-list entries: alphabetical by display label (case-insensitive),
/// then by launch identity for a stable deterministic order (US-003).
pub fn sorted_app_list(allocations: &[AppAllocation]) -> Vec<AppAllocation> {
    let mut list: Vec<AppAllocation> = allocations.to_vec();
    list.sort_by(|a, b| {
        let la = app_list_label(a).to_lowercase();
        let lb = app_list_label(b).to_lowercase();
        la.cmp(&lb)
            .then_with(|| a.launch_identity.cmp(&b.launch_identity))
    });
    list
}

/// Shared app-list panel (US-001–US-004): filter box, System/Background
/// visibility checkboxes (unchecked by default), a scrollable single-selection
/// list ordered by display name, and an empty-state label.
struct AppListPanel {
    filter_entry: gtk4::SearchEntry,
    list_box: gtk4::ListBox,
    rows: Rc<Vec<(AppAllocation, String, gtk4::ListBoxRow)>>,
}

/// Build the shared app-list panel for a dialog.
fn build_app_list_panel(allocations: &[AppAllocation]) -> (gtk4::Box, AppListPanel) {
    let panel_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Vertical)
        .spacing(6)
        .hexpand(true)
        .vexpand(true)
        .build();

    // Filter box (US-004).
    let filter_entry = gtk4::SearchEntry::builder()
        .placeholder_text("Filter by name or binary…")
        .hexpand(true)
        .build();
    panel_box.append(&filter_entry);

    // Visibility checkboxes (US-001/US-002), unchecked by default.
    let check_row = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(12)
        .build();
    let show_system = gtk4::CheckButton::with_label("Show System apps");
    show_system.set_active(false);
    let show_background = gtk4::CheckButton::with_label("Show Background apps");
    show_background.set_active(false);
    check_row.append(&show_system);
    check_row.append(&show_background);
    panel_box.append(&check_row);

    // Scrollable, single-selection list (US-003).
    let scrolled = gtk4::ScrolledWindow::builder()
        .hexpand(true)
        .vexpand(true)
        .min_content_height(200)
        .build();
    panel_box.append(&scrolled);

    let list_box = gtk4::ListBox::builder()
        .selection_mode(gtk4::SelectionMode::Single)
        .build();
    scrolled.set_child(Some(&list_box));

    let mut rows: Vec<(AppAllocation, String, gtk4::ListBoxRow)> = Vec::new();
    for alloc in sorted_app_list(allocations) {
        let label = app_list_label(&alloc);
        let lbl = gtk4::Label::builder()
            .label(&label)
            .halign(gtk4::Align::Start)
            .margin_top(6)
            .margin_bottom(6)
            .margin_start(8)
            .margin_end(8)
            .build();
        let row = gtk4::ListBoxRow::new();
        row.set_child(Some(&lbl));
        list_box.append(&row);
        rows.push((alloc, label, row));
    }
    let rows = Rc::new(rows);

    // Empty-state label (US-004).
    let empty_label = gtk4::Label::builder()
        .label("No matching applications")
        .halign(gtk4::Align::Center)
        .vexpand(true)
        .build();
    empty_label.set_visible(rows.is_empty());
    panel_box.append(&empty_label);
    if rows.is_empty() {
        scrolled.set_visible(false);
    }

    // Apply checkbox visibility + filter to every row.
    let refresh: Rc<dyn Fn()> = {
        let rows = rows.clone();
        let filter = filter_entry.clone();
        let show_sys = show_system.clone();
        let show_bg = show_background.clone();
        let empty = empty_label.clone();
        let scrolled = scrolled.clone();
        let list = list_box.clone();
        Rc::new(move || {
            let text = filter.text().to_string();
            let sys = show_sys.is_active();
            let bg = show_bg.is_active();
            let mut any = false;
            for (alloc, label, row) in rows.iter() {
                let visible = app_visible_with_checkboxes(alloc, sys, bg)
                    && app_matches_filter(alloc, label, &text);
                row.set_visible(visible);
                any |= visible;
            }
            // If the selected row became hidden, clear the selection.
            if let Some(sel) = list.selected_row() {
                if !sel.is_visible() {
                    list.unselect_all();
                }
            }
            empty.set_visible(!any);
            scrolled.set_visible(any);
        })
    };
    filter_entry.connect_search_changed({
        let r = refresh.clone();
        move |_| r()
    });
    show_system.connect_toggled({
        let r = refresh.clone();
        move |_| r()
    });
    show_background.connect_toggled({
        let r = refresh.clone();
        move |_| r()
    });
    refresh();

    let panel = AppListPanel {
        filter_entry,
        list_box,
        rows,
    };
    (panel_box, panel)
}

/// Merge target selection dialog (US-005): presents the other application
/// definitions in the shared app list; selecting exactly one entry enables
/// the merge button, which merges the source app into it.
fn show_merge_targets_dialog(state: &Rc<RefCell<AppState>>, source_identity: &str) {
    let os = state.borrow().os.clone();
    let targets = state
        .borrow()
        .db
        .merge_targets(&os, source_identity)
        .unwrap_or_default();

    let dialog = gtk4::Dialog::builder()
        .title(format!("Merge {} into…", source_identity))
        .modal(true)
        .destroy_with_parent(true)
        .default_width(520)
        .default_height(480)
        .build();
    set_transient_parent(&dialog, state);
    let content = dialog.content_area();
    content.set_margin_top(12);
    content.set_margin_bottom(12);
    content.set_margin_start(12);
    content.set_margin_end(12);
    content.set_spacing(8);

    let hint = gtk4::Label::builder()
        .label("Select the application to merge into. Its binary list will include this app's binaries.")
        .halign(gtk4::Align::Start)
        .wrap(true)
        .build();
    content.append(&hint);

    let (panel_box, panel) = build_app_list_panel(&targets);
    content.append(&panel_box);

    let btn_box = gtk4::Box::builder()
        .orientation(gtk4::Orientation::Horizontal)
        .spacing(8)
        .halign(gtk4::Align::End)
        .build();
    content.append(&btn_box);

    let cancel_btn = gtk4::Button::with_label("Cancel");
    let dlg_c = dialog.clone();
    cancel_btn.connect_clicked(move |_| {
        close_dialog(&dlg_c);
    });
    btn_box.append(&cancel_btn);

    // Merge button: only available when exactly one entry is selected.
    let merge_btn = gtk4::Button::with_label("Merge into selected app");
    merge_btn.add_css_class("suggested-action");
    merge_btn.set_sensitive(false);
    {
        let list = panel.list_box.clone();
        let btn = merge_btn.clone();
        list.connect_row_selected(move |_, row| {
            btn.set_sensitive(row.is_some());
        });
    }
    let st = state.clone();
    let source = source_identity.to_string();
    let os_c = os.clone();
    let dlg = dialog.clone();
    let merge_list = panel.list_box.clone();
    let merge_rows = panel.rows.clone();
    merge_btn.connect_clicked(move |_| {
        let row = merge_list.selected_row();
        let target_id = row.and_then(|r| {
            merge_rows
                .get(r.index() as usize)
                .map(|(a, _, _)| a.launch_identity.clone())
        });
        let Some(target_id) = target_id else {
            return;
        };
        {
            let mut state = st.borrow_mut();
            let _ = state.db.merge_applications(&os_c, &source, &target_id);
            rebuild_charts(&mut *state);
        }
        close_dialog(&dlg);
    });
    btn_box.append(&merge_btn);

    dialog.present();
    panel.filter_entry.grab_focus();
}

/// Close a Dialog (gtk4::Dialog has close()).
fn close_dialog(dialog: &gtk4::Dialog) {
    dialog.close();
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
    set_transient_parent(&dialog, state);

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
    let swap_entry = add_row(
        "Memory swap threshold (KB/s):",
        &current.mem_swap_threshold_kb_per_sec.to_string(),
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
        let swap = swap_entry
            .text()
            .as_str()
            .parse::<f64>()
            .unwrap_or(current.mem_swap_threshold_kb_per_sec);

        let new_settings = crate::core::model::clamp_settings(&Settings {
            cpu_threshold_percent: cpu,
            mem_swap_threshold_kb_per_sec: swap,
            window_width: current.window_width,
            window_height: current.window_height,
            minimum_font_size_points: current.minimum_font_size_points,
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
    fn build_segments_puts_system_background_then_user_by_memory() {
        // Fresh start: empty order, apps added by apply_segment_order sort by
        // memory desc (tiebreaker name). build_segments emits System, Background,
        // then User in that order.
        let now = apps(&[
            ("small", "small", 1.0, 5),
            ("big", "big", 2.0, 100),
            ("mid", "mid", 3.0, 50),
        ]);
        let mut order = Vec::new();
        let ordered = apply_segment_order(&mut order, &now, |a| a.2 as f64);
        let user: Vec<(String, f64)> = ordered
            .iter()
            .map(|(_, n, c, _, _)| (n.clone(), *c))
            .collect();
        let segs = build_segments(&user, 5.0, 10.0, 20.0);
        assert_eq!(segs.len(), 5);
        assert_eq!(segs[0].name, "System");
        assert_eq!(segs[1].name, "Background processes");
        // User category in memory order: big (100), mid (50), small (5).
        let names: Vec<&str> = segs[2..].iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, vec!["big", "mid", "small"]);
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
    fn build_disk_segments_keeps_raw_byte_rates() {
        let user = vec![("firefox".to_string(), 3000)];
        let segs = build_disk_segments(&user, 1000.0, 1000.0, 5000.0);
        // Raw bps preserved; the renderer divides by chart.total (threshold).
        let system = segs
            .iter()
            .find(|s| s.category == ProcessCategory::System)
            .unwrap();
        assert_eq!(system.disk_activity_bps, 1000);
        let bg = segs
            .iter()
            .find(|s| s.category == ProcessCategory::Background)
            .unwrap();
        assert_eq!(bg.disk_activity_bps, 1000);
        let ff = segs
            .iter()
            .find(|s| s.category == ProcessCategory::User)
            .unwrap();
        assert_eq!(ff.disk_activity_bps, 3000);
    }

    #[test]
    fn build_disk_segments_zero_total_omits_system_background() {
        let user = vec![("firefox".to_string(), 3000)];
        let segs = build_disk_segments(&user, 0.0, 0.0, 0.0);
        assert_eq!(segs.len(), 1);
        assert_eq!(segs[0].category, ProcessCategory::User);
    }

    #[test]
    fn compose_storage_adds_unattributable_diskstats_as_system() {
        // Per-process I/O 3 MB/s, diskstats 8 MB/s, no swap, system procs 1 MB/s.
        let s = compose_storage(3_000_000, 8_000_000, 0, 1_000_000, 50_000_000);
        assert_eq!(s.unattributable_bps, 5_000_000);
        assert_eq!(s.sys_bps, 6_000_000); // 1M system process + 5M unattributable
        assert_eq!(s.used_bps, 8_000_000); // higher of the two
        assert_eq!(s.threshold_bps, 50_000_000);
        assert_eq!(s.swap_excluded_bps, 0);
    }

    #[test]
    fn compose_storage_uses_higher_of_pid_and_diskstats() {
        // Per-process I/O (9 MB/s) higher than diskstats (4 MB/s): no
        // unattributable, used = pid total.
        let s = compose_storage(9_000_000, 4_000_000, 0, 2_000_000, 50_000_000);
        assert_eq!(s.unattributable_bps, 0);
        assert_eq!(s.used_bps, 9_000_000);
        assert_eq!(s.sys_bps, 2_000_000);
    }

    #[test]
    fn compose_storage_excludes_swap_activity_from_busy_determination() {
        // Swap activity (6 MB/s) wholly within the unattributable portion.
        let s = compose_storage(2_000_000, 10_000_000, 6_000_000, 0, 50_000_000);
        assert_eq!(s.unattributable_bps, 8_000_000);
        assert_eq!(s.swap_excluded_bps, 6_000_000);
        // Remaining used: 2M pid + 2M unattributable = 4M (not 10M).
        assert_eq!(s.used_bps, 4_000_000);
    }

    #[test]
    fn compose_storage_no_swap_excluded_when_swap_within_attributable() {
        // Swap activity with no unattributable I/O cannot be excluded (cause
        // not determinable from diskstats).
        let s = compose_storage(5_000_000, 5_000_000, 1_000_000, 0, 50_000_000);
        assert_eq!(s.swap_excluded_bps, 0);
        assert_eq!(s.used_bps, 5_000_000);
    }

    // --- US-006: Startup Looking... state ---

    fn chart_with_smoothed(title: &str, smoothed: Option<f64>) -> PieChartData {
        PieChartData {
            title: title.to_string(),
            description: "d".into(),
            segments: vec![],
            total: 100.0,
            used_percent: 10.0,
            smoothed_percent: smoothed,
            alert_state: AlertState::Normal,
            alert_segment: None,
        }
    }

    #[test]
    fn is_looking_true_when_no_charts_yet() {
        assert!(is_looking(&[]));
    }

    #[test]
    fn is_looking_true_until_every_chart_has_a_smoothed_sample() {
        let charts = vec![
            chart_with_smoothed("Processor", Some(10.0)),
            chart_with_smoothed("Memory", None),
            chart_with_smoothed("Storage", Some(10.0)),
        ];
        assert!(is_looking(&charts));
    }

    #[test]
    fn is_looking_false_once_all_charts_have_samples() {
        let charts = vec![
            chart_with_smoothed("Processor", Some(10.0)),
            chart_with_smoothed("Memory", Some(20.0)),
            chart_with_smoothed("Storage", Some(30.0)),
        ];
        assert!(!is_looking(&charts));
    }

    // --- US-008: drilldown ---

    #[test]
    fn toggle_drilldown_enters_and_exits() {
        // Click from main view → drill into clicked chart.
        assert_eq!(
            toggle_drilldown(None, "Processor"),
            Some("Processor".to_string())
        );
        // Click same expanded chart again → return to main view.
        assert_eq!(toggle_drilldown(Some("Processor"), "Processor"), None);
        // Click another chart while expanded → switch to it.
        assert_eq!(
            toggle_drilldown(Some("Processor"), "Memory"),
            Some("Memory".to_string())
        );
    }

    // --- US-001/US-008: pie geometry / hit-testing ---

    fn proc_chart_for_hit_test() -> PieChartData {
        // System 20%, User chrome 40% (total 100): top half filled, bottom empty.
        PieChartData {
            title: "Processor".into(),
            description: "d".into(),
            segments: vec![
                make_seg("System", ProcessCategory::System, 20.0, 0.0, 0),
                make_seg("chrome", ProcessCategory::User, 40.0, 0.0, 0),
            ],
            total: 100.0,
            used_percent: 60.0,
            smoothed_percent: Some(60.0),
            alert_state: AlertState::Normal,
            alert_segment: None,
        }
    }

    #[test]
    fn segment_at_position_hits_first_segment_at_top() {
        let chart = proc_chart_for_hit_test();
        let (w, h) = (280.0, 280.0);
        let cx = w / 2.0;
        let cy = h / 2.0 - 8.0;
        // Just above the center, inside radius → first segment (starts at top).
        let idx = segment_at_position(&chart, cx, cy - 50.0, w, h);
        assert_eq!(idx, Some(0));
    }

    #[test]
    fn segment_at_position_outside_radius_is_none() {
        let chart = proc_chart_for_hit_test();
        assert_eq!(segment_at_position(&chart, 0.0, 0.0, 280.0, 280.0), None);
    }

    #[test]
    fn segment_at_position_in_empty_wedge_is_none() {
        let chart = proc_chart_for_hit_test();
        let (w, h) = (280.0, 280.0);
        let cx = w / 2.0;
        let cy = h / 2.0 - 8.0;
        // Bottom of pie ≈ angle PI (180°): segments cover only 60% (0..216°).
        // 216° < 180°? no: 0..216° includes 180°, so bottom is covered.
        // Use a 40%-only chart so the bottom (180°) is definitely empty.
        let mut empty = proc_chart_for_hit_test();
        empty.segments = vec![make_seg("chrome", ProcessCategory::User, 40.0, 0.0, 0)];
        empty.segments[0].cpu_percent = 40.0;
        assert_eq!(segment_at_position(&empty, cx, cy + 50.0, w, h), None);
    }

    #[test]
    fn pie_used_fraction_leaves_spare_capacity() {
        // 40% used of 100% capacity → 60% empty (never forced to fill).
        let chart = proc_chart_for_hit_test();
        let sum: f64 = chart.segments.iter().map(|s| s.cpu_percent).sum();
        assert!((sum / chart.total - 0.6).abs() < 1e-9);
    }

    // --- US-009: pause/resume ---

    #[test]
    fn paused_skips_sample_collection() {
        assert!(should_collect_sample(false)); // running → collect samples
        assert!(!should_collect_sample(true)); // paused → skip collection
    }

    #[test]
    fn toggled_pause_flips_state() {
        assert!(toggled_pause(false));
        assert!(!toggled_pause(true));
    }

    // --- wedge geometry / label alignment ---

    #[test]
    fn wedge_angles_start_at_top_and_leave_spare_capacity() {
        // System 25% + chrome 35% = 60% used of the 100% capacity circle.
        let mut chart = chart_with_smoothed("Memory", Some(60.0));
        chart.segments = vec![
            make_seg("System", ProcessCategory::System, 0.0, 25.0, 0),
            make_seg("chrome", ProcessCategory::User, 0.0, 35.0, 0),
        ];
        let wedges = wedge_angles(&chart);
        assert_eq!(wedges.len(), 2);
        // First wedge (System) starts at the top of the pie.
        assert!((wedges[0].1 - (-std::f64::consts::PI / 2.0)).abs() < 1e-9);
        // System sweep = 25% of 2π; chrome starts after System and sweeps 35%.
        let two_pi = 2.0 * std::f64::consts::PI;
        assert!((wedges[0].2 - 0.25 * two_pi).abs() < 1e-9);
        assert!((wedges[1].1 - (-std::f64::consts::PI / 2.0 + 0.25 * two_pi)).abs() < 1e-9);
        assert!((wedges[1].2 - 0.35 * two_pi).abs() < 1e-9);
        // Total sweep is 60% of the circle: 40% remains empty (spare memory).
        let total_sweep: f64 = wedges.iter().map(|w| w.2).sum();
        assert!((total_sweep - 0.60 * two_pi).abs() < 1e-9);
    }

    #[test]
    fn segment_at_position_finds_top_system_memory_segment() {
        // Regression: the System memory wedge is drawn at the top of the pie
        // (coloured blue); its label must align and a click there hits it.
        let mut chart = chart_with_smoothed("Memory", Some(60.0));
        chart.segments = vec![
            make_seg("System", ProcessCategory::System, 0.0, 25.0, 0),
            make_seg("chrome", ProcessCategory::User, 0.0, 35.0, 0),
        ];
        let (w, h) = (300.0, 300.0);
        let cx = w / 2.0;
        let cy = h / 2.0 - 8.0;
        // Just above centre → angle 0 from top → inside the System wedge.
        assert_eq!(segment_at_position(&chart, cx, cy - 50.0, w, h), Some(0));
        // Chromium wedge is clockwise after System (25%..60% of the circle).
        // 42.5% ≈ mid: angle from top = 0.425*2π → direction (sin, -cos).
        let a = 0.425 * 2.0 * std::f64::consts::PI;
        let px = cx + 50.0 * a.sin();
        let py = cy - 50.0 * a.cos();
        assert_eq!(segment_at_position(&chart, px, py, w, h), Some(1));
    }

    #[test]
    fn wedge_angles_empty_for_zero_total() {
        let mut chart = chart_with_smoothed("Memory", Some(0.0));
        chart.total = 0.0;
        chart.segments = vec![make_seg("System", ProcessCategory::System, 0.0, 10.0, 0)];
        assert!(wedge_angles(&chart).is_empty());
    }

    // --- Application properties window defaults ---

    #[test]
    fn default_display_name_is_binary_name_not_full_path() {
        assert_eq!(default_display_name("/usr/bin/cinnamon"), "cinnamon");
        assert_eq!(
            default_display_name("/usr/libexec/evolution-data-server/evolution-alarm-notify"),
            "evolution-alarm-notify"
        );
    }

    #[test]
    fn default_display_name_strips_profile_args() {
        assert_eq!(
            default_display_name("/opt/google/chrome/chrome --profile-directory=Work"),
            "chrome"
        );
        assert_eq!(default_display_name("/usr/bin/firefox -P Work"), "firefox");
    }

    #[test]
    fn default_display_name_falls_back_to_identity_when_no_path() {
        assert_eq!(default_display_name("chrome"), "chrome");
    }

    // --- segment -> launch identity mapping ---

    #[test]
    fn identities_for_segments_maps_user_segments_in_order() {
        let segments = vec![
            make_seg("System", ProcessCategory::System, 10.0, 0.0, 0),
            make_seg(
                "Background processes",
                ProcessCategory::Background,
                5.0,
                0.0,
                0,
            ),
            make_seg("chrome", ProcessCategory::User, 5.0, 0.0, 0),
            make_seg("kilo", ProcessCategory::User, 3.0, 0.0, 0),
        ];
        let ids = identities_for_segments(
            &segments,
            &[
                "/opt/google/chrome/chrome".to_string(),
                "/usr/bin/kilo".to_string(),
            ],
        );
        assert_eq!(
            ids,
            vec![
                None,
                None,
                Some("/opt/google/chrome/chrome".to_string()),
                Some("/usr/bin/kilo".to_string()),
            ]
        );
    }

    #[test]
    fn identities_for_segments_handles_duplicate_labels_for_different_apps() {
        // Two different apps with the same display label ("chrome" — e.g. a
        // real Chrome and a comm-only fallback process) must keep distinct
        // identities by segment index; name-keyed lookup would collide.
        let segments = vec![
            make_seg("chrome", ProcessCategory::User, 5.0, 0.0, 0),
            make_seg("chrome", ProcessCategory::User, 1.0, 0.0, 0),
        ];
        let ids = identities_for_segments(
            &segments,
            &[
                "/opt/google/chrome/chrome".to_string(),
                "chrome".to_string(),
            ],
        );
        assert_eq!(ids[0].as_deref(), Some("/opt/google/chrome/chrome"));
        assert_eq!(ids[1].as_deref(), Some("chrome"));
    }

    #[test]
    fn identities_for_segments_no_system_or_background_starts_with_user() {
        let segments = vec![make_seg("chrome", ProcessCategory::User, 5.0, 0.0, 0)];
        let ids = identities_for_segments(&segments, &["/opt/google/chrome/chrome".to_string()]);
        assert_eq!(ids, vec![Some("/opt/google/chrome/chrome".to_string())]);
    }

    // --- Label rules ---

    #[test]
    fn background_segment_is_always_labelled_when_rendered() {
        let bg = make_seg(
            "Background processes",
            ProcessCategory::Background,
            1.0,
            0.0,
            0,
        );
        // Tiny wedge (below the normal label threshold) still gets a label.
        assert!(segment_has_label(&bg, 0.05));
        assert!(segment_has_label(&bg, MIN_LABEL_SWEEP));
        // Not rendered (zero sweep) → no label.
        assert!(!segment_has_label(&bg, 0.0));
    }

    #[test]
    fn tiny_non_background_segments_still_skip_labels() {
        let user = make_seg("chrome", ProcessCategory::User, 0.1, 0.0, 0);
        assert!(!segment_has_label(&user, 0.05));
        assert!(segment_has_label(&user, MIN_LABEL_SWEEP));
        let system = make_seg("System", ProcessCategory::System, 0.1, 0.0, 0);
        assert!(!segment_has_label(&system, 0.05));
    }

    // --- Pie geometry: drilldown fills the available space ---

    #[test]
    fn pie_geometry_fills_the_smaller_dimension_less_label_room() {
        // Tests use an explicit font size (the system font varies by machine).
        let font_px = 10.0;
        let room = label_room_px(font_px);
        // 3-pie column: width is the limiting dimension.
        let (cx, cy, r) = pie_geometry_for(625.0, 700.0, font_px);
        assert_eq!(cx, 312.5);
        assert_eq!(cy, 342.0);
        assert!((r - (625.0 / 2.0 - room)).abs() < 1e-9);

        // Drilldown on a wide window: the chart spans the window width, so
        // height is the limiting dimension and the pie grows accordingly.
        let (_, _, r_drill) = pie_geometry_for(1900.0, 730.0, font_px);
        assert!((r_drill - (730.0 / 2.0 - room)).abs() < 1e-9);
        assert!(
            r_drill > r,
            "expanded chart must be larger than the 3-pie chart"
        );
        // The pie plus its label band fits inside the drawing area.
        assert!(r_drill + room <= 730.0 / 2.0 + 1e-9);
    }

    #[test]
    fn pie_geometry_never_returns_non_positive_radius() {
        let (_, _, r) = pie_geometry_for(10.0, 10.0, 10.0);
        assert!(r >= 10.0);
    }

    #[test]
    fn pie_geometry_leaves_more_room_for_larger_fonts() {
        let (_, _, small) = pie_geometry_for(400.0, 400.0, 10.0);
        let (_, _, large) = pie_geometry_for(400.0, 400.0, 20.0);
        assert!(large < small, "larger label font needs more label room");
    }

    // --- System default UI font for label text ---

    #[test]
    fn font_name_size_px_converts_points_and_pixels() {
        // "Sans 10" = 10 pt = 13.33 px at 96 dpi.
        assert!((font_name_size_px("Sans 10") - 96.0 / 7.2).abs() < 0.01);
        // A px suffix is already pixels (used for accessibility font sizes).
        assert!((font_name_size_px("Sans 16px") - 16.0).abs() < 0.01);
        // No size defaults to Pango's 10 pt.
        assert!((font_name_size_px("Cantarell") - 96.0 / 7.2).abs() < 0.01);
    }

    #[test]
    fn system_ui_font_returns_a_sane_family_and_pixel_size() {
        let (family, px) = system_ui_font();
        assert!(!family.is_empty());
        assert!(px >= 6.0 && px <= 200.0, "unexpected font size {px}");
    }

    #[test]
    fn effective_font_size_px_clamps_to_minimum() {
        // Without GTK initialized, system font falls back to 10 pt = 13.33 px.
        let default_settings = crate::core::model::Settings::default();
        let effective = effective_font_size_px(&default_settings);
        // 10 pt < 12 pt minimum → clamped to 12 pt = 16 px.
        assert!((effective - 16.0).abs() < 0.01);

        // Minimum below the system size → system size used.
        let low_min = crate::core::model::Settings {
            minimum_font_size_points: 8.0,
            ..default_settings
        };
        let effective_low = effective_font_size_px(&low_min);
        assert!((effective_low - (10.0 * 96.0 / 72.0)).abs() < 0.01);

        // Minimum above the system size → minimum used.
        let high_min = crate::core::model::Settings {
            minimum_font_size_points: 24.0,
            ..default_settings
        };
        let effective_high = effective_font_size_px(&high_min);
        assert!((effective_high - 24.0 * 96.0 / 72.0).abs() < 0.01);
    }

    // --- US-013: stable segment order and colours ---

    fn apps(list: &[(&str, &str, f64, u64)]) -> HashMap<String, (String, f64, u64, u64)> {
        list.iter()
            .map(|(id, name, cpu, mem)| (id.to_string(), (name.to_string(), *cpu, *mem, 0)))
            .collect()
    }

    #[test]
    fn segment_order_keeps_existing_slots_when_cpu_changes() {
        // Refresh 1: chrome heavier on memory (20) than kilo (10), so the
        // memory-sorted order is chrome, kilo.
        let first = apps(&[("chrome", "chrome", 50.0, 20), ("kilo", "kilo", 5.0, 10)]);
        let mut order = Vec::new();
        let r1 = apply_segment_order(&mut order, &first, |a| a.2 as f64);
        let ids1: Vec<&str> = r1.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(ids1, vec!["chrome", "kilo"]);

        // Refresh 2: CPU usage swapped (memory unchanged) — order must not move.
        let second = apps(&[("chrome", "chrome", 1.0, 20), ("kilo", "kilo", 90.0, 10)]);
        let r2 = apply_segment_order(&mut order, &second, |a| a.2 as f64);
        let ids2: Vec<&str> = r2.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(ids2, vec!["chrome", "kilo"]);
        assert_eq!(order.len(), 2);
    }

    #[test]
    fn segment_order_appends_new_apps_without_moving_existing() {
        let mut order = vec![("chrome".to_string(), "chrome".to_string())];
        let now = apps(&[
            ("chrome", "chrome", 1.0, 10),
            ("zed", "zed", 5.0, 20),
            ("alpha", "alpha", 5.0, 20),
        ]);
        let out = apply_segment_order(&mut order, &now, |a| a.2 as f64);
        let ids: Vec<&str> = out.iter().map(|a| a.0.as_str()).collect();
        // Existing stays first; new ones appended in deterministic name order.
        assert_eq!(ids, vec!["chrome", "alpha", "zed"]);
    }

    #[test]
    fn apply_segment_order_per_chart_uses_that_chart_metric() {
        // Same apps, different per-chart metrics => different orders, and each
        // is stable (slots preserved) on the next refresh.
        let mut apps: HashMap<String, (String, f64, u64, u64)> = HashMap::new();
        apps.insert("cpu_heavy".into(), ("cpu_heavy".into(), 90.0, 10, 0));
        apps.insert("mem_heavy".into(), ("mem_heavy".into(), 5.0, 1000, 0));
        apps.insert("disk_heavy".into(), ("disk_heavy".into(), 5.0, 50, 500));

        let mut proc_order = Vec::new();
        let proc = apply_segment_order(&mut proc_order, &apps, |a| a.1);
        let proc_ids: Vec<&str> = proc.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(proc_ids, vec!["cpu_heavy", "disk_heavy", "mem_heavy"]); // CPU desc

        let mut mem_order = Vec::new();
        let mem = apply_segment_order(&mut mem_order, &apps, |a| a.2 as f64);
        let mem_ids: Vec<&str> = mem.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(mem_ids, vec!["mem_heavy", "disk_heavy", "cpu_heavy"]); // RSS desc

        let mut disk_order = Vec::new();
        let disk = apply_segment_order(&mut disk_order, &apps, |a| a.3 as f64);
        let disk_ids: Vec<&str> = disk.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(disk_ids, vec!["disk_heavy", "cpu_heavy", "mem_heavy"]); // disk desc

        // Slots preserved on refresh: re-run with same ids, metric changed only
        // for a NEW app should not move existing slots.
        let mut proc_order2 = proc_order.clone();
        let proc2 = apply_segment_order(&mut proc_order2, &apps, |a| a.1);
        let proc2_ids: Vec<&str> = proc2.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(proc2_ids, proc_ids);
    }

    #[test]
    fn segment_order_fresh_start_sorts_user_by_memory_then_name() {
        // Empty order => all apps new => User category sorted by memory
        // descending, tiebreaker display_name ascending. (System/Background
        // are emitted first by build_segments/build_mem_segments.)
        let now = apps(&[
            ("zeta", "zeta", 1.0, 5),
            ("alpha", "alpha", 2.0, 100),
            ("mike", "mike", 3.0, 100),
            ("beta", "beta", 0.5, 50),
        ]);
        let mut order = Vec::new();
        let out = apply_segment_order(&mut order, &now, |a| a.2 as f64);
        let ids: Vec<&str> = out.iter().map(|a| a.0.as_str()).collect();
        // mem 100: alpha before mike (name tiebreaker); then beta (50); zeta (5).
        assert_eq!(ids, vec!["alpha", "mike", "beta", "zeta"]);
    }

    #[test]
    fn segment_order_keeps_slot_and_colour_for_absent_app() {
        let mut order = vec![
            ("chrome".to_string(), "chrome".to_string()),
            ("kilo".to_string(), "kilo".to_string()),
        ];
        // kilo is not running this refresh.
        let now = apps(&[("chrome", "chrome", 1.0, 10)]);
        let out = apply_segment_order(&mut order, &now, |a| a.2 as f64);
        let ids: Vec<&str> = out.iter().map(|a| a.0.as_str()).collect();
        assert_eq!(ids, vec!["chrome", "kilo"]);
        // Absent app gets zero usage (its wedge is empty) but keeps its slot.
        assert_eq!(out[1].2, 0.0);
        assert_eq!(out[1].3, 0);
    }

    #[test]
    fn assign_colours_keeps_existing_and_avoids_system_background_and_red() {
        let order = vec!["a".to_string(), "b".to_string()];
        let mut existing = HashMap::new();
        existing.insert("a".to_string(), (0.1, 0.2, 0.3));
        let colours = assign_segment_colours(&existing, &order);
        assert_eq!(colours["a"], (0.1, 0.2, 0.3));
        let cb = colours["b"];
        assert_ne!(cb, SYSTEM_COLOUR);
        assert_ne!(cb, BACKGROUND_COLOUR);
        assert_ne!(cb, ALERT_RED);
        // Adjacent segments differ.
        assert_ne!(colours["a"], cb);
    }

    #[test]
    fn assign_colours_never_repeats_adjacent_or_uses_fixed_colours() {
        let order: Vec<String> = (0..24).map(|i| format!("app{i}")).collect();
        let colours = assign_segment_colours(&HashMap::new(), &order);
        for id in &order {
            let c = colours[id];
            assert_ne!(c, SYSTEM_COLOUR);
            assert_ne!(c, BACKGROUND_COLOUR);
            assert_ne!(c, ALERT_RED);
        }
        for w in order.windows(2) {
            assert_ne!(colours[&w[0]], colours[&w[1]], "adjacent colours equal");
        }
        // Beyond the palette, colours are generated (not wrapped onto earlier ones).
        let first = colours[&order[0]];
        assert_ne!(colours[&order[USER_PALETTE.len()]], first);
    }

    #[test]
    fn assign_colours_is_stable_across_calls() {
        let order: Vec<String> = vec!["a".into(), "b".into(), "c".into()];
        let c1 = assign_segment_colours(&HashMap::new(), &order);
        let c2 = assign_segment_colours(&c1, &order);
        assert_eq!(c1, c2);
    }

    #[test]
    fn generated_colours_are_distinct() {
        let mut seen = Vec::new();
        for i in 0..10 {
            let c = generated_colour(i);
            assert!(!seen.contains(&c), "duplicate generated colour");
            seen.push(c);
        }
    }

    #[test]
    fn system_and_background_segments_have_fixed_colours() {
        let segs = build_segments(&[("chrome".to_string(), 10.0)], 5.0, 3.0, 100.0);
        assert_eq!(segs[0].category, ProcessCategory::System);
        assert_eq!(segs[0].colour, Some(SYSTEM_COLOUR));
        assert_eq!(segs[1].category, ProcessCategory::Background);
        assert_eq!(segs[1].colour, Some(BACKGROUND_COLOUR));
        // User segments have no colour until assigned per identity.
        assert_eq!(segs[2].colour, None);
    }

    #[test]
    fn background_keeps_green_colour_even_with_no_system_segment() {
        // With no System wedge, Background is index 0 but must still be green
        // (not the System blue as an index palette would give).
        let segs = build_segments(&[("chrome".to_string(), 10.0)], 0.0, 3.0, 100.0);
        assert_eq!(segs[0].category, ProcessCategory::Background);
        assert_eq!(segs[0].colour, Some(BACKGROUND_COLOUR));
    }

    // --- US-002: swap-activity memory alert ---

    #[test]
    fn swap_alert_active_compares_smoothed_rate_to_threshold() {
        use crate::core::model::DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC;
        assert!(!swap_alert_active(
            49.0,
            DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC
        ));
        assert!(swap_alert_active(
            50.0,
            DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC
        ));
        assert!(swap_alert_active(
            51.0,
            DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC
        ));
        // Threshold 0 always alerts (experimentation / forced alert).
        assert!(swap_alert_active(0.0, 0.0));
    }

    #[test]
    fn swap_alert_ignores_single_tick_page_blip() {
        // One 4 KiB page over a 2 s refresh is ~2 KB/s; the moving average
        // over 5 ticks must stay below the default threshold.
        use crate::core::model::DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC;
        let mut s = Smoother::new(5);
        let mut last = 0.0;
        for v in [2.0, 0.0, 0.0, 0.0, 0.0] {
            last = s.push(v).unwrap();
        }
        assert!(!swap_alert_active(
            last,
            DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC
        ));
    }

    #[test]
    fn swap_alert_triggers_for_sustained_activity() {
        use crate::core::model::DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC;
        let mut s = Smoother::new(5);
        let mut last = 0.0;
        for _ in 0..5 {
            last = s.push(200.0).unwrap();
        }
        assert!(swap_alert_active(
            last,
            DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC
        ));
    }

    // --- EPIC 003: app-list helpers (filter / visibility / order / label) ---

    fn alloc_for_list(
        identity: &str,
        cat: ProcessCategory,
        display: Option<&str>,
        bins: &[&str],
    ) -> AppAllocation {
        AppAllocation {
            id: None,
            launch_identity: identity.to_string(),
            category: cat,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: crate::core::model::OverrideSource::User,
            display_name: display.map(|s| s.to_string()),
            archived: false,
            merged_into: None,
            binaries: bins.iter().map(|b| b.to_string()).collect(),
        }
    }

    #[test]
    fn app_list_label_uses_display_name_else_binary_name() {
        let a = alloc_for_list(
            "/usr/bin/cinnamon",
            ProcessCategory::User,
            Some("Cinnamon Desktop"),
            &[],
        );
        assert_eq!(app_list_label(&a), "Cinnamon Desktop");
        let b = alloc_for_list("/usr/bin/cinnamon", ProcessCategory::User, None, &[]);
        assert_eq!(app_list_label(&b), "cinnamon");
        let c = alloc_for_list("/usr/bin/cinnamon", ProcessCategory::User, Some("   "), &[]);
        assert_eq!(app_list_label(&c), "cinnamon");
    }

    #[test]
    fn checkboxes_hide_system_and_background_by_default() {
        let sys = alloc_for_list("sys", ProcessCategory::System, Some("Sys"), &[]);
        let bg = alloc_for_list("bg", ProcessCategory::Background, Some("Bg"), &[]);
        let user = alloc_for_list("user", ProcessCategory::User, Some("User"), &[]);
        assert!(!app_visible_with_checkboxes(&sys, false, false));
        assert!(!app_visible_with_checkboxes(&bg, false, false));
        assert!(app_visible_with_checkboxes(&user, false, false));
        assert!(app_visible_with_checkboxes(&sys, true, false));
        assert!(!app_visible_with_checkboxes(&bg, true, false));
        assert!(app_visible_with_checkboxes(&bg, false, true));
        assert!(app_visible_with_checkboxes(&sys, true, true));
    }

    #[test]
    fn filter_matches_display_name_binary_name_and_binary_path_case_insensitive() {
        let a = alloc_for_list(
            "/opt/google/chrome/chrome",
            ProcessCategory::User,
            Some("Google Chrome"),
            &[
                "/opt/google/chrome/chrome",
                "/usr/lib/chromium/chrome-sandbox",
            ],
        );
        assert!(app_matches_filter(&a, "Google Chrome", "chrome"));
        assert!(app_matches_filter(&a, "Google Chrome", "GOOGLE"));
        assert!(app_matches_filter(&a, "Google Chrome", "chrome-sandbox"));
        assert!(app_matches_filter(&a, "Google Chrome", "/opt/google"));
        assert!(app_matches_filter(&a, "Google Chrome", "chromium"));
        assert!(!app_matches_filter(&a, "Google Chrome", "firefox"));
        // Empty filter matches everything.
        assert!(app_matches_filter(&a, "Google Chrome", ""));
        assert!(app_matches_filter(&a, "Google Chrome", "  "));
    }

    #[test]
    fn app_list_sorted_alphabetically_by_display_name() {
        let a = alloc_for_list("z", ProcessCategory::User, Some("Zed"), &[]);
        let b = alloc_for_list("a", ProcessCategory::User, Some("alpha"), &[]);
        let c = alloc_for_list("m", ProcessCategory::User, Some("Middle"), &[]);
        let sorted = sorted_app_list(&[a, b, c]);
        let labels: Vec<&str> = sorted
            .iter()
            .map(|x| x.display_name.as_deref().unwrap())
            .collect();
        assert_eq!(labels, vec!["alpha", "Middle", "Zed"]);
    }
}
