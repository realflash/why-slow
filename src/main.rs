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
use std::time::{SystemTime, UNIX_EPOCH};

struct SplitLogger;

impl log::Log for SplitLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        metadata.level() <= log::max_level()
    }

    fn log(&self, record: &Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let ts = iso_timestamp();
        let msg = format!("[{}] [{}] {}", ts, record.level(), record.args());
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

fn iso_timestamp() -> String {
    match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(dur) => {
            let total_secs = dur.as_secs();
            let secs_day = total_secs % 86400;
            let hour = secs_day / 3600;
            let min = (secs_day % 3600) / 60;
            let sec = secs_day % 60;
            let mut days = total_secs / 86400;
            let mut year = 1970;
            loop {
                let days_in_year = if is_leap_year(year) { 366 } else { 365 };
                if days < days_in_year {
                    break;
                }
                days -= days_in_year;
                year += 1;
            }
            let month_days = [
                31,
                if is_leap_year(year) { 29 } else { 28 },
                31,
                30,
                31,
                30,
                31,
                31,
                30,
                31,
                30,
                31,
            ];
            let mut month = 1u32;
            for &md in &month_days {
                if days < md as u64 {
                    break;
                }
                days -= md as u64;
                month += 1;
            }
            let day = days + 1;
            format!(
                "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}Z",
                year, month, day, hour, min, sec
            )
        }
        Err(_) => String::new(),
    }
}

fn is_leap_year(year: i32) -> bool {
    (year % 4 == 0 && year % 100 != 0) || year % 400 == 0
}

fn init_logging() {
    let level = std::env::var("RUST_LOG")
        .ok()
        .and_then(|v| v.parse::<LevelFilter>().ok())
        .unwrap_or(LevelFilter::Debug);
    log::set_logger(&SplitLogger).expect("failed to set logger");
    log::set_max_level(level);
}
