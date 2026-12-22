use crate::core::model::{AppAllocation, OverrideSource, ProcessCategory, Settings};
use rusqlite::{Connection, Result};

pub struct DefinitionsDb {
    conn: Connection,
}

impl DefinitionsDb {
    pub fn open(path: &std::path::Path) -> Result<Self> {
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS app_allocations (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                launch_identity TEXT NOT NULL,
                category TEXT NOT NULL,
                os TEXT NOT NULL,
                normal_ram_mb INTEGER,
                override_source TEXT NOT NULL DEFAULT 'system',
                UNIQUE(launch_identity, os)
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )?;
        Ok(Self { conn })
    }

    pub fn load_allocations(&self, os: &str) -> Result<Vec<AppAllocation>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, launch_identity, category, os, normal_ram_mb, override_source
             FROM app_allocations WHERE os = ?1",
        )?;
        let rows = stmt.query_map([os], |row| {
            Ok(AppAllocation {
                id: row.get(0)?,
                launch_identity: row.get(1)?,
                category: parse_category(&row.get::<_, String>(2)?)?,
                os: row.get(3)?,
                normal_ram_mb: row.get(4)?,
                override_source: parse_override_source(&row.get::<_, String>(5)?)?,
            })
        })?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        Ok(out)
    }

    pub fn upsert_allocation(&mut self, alloc: &AppAllocation) -> Result<()> {
        self.conn.execute(
            "INSERT INTO app_allocations (launch_identity, category, os, normal_ram_mb, override_source)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(launch_identity, os) DO UPDATE SET
               category=excluded.category,
               normal_ram_mb=excluded.normal_ram_mb,
               override_source=excluded.override_source",
            rusqlite::params![
                alloc.launch_identity,
                alloc.category.to_string(),
                alloc.os,
                alloc.normal_ram_mb,
                alloc.override_source.to_string(),
            ],
        )?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<Settings> {
        let get = |key: &str| -> Result<Option<String>> {
            let mut stmt = self.conn.prepare("SELECT value FROM settings WHERE key = ?1")?;
            let mut rows = stmt.query([key])?;
            match rows.next()? {
                Some(row) => Ok(Some(row.get(0)?)),
                None => Ok(None),
            }
        };
        let cpu = parse_f64(get("cpu_threshold_percent")?, 85.0);
        let mem = parse_f64(get("mem_threshold_percent")?, 90.0);
        let disk = parse_u64(get("disk_activity_threshold_bps")?, 50_000_000);
        let width = parse_i32(get("window_width")?, 900);
        let height = parse_i32(get("window_height")?, 600);
        Ok(Settings {
            cpu_threshold_percent: cpu,
            mem_threshold_percent: mem,
            disk_activity_threshold_bps: disk,
            window_width: width,
            window_height: height,
        })
    }

    pub fn save_settings(&mut self, settings: &Settings) -> Result<()> {
        let set = |key: &str, value: &str| -> Result<()> {
            self.conn.execute(
                "INSERT INTO settings (key, value) VALUES (?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                rusqlite::params![key, value],
            )?;
            Ok(())
        };
        set("cpu_threshold_percent", &settings.cpu_threshold_percent.to_string())?;
        set("mem_threshold_percent", &settings.mem_threshold_percent.to_string())?;
        set(
            "disk_activity_threshold_bps",
            &settings.disk_activity_threshold_bps.to_string(),
        )?;
        set("window_width", &settings.window_width.to_string())?;
        set("window_height", &settings.window_height.to_string())?;
        Ok(())
    }
}

fn parse_category(s: &str) -> Result<ProcessCategory> {
    match s {
        "User" => Ok(ProcessCategory::User),
        "Background" => Ok(ProcessCategory::Background),
        "System" => Ok(ProcessCategory::System),
        _ => Err(rusqlite::Error::InvalidColumnType(
            0,
            "category".into(),
            rusqlite::types::Type::Text,
        )),
    }
}

fn parse_override_source(s: &str) -> Result<OverrideSource> {
    match s {
        "system" => Ok(OverrideSource::System),
        "user" => Ok(OverrideSource::User),
        _ => Ok(OverrideSource::System),
    }
}

impl std::fmt::Display for ProcessCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

impl std::fmt::Display for OverrideSource {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            OverrideSource::System => f.write_str("system"),
            OverrideSource::User => f.write_str("user"),
        }
    }
}

fn parse_f64(opt: Option<String>, default: f64) -> f64 {
    opt.and_then(|s| s.parse().ok()).unwrap_or(default)
}
fn parse_u64(opt: Option<String>, default: u64) -> u64 {
    opt.and_then(|s| s.parse().ok()).unwrap_or(default)
}
fn parse_i32(opt: Option<String>, default: i32) -> i32 {
    opt.and_then(|s| s.parse().ok()).unwrap_or(default)
}
