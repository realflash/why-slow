pub mod proc;
pub mod ui;

use crate::core::db::DefinitionsDb;
use crate::core::model::Settings;
use crate::platform::linux::proc::ProcessScanner;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::rc::Rc;

pub struct Platform {
    pub scanner: ProcessScanner,
    pub db: DefinitionsDb,
    pub settings: Rc<RefCell<Settings>>,
    pub charts: Rc<RefCell<Vec<crate::core::model::PieChartData>>>,
    pub os: String,
    pub right_click_target: Rc<RefCell<Option<(String, String, String)>>>,
    pub segment_identities: Rc<RefCell<HashMap<String, Vec<Option<String>>>>>,
    pub smoothers: Rc<RefCell<HashMap<String, crate::core::model::Smoother>>>,
    pub drilldown_target: Rc<RefCell<Option<String>>>,
    pub paused: Rc<RefCell<bool>>,
}

impl Platform {
    pub fn new(db_path: &Path, os: &str) -> Result<Self, Box<dyn std::error::Error>> {
        let db = DefinitionsDb::open(db_path)?;
        let settings = db.load_settings()?;
        let charts = Rc::new(RefCell::new(Vec::new()));
        let scanner = ProcessScanner::new(os);
        // One smoother per chart, 5-sample window (~10 seconds at 2s refresh).
        let mut smoothers = HashMap::new();
        smoothers.insert(
            "Processor".to_string(),
            crate::core::model::Smoother::new(5),
        );
        smoothers.insert("Memory".to_string(), crate::core::model::Smoother::new(5));
        smoothers.insert("Storage".to_string(), crate::core::model::Smoother::new(5));
        Ok(Self {
            scanner,
            db,
            settings: Rc::new(RefCell::new(settings)),
            charts,
            os: os.to_string(),
            right_click_target: Rc::new(RefCell::new(None)),
            segment_identities: Rc::new(RefCell::new(HashMap::new())),
            smoothers: Rc::new(RefCell::new(smoothers)),
            drilldown_target: Rc::new(RefCell::new(None)),
            paused: Rc::new(RefCell::new(false)),
        })
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<(), Box<dyn std::error::Error>> {
        self.db.save_settings(settings)?;
        *self.settings.borrow_mut() = settings.clone();
        Ok(())
    }

    pub fn run_ui(self) {
        let app_state = Rc::new(RefCell::new(crate::platform::linux::ui::AppState {
            scanner: self.scanner,
            db: self.db,
            settings: self.settings,
            charts: self.charts,
            os: self.os,
            right_click_target: self.right_click_target,
            segment_identities: self.segment_identities,
            label_boxes: Rc::new(RefCell::new(HashMap::new())),
            segment_orders: Rc::new(RefCell::new(HashMap::new())),
            segment_colours: Rc::new(RefCell::new(HashMap::new())),
            smoothers: self.smoothers,
            drilldown_target: self.drilldown_target,
            paused: self.paused,
            main_window: Rc::new(RefCell::new(None)),
        }));
        crate::platform::linux::ui::run(app_state);
    }
}
