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
                binaries TEXT,
                UNIQUE(launch_identity, os)
            );
            CREATE TABLE IF NOT EXISTS settings (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );",
        )?;
        // Migration: add new columns to existing databases. Run each ALTER
        // separately: a column that already exists makes its ALTER fail, and
        // a single batch would stop at that error and never add later columns.
        for stmt in [
            "ALTER TABLE app_allocations ADD COLUMN display_name TEXT",
            "ALTER TABLE app_allocations ADD COLUMN archived INTEGER NOT NULL DEFAULT 0",
            "ALTER TABLE app_allocations ADD COLUMN merged_into TEXT",
            "ALTER TABLE app_allocations ADD COLUMN binaries TEXT",
        ] {
            let _ = conn.execute_batch(stmt);
        }
        Ok(Self { conn })
    }

    pub fn load_allocations(&self, os: &str) -> Result<Vec<AppAllocation>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, launch_identity, category, os, normal_ram_mb, override_source,
                    display_name, archived, merged_into, binaries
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
                binaries: parse_binaries(row.get::<_, Option<String>>(9)?.as_deref()),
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
                    display_name, archived, merged_into, binaries)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(launch_identity, os) DO UPDATE SET
                category=excluded.category,
                normal_ram_mb=excluded.normal_ram_mb,
                override_source=excluded.override_source,
                display_name=excluded.display_name,
                archived=excluded.archived,
                merged_into=excluded.merged_into,
                binaries=excluded.binaries",
            rusqlite::params![
                alloc.launch_identity,
                alloc.category.to_string(),
                alloc.os,
                alloc.normal_ram_mb,
                alloc.override_source.to_string(),
                alloc.display_name,
                alloc.archived as i32,
                alloc.merged_into,
                serialize_binaries(&alloc.binaries),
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

    /// List application definitions that the given source application can be
    /// merged into (all other active allocations for this OS), excluding the
    /// source itself. US-010.
    pub fn merge_targets(&self, os: &str, source_identity: &str) -> Result<Vec<AppAllocation>> {
        let mut targets = self.load_allocations(os)?;
        targets.retain(|a| a.launch_identity != source_identity);
        Ok(targets)
    }

    /// Merge the source application into the target application (US-010):
    /// the two binary lists are combined and stored on the target, and the
    /// source is archived with merged_into = target for future undo.
    pub fn merge_applications(
        &mut self,
        os: &str,
        source_identity: &str,
        target_identity: &str,
    ) -> Result<()> {
        if source_identity == target_identity {
            return Ok(());
        }
        let allocations = self.load_allocations(os)?;
        let source = allocations
            .iter()
            .find(|a| a.launch_identity == source_identity)
            .cloned();
        let Some(target) = allocations
            .iter()
            .find(|a| a.launch_identity == target_identity)
            .cloned()
        else {
            // No stored target application to merge into.
            return Ok(());
        };
        // Source binaries: its stored list if any, else the source's binary
        // path (the merge may be done before the source app was ever saved).
        let source_binaries: Vec<String> = match &source {
            Some(s) if !s.binaries.is_empty() => s.binaries.clone(),
            _ => vec![crate::core::model::binary_path_from_identity(source_identity).to_string()],
        };
        // Target binaries: its stored list, or its own binary path if empty.
        let target_binaries: Vec<String> = if target.binaries.is_empty() {
            vec![crate::core::model::binary_path_from_identity(target_identity).to_string()]
        } else {
            target.binaries.clone()
        };
        let merged_binaries = merge_binary_lists(&target_binaries, &source_binaries);
        let mut new_target = target.clone();
        new_target.binaries = merged_binaries;
        self.upsert_allocation(&new_target)?;
        // Archive the source (create the archived row if it had no allocation).
        if source.is_some() {
            self.archive_allocation(source_identity, os, target_identity)?;
        } else {
            let archived = AppAllocation {
                id: None,
                launch_identity: source_identity.to_string(),
                category: new_target.category,
                os: os.to_string(),
                normal_ram_mb: None,
                override_source: OverrideSource::User,
                display_name: None,
                archived: true,
                merged_into: Some(target_identity.to_string()),
                binaries: source_binaries,
            };
            self.upsert_allocation(&archived)?;
        }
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
        let swap = parse_f64(
            get("mem_swap_threshold_kb_per_sec")?,
            crate::core::model::DEFAULT_MEM_SWAP_THRESHOLD_KB_PER_SEC,
        );
        let width = parse_i32(get("window_width")?, 900);
        let height = parse_i32(get("window_height")?, 600);
        let min_font = parse_f64(get("minimum_font_size_points")?, 12.0);
        Ok(Settings {
            cpu_threshold_percent: cpu,
            mem_swap_threshold_kb_per_sec: swap,
            window_width: width,
            window_height: height,
            minimum_font_size_points: min_font,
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
            "mem_swap_threshold_kb_per_sec",
            &settings.mem_swap_threshold_kb_per_sec.to_string(),
        )?;
        set("window_width", &settings.window_width.to_string())?;
        set("window_height", &settings.window_height.to_string())?;
        set(
            "minimum_font_size_points",
            &settings.minimum_font_size_points.to_string(),
        )?;
        Ok(())
    }
}

/// Parse a stored newline-separated binary list into a Vec (empty on None).
fn parse_binaries(raw: Option<&str>) -> Vec<String> {
    raw.map(|s| {
        s.lines()
            .map(|l| l.trim())
            .filter(|l| !l.is_empty())
            .map(|l| l.to_string())
            .collect()
    })
    .unwrap_or_default()
}

/// Serialise a binary list for storage (newline separated).
fn serialize_binaries(binaries: &[String]) -> String {
    binaries.join("\n")
}

/// Merge two binary lists, deduplicating while preserving order.
pub fn merge_binary_lists(target: &[String], source: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for b in target.iter().chain(source.iter()) {
        let b = b.trim();
        if b.is_empty() {
            continue;
        }
        if !out.iter().any(|existing| existing == b) {
            out.push(b.to_string());
        }
    }
    out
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
            binaries: vec![],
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
            binaries: vec![],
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
            binaries: vec![],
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
            binaries: vec![],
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
            binaries: vec![],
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
        assert_eq!(settings.window_width, 900);
        assert_eq!(settings.window_height, 600);
        assert_eq!(settings.minimum_font_size_points, 12.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_and_load_settings_round_trip() {
        let path = temp_db_path("settings_roundtrip");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let settings = Settings {
            cpu_threshold_percent: 70.0,
            mem_swap_threshold_kb_per_sec: 25.0,
            window_width: 1024,
            window_height: 768,
            minimum_font_size_points: 11.0,
        };
        db.save_settings(&settings).expect("save settings");
        let loaded = db.load_settings().expect("load settings");
        assert_eq!(loaded.cpu_threshold_percent, 70.0);
        assert_eq!(loaded.mem_swap_threshold_kb_per_sec, 25.0);
        assert_eq!(loaded.window_width, 1024);
        assert_eq!(loaded.window_height, 768);
        assert_eq!(loaded.minimum_font_size_points, 11.0);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn save_settings_overrides_existing() {
        let path = temp_db_path("settings_override");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let s1 = Settings {
            cpu_threshold_percent: 50.0,
            mem_swap_threshold_kb_per_sec: 10.0,
            window_width: 100,
            window_height: 100,
            minimum_font_size_points: 12.0,
        };
        db.save_settings(&s1).expect("save 1");
        let s2 = Settings {
            cpu_threshold_percent: 99.0,
            mem_swap_threshold_kb_per_sec: 200.0,
            window_width: 200,
            window_height: 200,
            minimum_font_size_points: 24.0,
        };
        db.save_settings(&s2).expect("save 2");
        let loaded = db.load_settings().expect("load");
        assert_eq!(loaded.cpu_threshold_percent, 99.0);
        assert_eq!(loaded.mem_swap_threshold_kb_per_sec, 200.0);
        assert_eq!(loaded.window_width, 200);
        assert_eq!(loaded.window_height, 200);
        assert_eq!(loaded.minimum_font_size_points, 24.0);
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
            binaries: vec![],
        })
        .expect("upsert windows");
        assert_eq!(db.load_allocations("windows").expect("load").len(), 1);
        let _ = std::fs::remove_file(&path);
    }

    // --- US-010: application properties ---

    #[test]
    fn binaries_and_display_name_round_trip() {
        let path = temp_db_path("binaries_roundtrip");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let mut alloc = test_alloc();
        alloc.display_name = Some("Mozilla Firefox".to_string());
        alloc.binaries = vec!["firefox".to_string(), "firefox-bin".to_string()];
        db.upsert_allocation(&alloc).expect("upsert");
        let loaded = db.load_allocations("linux").expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].display_name.as_deref(), Some("Mozilla Firefox"));
        assert_eq!(loaded[0].binaries, vec!["firefox", "firefox-bin"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn merge_binary_lists_deduplicates_preserving_order() {
        let target = vec!["chrome".to_string(), "chrome-sandbox".to_string()];
        let source = vec!["chromium".to_string(), "chrome".to_string()];
        assert_eq!(
            merge_binary_lists(&target, &source),
            vec!["chrome", "chrome-sandbox", "chromium"]
        );
    }

    #[test]
    fn merge_targets_excludes_source_and_archived() {
        let path = temp_db_path("merge_targets");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let mut a = test_alloc();
        a.launch_identity = "source".to_string();
        db.upsert_allocation(&a).expect("upsert source");
        let mut b = test_alloc();
        b.launch_identity = "target1".to_string();
        db.upsert_allocation(&b).expect("upsert target1");
        let mut c = test_alloc();
        c.launch_identity = "archived".to_string();
        c.archived = true;
        db.upsert_allocation(&c).expect("upsert archived");
        let targets = db.merge_targets("linux", "source").expect("targets");
        let ids: Vec<_> = targets.iter().map(|t| t.launch_identity.clone()).collect();
        assert_eq!(ids, vec!["target1"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn merge_applications_merges_binaries_and_archives_source() {
        let path = temp_db_path("merge_apps");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");

        let mut source = test_alloc();
        source.launch_identity = "chromium".to_string();
        source.binaries = vec!["chromium".to_string(), "chrome-child".to_string()];
        db.upsert_allocation(&source).expect("upsert source");

        let mut target = test_alloc();
        target.launch_identity = "chrome".to_string();
        target.binaries = vec!["chrome".to_string()];
        db.upsert_allocation(&target).expect("upsert target");

        db.merge_applications("linux", "chromium", "chrome")
            .expect("merge");

        let active = db.load_allocations("linux").expect("load");
        assert_eq!(active.len(), 1, "source should be archived (excluded)");
        assert_eq!(active[0].launch_identity, "chrome");
        assert_eq!(
            active[0].binaries,
            vec!["chrome", "chromium", "chrome-child"]
        );

        // Source archived with merged_into recorded for undo.
        let archived: (i64, Option<String>) = db
            .conn
            .query_row(
                "SELECT archived, merged_into FROM app_allocations WHERE launch_identity = 'chromium'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("query archived");
        assert_eq!(archived.0, 1);
        assert_eq!(archived.1.as_deref(), Some("chrome"));

        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn merge_applications_self_merge_is_noop() {
        let path = temp_db_path("merge_self");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");
        let mut a = test_alloc();
        a.launch_identity = "solo".to_string();
        a.binaries = vec!["solo".to_string()];
        db.upsert_allocation(&a).expect("upsert");
        db.merge_applications("linux", "solo", "solo")
            .expect("noop merge");
        let active = db.load_allocations("linux").expect("load");
        assert_eq!(active.len(), 1);
        assert!(!active[0].archived);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn merge_applications_works_when_source_has_no_stored_allocation() {
        // The user opens a segment that has never been saved, clicks Merge
        // and selects an existing target: the merge must still take effect.
        let path = temp_db_path("merge_unsaved_source");
        let _ = std::fs::remove_file(&path);
        let mut db = DefinitionsDb::open(&path).expect("open db");

        let mut target = test_alloc();
        target.launch_identity = "/usr/bin/nxserver".to_string();
        target.display_name = Some("NoMachine".to_string());
        target.binaries = vec!["/usr/bin/nxserver".to_string()];
        db.upsert_allocation(&target).expect("upsert target");

        // No allocation row for the source segment.
        db.merge_applications("linux", "/usr/bin/nxrunner.bin", "/usr/bin/nxserver")
            .expect("merge unsaved source");

        let active = db.load_allocations("linux").expect("load");
        assert_eq!(active.len(), 1, "only target remains active");
        assert_eq!(active[0].launch_identity, "/usr/bin/nxserver");
        assert_eq!(
            active[0].binaries,
            vec!["/usr/bin/nxserver", "/usr/bin/nxrunner.bin"],
            "source binary path merged into target's binaries"
        );
        // Source archived with merged_into recorded.
        let archived: (i64, Option<String>) = db
            .conn
            .query_row(
                "SELECT archived, merged_into FROM app_allocations WHERE launch_identity = '/usr/bin/nxrunner.bin'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .expect("query archived source");
        assert_eq!(archived.0, 1);
        assert_eq!(archived.1.as_deref(), Some("/usr/bin/nxserver"));
        let _ = std::fs::remove_file(&path);
    }

    // --- Schema migrations ---

    #[test]
    fn migration_adds_binaries_column_when_earlier_columns_already_exist() {
        // A database from an intermediate version: it has display_name,
        // archived and merged_into but not binaries. A single-batch ALTER
        // would stop at the already-present display_name and never add
        // binaries; each ALTER must be applied independently.
        let path = temp_db_path("migrate_binaries");
        let _ = std::fs::remove_file(&path);
        {
            let conn = rusqlite::Connection::open(&path).expect("create old db");
            conn.execute_batch(
                "CREATE TABLE app_allocations (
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
                 INSERT INTO app_allocations (launch_identity, category, os, override_source)
                 VALUES ('legacy-app', 'User', 'linux', 'user');",
            )
            .expect("seed old db");
        }
        let mut db = DefinitionsDb::open(&path).expect("open + migrate");
        // Round trip must work (SELECT includes binaries).
        let loaded = db.load_allocations("linux").expect("load after migration");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].launch_identity, "legacy-app");
        assert!(loaded[0].binaries.is_empty());
        // Saving a new allocation with binaries persistently works.
        let mut a = test_alloc();
        a.launch_identity = "cinnamon".to_string();
        a.category = ProcessCategory::System;
        a.binaries = vec!["cinnamon".to_string()];
        db.upsert_allocation(&a).expect("upsert after migration");
        let loaded = db.load_allocations("linux").expect("reload");
        let saved = loaded
            .iter()
            .find(|x| x.launch_identity == "cinnamon")
            .expect("saved allocation present");
        assert_eq!(saved.category, ProcessCategory::System);
        assert_eq!(saved.binaries, vec!["cinnamon"]);
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn migration_adds_all_columns_to_oldest_database() {
        // The original schema has none of the optional columns.
        let path = temp_db_path("migrate_all");
        let _ = std::fs::remove_file(&path);
        {
            let conn = rusqlite::Connection::open(&path).expect("create oldest db");
            conn.execute_batch(
                "CREATE TABLE app_allocations (
                    id INTEGER PRIMARY KEY AUTOINCREMENT,
                    launch_identity TEXT NOT NULL,
                    category TEXT NOT NULL,
                    os TEXT NOT NULL,
                    normal_ram_mb INTEGER,
                    override_source TEXT NOT NULL DEFAULT 'system',
                    UNIQUE(launch_identity, os)
                 );",
            )
            .expect("seed oldest db");
        }
        let mut db = DefinitionsDb::open(&path).expect("open + migrate");
        let mut a = test_alloc();
        a.display_name = Some("My App".to_string());
        a.binaries = vec!["app".to_string()];
        db.upsert_allocation(&a)
            .expect("upsert after full migration");
        let loaded = db.load_allocations("linux").expect("load");
        assert_eq!(loaded.len(), 1);
        assert_eq!(loaded[0].display_name.as_deref(), Some("My App"));
        assert_eq!(loaded[0].binaries, vec!["app"]);
        let _ = std::fs::remove_file(&path);
    }
}
