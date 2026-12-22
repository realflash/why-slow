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
                display_name TEXT,
                archived INTEGER NOT NULL DEFAULT 0,
                merged_into TEXT,
                UNIQUE(launch_identity, os)
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )?;
        // Migration: add new columns to existing databases.
        let _ = conn.execute_batch(
            "ALTER TABLE app_allocations ADD COLUMN display_name TEXT;
             ALTER TABLE app_allocations ADD COLUMN archived INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE app_allocations ADD COLUMN merged_into TEXT;",
        );
        Ok(Self { conn })
    }

    pub fn load_allocations(&self, os: &str) -> Result<Vec<AppAllocation>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, launch_identity, category, os, normal_ram_mb, override_source,
                    display_name, archived, merged_into
             FROM app_allocations WHERE os = ?1 AND archived = 0",
        )?;
        let rows = stmt.query_map([os], |row| {
            Ok(AppAllocation {
                id: row.get(0)?,
                launch_identity: row.get(1)?,
                category: parse_category(&row.get::<_, String>(2)?)?,
                os: row.get(3)?,
                normal_ram_mb: row.get(4)?,
                override_source: parse_override_source(&row.get::<_, String>(5)?)?,
                display_name: row.get(6)?,
                archived: row.get::<_, i32>(7)? != 0,
                merged_into: row.get(8)?,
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
            "INSERT INTO app_allocations (launch_identity, category, os, normal_ram_mb, override_source,
                    display_name, archived, merged_into)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT(launch_identity, os) DO UPDATE SET
                category=excluded.category,
                normal_ram_mb=excluded.normal_ram_mb,
                override_source=excluded.override_source,
                display_name=excluded.display_name,
                archived=excluded.archived,
                merged_into=excluded.merged_into",
            rusqlite::params![
                alloc.launch_identity,
                alloc.category.to_string(),
                alloc.os,
                alloc.normal_ram_mb,
                alloc.override_source.to_string(),
                alloc.display_name,
                alloc.archived as i32,
                alloc.merged_into,
            ],
        )?;
        Ok(())
    }

    pub fn delete_allocation(&mut self, launch_identity: &str, os: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM app_allocations WHERE launch_identity = ?1 AND os = ?2",
            rusqlite::params![launch_identity, os],
        )?;
        Ok(())
    }

    /// Archive an allocation (mark as archived + record merge target) for undo support.
    pub fn archive_allocation(
        &mut self,
        launch_identity: &str,
        os: &str,
        merged_into: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE app_allocations SET archived = 1, merged_into = ?1
             WHERE launch_identity = ?2 AND os = ?3",
            rusqlite::params![merged_into, launch_identity, os],
        )?;
        Ok(())
    }

    pub fn load_settings(&self) -> Result<Settings> {
        let get = |key: &str| -> Result<Option<String>> {
            let mut stmt = self
                .conn
                .prepare("SELECT value FROM settings WHERE key = ?1")?;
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
        set(
            "cpu_threshold_percent",
            &settings.cpu_threshold_percent.to_string(),
        )?;
        set(
            "mem_threshold_percent",
            &settings.mem_threshold_percent.to_string(),
        )?;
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::model::*;
    use std::env;

    fn temp_db_path(name: &str) -> std::path::PathBuf {
        let mut p = env::temp_dir();
        p.push(format!("why_slow_test_{}_{}.db", name, std::process::id()));
        p
    }

    fn test_alloc() -> AppAllocation {
        AppAllocation {
            id: None,
            launch_identity: "firefox".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: Some(500),
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
        }
    }

    #[test]
    fn open_creates_tables() {
        let path = temp_db_path("tables");
        let _ = std::fs::remove_file(&path);
        let db = DefinitionsDb::open(&path).expect("open db");
        // If tables didn't exist, subsequent queries would fail; they succeed.
        let allocs = db.load_allocations("linux").expect("load empty");
        assert_eq!(allocs.len(), 0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn upsert_and_load_allocation_round_trip() {
        let path = temp_db_path("alloc_roundtrip");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let alloc = test_alloc();
        db.upsert_allocation(&alloc).expect("upsert");
        let loaded = db.load_allocations("linux").expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].launch_identity, "firefox");
        assert_eq!(loaded[0].category, ProcessCategory::User);
        assert_eq!(loaded[0].os, "linux");
        assert_eq!(loaded[0].normal_ram_mb, Some(500));
        assert_eq!(loaded[0].override_source, OverrideSource::User);
        assert!(loaded[0].id.is_some(), "id should be assigned");
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_allocations_filters_by_os() {
        let path = temp_db_path("alloc_filter");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::System,
            display_name: None,
            archived: false,
            merged_into: None,
        })
        .expect("upsert linux");
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::System,
            os: "windows".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::System,
            display_name: None,
            archived: false,
            merged_into: None,
        })
        .expect("upsert windows");
        let linux_allocs = db.load_allocations("linux").expect("load linux");
        assert_eq!(linux_allocs.len(), 1);
        assert_eq!(linux_allocs[0].category, ProcessCategory::User);
        let windows_allocs = db.load_allocations("windows").expect("load windows");
        assert_eq!(windows_allocs.len(), 1);
        assert_eq!(windows_allocs[0].category, ProcessCategory::System);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn upsert_allocation_updates_existing_row() {
        let path = temp_db_path("alloc_update");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::System,
            os: "linux".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::System,
            display_name: None,
            archived: false,
            merged_into: None,
        })
        .expect("upsert 1");
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "app".to_string(),
            category: ProcessCategory::User,
            os: "linux".to_string(),
            normal_ram_mb: Some(999),
            override_source: OverrideSource::User,
            display_name: None,
            archived: false,
            merged_into: None,
        })
        .expect("upsert 2");
        let loaded = db.load_allocations("linux").expect("load");
        assert_eq!(loaded.len(), 1, "should update not insert duplicate");
        assert_eq!(loaded[0].category, ProcessCategory::User);
        assert_eq!(loaded[0].normal_ram_mb, Some(999));
        assert_eq!(loaded[0].override_source, OverrideSource::User);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn load_settings_defaults_when_empty() {
        let path = temp_db_path("settings_defaults");
        let _ = std::fs::remove_file(&path);
        let db = DefinitionsDb::open(&path).expect("open db");
        let settings = db.load_settings().expect("load settings");
        assert_eq!(settings.cpu_threshold_percent, 85.0);
        assert_eq!(settings.mem_threshold_percent, 90.0);
        assert_eq!(settings.disk_activity_threshold_bps, 50_000_000);
        assert_eq!(settings.window_width, 900);
        assert_eq!(settings.window_height, 600);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_and_load_settings_round_trip() {
        let path = temp_db_path("settings_roundtrip");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let settings = Settings {
            cpu_threshold_percent: 70.0,
            mem_threshold_percent: 80.0,
            disk_activity_threshold_bps: 10_000_000,
            window_width: 1024,
            window_height: 768,
        };
        db.save_settings(&settings).expect("save settings");
        let loaded = db.load_settings().expect("load settings");
        assert_eq!(loaded.cpu_threshold_percent, 70.0);
        assert_eq!(loaded.mem_threshold_percent, 80.0);
        assert_eq!(loaded.disk_activity_threshold_bps, 10_000_000);
        assert_eq!(loaded.window_width, 1024);
        assert_eq!(loaded.window_height, 768);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_settings_overrides_existing() {
        let path = temp_db_path("settings_override");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let s1 = Settings {
            cpu_threshold_percent: 50.0,
            mem_threshold_percent: 50.0,
            disk_activity_threshold_bps: 1,
            window_width: 100,
            window_height: 100,
        };
        db.save_settings(&s1).expect("save 1");
        let s2 = Settings {
            cpu_threshold_percent: 99.0,
            mem_threshold_percent: 99.0,
            disk_activity_threshold_bps: 2,
            window_width: 200,
            window_height: 200,
        };
        db.save_settings(&s2).expect("save 2");
        let loaded = db.load_settings().expect("load");
        assert_eq!(loaded.cpu_threshold_percent, 99.0);
        assert_eq!(loaded.mem_threshold_percent, 99.0);
        assert_eq!(loaded.disk_activity_threshold_bps, 2);
        assert_eq!(loaded.window_width, 200);
        assert_eq!(loaded.window_height, 200);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn delete_allocation_removes_row() {
        let path = temp_db_path("alloc_delete");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        db.upsert_allocation(&test_alloc()).expect("upsert");
        assert_eq!(db.load_allocations("linux").expect("load").len(), 1);
        db.delete_allocation("firefox", "linux").expect("delete");
        assert_eq!(db.load_allocations("linux").expect("load").len(), 0);
        // Other OS rows unaffected.
        db.upsert_allocation(&AppAllocation {
            id: None,
            launch_identity: "firefox".to_string(),
            category: ProcessCategory::System,
            os: "windows".to_string(),
            normal_ram_mb: None,
            override_source: OverrideSource::System,
            display_name: None,
            archived: false,
            merged_into: None,
        })
        .expect("upsert windows");
        assert_eq!(db.load_allocations("windows").expect("load").len(), 1);
        let _ = std::fs::remove_file(&path);
    }
}
