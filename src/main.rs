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
