mod core;
mod platform;

use std::env;
use std::path::PathBuf;

fn data_dir() -> PathBuf {
    let home = env::var("HOME").unwrap_or_else(|_| ".".to_string());
    let mut p = PathBuf::from(home);
    p.push(".local");
    p.push("share");
    p.push("why-slow");
    let _ = std::fs::create_dir_all(&p);
    p
}

fn main() {
    init_logging();
    let app_dir = data_dir();
    let db_path = app_dir.join("definitions.db");

    let os = if cfg!(target_os = "linux") {
        "linux"
    } else {
        "unknown"
    };

    let platform = match crate::platform::linux::Platform::new(&db_path, os) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("Failed to initialize why-slow: {}", e);
            std::process::exit(1);
        }
    };

    platform.run_ui();
}

use log::{Level, LevelFilter, Metadata, Record};
use std::io::{self, Write};

struct SplitLogger;

impl log::Log for SplitLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let msg = format!("[{}] {}", record.level(), record.args());
        if record.level() >= Level::Error {
            let mut handle = io::stderr().lock();
            let _ = writeln!(handle, "{}", msg);
            let _ = handle.flush();
        } else {
            let mut handle = io::stdout().lock();
            let _ = writeln!(handle, "{}", msg);
            let _ = handle.flush();
        }
    }

    fn flush(&self) {}
}

fn init_logging() {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|v| v.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Debug);
    log::set_logger(&SplitLogger).expect("failed to set logger");
    log::set_max_level(level);
}
