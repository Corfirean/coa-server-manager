//! Real SQL migration planner, previewer, and executor for dynamic and SQL-only plugins.
//!
//! Preserves relative SQL directory layout, infers target schemas (`world`, `characters`, `auth`,
//! `playerbots`), enforces `coa_manager_migrations` ledger idempotency and checksum verification,
//! creates a safety backup before applying pending migrations, and executes SQL through MySQL
//! client tools (local on Windows, `docker exec` on Linux Docker installations).

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::backup;
use crate::error::{Error, Result};
use crate::fsx;
use crate::migrations::{looks_destructive, LedgerRow, Status, Store};
use crate::plugins;

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];
const MAX_PREVIEW_BYTES: usize = 128 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PluginSqlEntry {
    pub rel_path: String,
    pub target_schema: String,
    pub sha256: String,
    pub has_ddl: bool,
    pub line_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSqlPlan {
    pub module_id: String,
    pub version: String,
    pub files: Vec<PluginSqlEntry>,
    pub target_schemas: Vec<String>,
    pub has_ddl: bool,
    pub ambiguous_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginSqlApplyReport {
    pub module_id: String,
    pub applied_files: Vec<String>,
    pub skipped_files: Vec<String>,
    pub backup_id: Option<String>,
    pub schemas_touched: Vec<String>,
}

/// Returns `false` for SQL paths that should never be executed automatically during module install
/// (such as uninstall/revert scripts, archived SQL, or optional extras).
pub fn is_installable_sql_path(rel_path: &str) -> bool {
    let norm = rel_path.replace('\\', "/").to_ascii_lowercase();
    let segments: Vec<&str> = norm.split('/').filter(|s| !s.is_empty()).collect();
    if segments.is_empty() {
        return false;
    }

    let excluded_dirs = ["archive", "old", "uninstall", "revert", "rollback", "optional"];
    if segments[..segments.len() - 1]
        .iter()
        .any(|seg| excluded_dirs.contains(seg))
    {
        return false;
    }

    let filename = segments[segments.len() - 1];
    let excluded_prefixes = ["uninstall", "revert", "rollback", "remove_", "drop_"];
    !excluded_prefixes
        .iter()
        .any(|prefix| filename.starts_with(prefix))
}

/// Strips a leading UTF-8 BOM (`0xEF 0xBB 0xBF`) if present.
pub fn strip_utf8_bom(bytes: &[u8]) -> &[u8] {
    bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes)
}

pub fn infer_target_schema(rel_path: &str, sql_content: &str) -> &'static str {
    let low_path = rel_path.replace('\\', "/").to_ascii_lowercase();
    if low_path.contains("db-world")
        || low_path.contains("/world/")
        || low_path.starts_with("world/")
        || low_path.contains("_world")
    {
        return "world";
    }
    if low_path.contains("db-characters")
        || low_path.contains("/characters/")
        || low_path.starts_with("characters/")
        || low_path.contains("_characters")
    {
        return "characters";
    }
    if low_path.contains("db-auth")
        || low_path.contains("/auth/")
        || low_path.starts_with("auth/")
        || low_path.contains("_auth")
    {
        return "auth";
    }
    if low_path.contains("playerbots") {
        return "playerbots";
    }

    let low_sql = sql_content.to_ascii_lowercase();
    if low_sql.contains("use `acore_world`") || low_sql.contains("use acore_world") {
        return "world";
    }
    if low_sql.contains("use `acore_characters`") || low_sql.contains("use acore_characters") {
        return "characters";
    }
    if low_sql.contains("use `acore_auth`") || low_sql.contains("use acore_auth") {
        return "auth";
    }
    if low_sql.contains("use `acore_playerbots`") || low_sql.contains("use acore_playerbots") {
        return "playerbots";
    }

    if low_sql.contains("creature_template")
        || low_sql.contains("gameobject_template")
        || low_sql.contains("item_template")
        || low_sql.contains("acore_string")
        || low_sql.contains("command`")
        || low_sql.contains("spell_")
        || low_sql.contains("gossip_menu")
        || low_sql.contains("npc_vendor")
        || low_sql.contains("smart_scripts")
        || low_sql.contains("quest_template")
        || low_sql.contains("loot_template")
        || low_sql.contains("broadcast_text")
    {
        return "world";
    }
    if low_sql.contains("character_")
        || low_sql.contains("guild_")
        || low_sql.contains("item_instance")
    {
        return "characters";
    }
    if low_sql.contains("realmlist") || low_sql.contains("rbac_") {
        return "auth";
    }

    "unspecified"
}

pub fn has_ddl_statements(sql: &str) -> bool {
    let upper: String = sql
        .lines()
        .filter(|l| !l.trim_start().starts_with("--") && !l.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join(" ")
        .to_ascii_uppercase();
    ["CREATE TABLE", "ALTER TABLE", "DROP TABLE", "TRUNCATE"]
        .iter()
        .any(|kw| upper.contains(kw))
}

/// Maps a plugin migration path to a safe `coa_manager_migrations.id` (`[a-zA-Z0-9_.-]`, <= 150 chars).
pub fn ledger_id_for(module_id: &str, rel_path: &str) -> String {
    let raw = format!("plugin-{module_id}-{}", rel_path.replace('\\', "/"));
    let clean: String = raw
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-') {
                c
            } else {
                '_'
            }
        })
        .collect();
    if clean.len() <= 150 {
        return clean;
    }
    let mut h = Sha256::new();
    h.update(raw.as_bytes());
    let hash = format!("{:x}", h.finalize());
    format!("{}-{}", &clean[..130], &hash[..16])
}

/// Orders `base/` files before `updates/` files and sorts lexicographically within each group.
pub fn sort_sql_entries(entries: &mut [PluginSqlEntry]) {
    entries.sort_by(|a, b| {
        let rank = |p: &str| {
            let l = p.replace('\\', "/").to_ascii_lowercase();
            if l.contains("/base/") || l.starts_with("base/") {
                0
            } else if l.contains("/updates/") || l.starts_with("updates/") {
                2
            } else {
                1
            }
        };
        rank(&a.rel_path)
            .cmp(&rank(&b.rel_path))
            .then_with(|| a.rel_path.cmp(&b.rel_path))
    });
}

fn package_store_dir(realm_root: &Path, module_id: &str, version: &str) -> PathBuf {
    let local = realm_root
        .join(".manager")
        .join("plugin-store")
        .join(module_id)
        .join(version);
    if local.join("plugin.json").is_file() {
        return local;
    }
    let fallback = plugins::store_dir(realm_root).join(module_id).join(version);
    if fallback.join("plugin.json").is_file() {
        return fallback;
    }
    local
}

pub(crate) fn inspect_packaged_sql_with_root(
    realm_root: &Path,
    module_id: &str,
    version: &str,
) -> Result<(PluginSqlPlan, PathBuf)> {
    let dir = package_store_dir(realm_root, module_id, version);
    let manifest_path = dir.join("plugin.json");
    if !manifest_path.is_file() {
        return Err(Error::Invalid(format!(
            "Plugin package manifest not found at {}",
            manifest_path.display()
        )));
    }
    let val: serde_json::Value = fsx::read_json(&manifest_path)?;
    let (mut files, sql_root): (Vec<PluginSqlEntry>, PathBuf) =
        if let Some(arr) = val.get("sql_manifest") {
            let entries = serde_json::from_value(arr.clone())
                .map_err(|e| Error::Invalid(format!("Corrupt sql_manifest in plugin.json: {e}")))?;
            (entries, dir.join("sql"))
        } else if let Some(arr) = val.get("sql_files").and_then(|v| v.as_array()) {
            // Legacy flat layout: SQL files copied directly into store_dir without sql_manifest.
            let mut entries = Vec::new();
            for item in arr {
                let Some(name) = item.as_str() else {
                    continue;
                };
                if !is_installable_sql_path(name) {
                    continue;
                }
                let path = fsx::ensure_within(&dir, &fsx::safe_join(&dir, name)?)?;
                if !path.is_file() {
                    continue;
                }
                let raw_bytes = fs::read(&path)?;
                let clean_bytes = strip_utf8_bom(&raw_bytes);
                let text = String::from_utf8_lossy(clean_bytes);
                entries.push(PluginSqlEntry {
                    rel_path: name.replace('\\', "/"),
                    target_schema: infer_target_schema(name, &text).to_string(),
                    sha256: fsx::sha256_bytes(clean_bytes),
                    has_ddl: has_ddl_statements(&text),
                    line_count: clean_bytes.split(|&b| b == b'\n').count(),
                });
            }
            (entries, dir.clone())
        } else {
            (Vec::new(), dir.join("sql"))
        };

    sort_sql_entries(&mut files);

    let mut schemas = BTreeSet::new();
    let mut ambiguous = Vec::new();
    let mut any_ddl = false;
    for f in &files {
        if f.has_ddl {
            any_ddl = true;
        }
        if f.target_schema == "unspecified" {
            ambiguous.push(f.rel_path.clone());
        } else {
            schemas.insert(f.target_schema.clone());
        }
    }

    let plan = PluginSqlPlan {
        module_id: module_id.to_string(),
        version: version.to_string(),
        files,
        target_schemas: schemas.into_iter().collect(),
        has_ddl: any_ddl,
        ambiguous_files: ambiguous,
    };
    Ok((plan, sql_root))
}

pub fn inspect_packaged_sql(
    realm_root: &Path,
    module_id: &str,
    version: &str,
) -> Result<PluginSqlPlan> {
    let (plan, _) = inspect_packaged_sql_with_root(realm_root, module_id, version)?;
    Ok(plan)
}

/// Returns a bounded preview of a packaged SQL file (works for both `sql/` tree and legacy flat layout).
pub fn read_packaged_sql_preview(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    rel_path: &str,
) -> Result<String> {
    let (_, sql_root) = inspect_packaged_sql_with_root(realm_root, module_id, version)?;
    let target = fsx::ensure_within(&sql_root, &fsx::safe_join(&sql_root, rel_path)?)?;
    let raw_bytes = fs::read(&target)?;
    let bytes = strip_utf8_bom(&raw_bytes);
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(MAX_PREVIEW_BYTES)]).into_owned();
    if bytes.len() > MAX_PREVIEW_BYTES {
        Ok(format!(
            "{text}\n\n-- [Preview truncated at {} KB]",
            MAX_PREVIEW_BYTES / 1024
        ))
    } else {
        Ok(text)
    }
}

fn find_ledger_row<'a>(
    existing: &'a [LedgerRow],
    target_schema: &str,
    lid: &str,
) -> Option<&'a LedgerRow> {
    existing
        .iter()
        .rev()
        .find(|r| r.db == target_schema && r.id.eq_ignore_ascii_case(lid))
}

fn has_pending_migrations(existing: &[LedgerRow], plan: &PluginSqlPlan) -> bool {
    plan.files.iter().any(|entry| {
        let lid = ledger_id_for(&plan.module_id, &entry.rel_path);
        match find_ledger_row(existing, &entry.target_schema, &lid) {
            Some(prev) if prev.status == Status::Applied => {
                !prev.sha256.eq_ignore_ascii_case(&entry.sha256)
            }
            Some(prev) if prev.status == Status::Running => false,
            _ => true,
        }
    })
}

pub fn apply_with_store(
    store: &dyn Store,
    sql_root: &Path,
    plan: &PluginSqlPlan,
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    apply_with_store_progress(store, sql_root, plan, &|_, _, _, _| {})
}

pub fn apply_with_store_progress(
    store: &dyn Store,
    sql_root: &Path,
    plan: &PluginSqlPlan,
    on_progress: &dyn Fn(usize, usize, &str, &str),
) -> Result<(Vec<String>, Vec<String>, Vec<String>)> {
    if !plan.ambiguous_files.is_empty() {
        return Err(Error::Invalid(format!(
            "Cannot apply SQL automatically: target database schema is unspecified for {}",
            plan.ambiguous_files.join(", ")
        )));
    }

    let existing = store.load()?;
    let mut applied = Vec::new();
    let mut skipped = Vec::new();
    let mut schemas = BTreeSet::new();
    let total = plan.files.len();

    for (idx, entry) in plan.files.iter().enumerate() {
        let abs_path = fsx::ensure_within(sql_root, &fsx::safe_join(sql_root, &entry.rel_path)?)?;
        let raw_bytes = fs::read(&abs_path)?;
        let clean_bytes = strip_utf8_bom(&raw_bytes);
        let actual_sha = fsx::sha256_bytes(clean_bytes);
        if !actual_sha.eq_ignore_ascii_case(&entry.sha256) {
            return Err(Error::HashMismatch {
                path: abs_path.display().to_string(),
                expected: entry.sha256.clone(),
                actual: actual_sha,
            });
        }

        let schema = crate::db::schema_of(&entry.target_schema)?;
        let lid = ledger_id_for(&plan.module_id, &entry.rel_path);
        on_progress(idx + 1, total, &entry.rel_path, schema);

        if let Some(prev) = find_ledger_row(&existing, &entry.target_schema, &lid) {
            match prev.status {
                Status::Applied => {
                    if prev.sha256.eq_ignore_ascii_case(&actual_sha) {
                        skipped.push(entry.rel_path.clone());
                        continue;
                    }
                    return Err(Error::Invalid(format!(
                        "Plugin SQL file '{}' was already applied with a different checksum ({}); refusing to replay.",
                        entry.rel_path, prev.sha256
                    )));
                }
                Status::Running => {
                    return Err(Error::Invalid(format!(
                        "Plugin SQL file '{}' is marked as running from an interrupted attempt.",
                        entry.rel_path
                    )));
                }
                Status::Failed | Status::Pending => {}
            }
        }

        let running_row = LedgerRow {
            db: entry.target_schema.clone(),
            id: lid.clone(),
            sha256: actual_sha.clone(),
            status: Status::Running,
            error: None,
            baseline: false,
        };
        store.put(&running_row)?;

        // For legacy flat files that may carry a UTF-8 BOM, feed a BOM-stripped temp copy to MySQL.
        let run_result = if raw_bytes.starts_with(UTF8_BOM) {
            let mut tmp = tempfile::Builder::new().suffix(".sql").tempfile()?;
            std::io::Write::write_all(&mut tmp, clean_bytes)?;
            store.run_file(schema, tmp.path())
        } else {
            store.run_file(schema, &abs_path)
        };

        if let Err(err) = run_result {
            let _ = store.put(&LedgerRow {
                status: Status::Failed,
                error: Some(err.to_string()),
                ..running_row
            });
            return Err(err);
        }

        store.put(&LedgerRow {
            status: Status::Applied,
            error: None,
            ..running_row
        })?;
        applied.push(entry.rel_path.clone());
        schemas.insert(schema.to_string());
    }

    Ok((applied, skipped, schemas.into_iter().collect()))
}

pub fn apply_plugin_sql(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    create_backup: bool,
) -> Result<PluginSqlApplyReport> {
    apply_plugin_sql_with_progress(realm_root, module_id, version, create_backup, &|_| {})
}

pub fn apply_plugin_sql_with_progress(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    create_backup: bool,
    on_progress: &dyn Fn(crate::preview::ModuleOperationProgress),
) -> Result<PluginSqlApplyReport> {
    use crate::preview::ModuleOperationProgress;

    plugins::require_server_stopped(realm_root)?;
    let (plan, sql_root) = inspect_packaged_sql_with_root(realm_root, module_id, version)?;
    if plan.files.is_empty() {
        return Ok(PluginSqlApplyReport {
            module_id: module_id.to_string(),
            applied_files: Vec::new(),
            skipped_files: Vec::new(),
            backup_id: None,
            schemas_touched: Vec::new(),
        });
    }
    if !plan.ambiguous_files.is_empty() {
        return Err(Error::Invalid(format!(
            "Cannot apply SQL automatically: target database schema is unspecified for {}",
            plan.ambiguous_files.join(", ")
        )));
    }

    let needs_destructive_backup = plan.has_ddl
        || plan.files.iter().any(|f| {
            fsx::safe_join(&sql_root, &f.rel_path)
                .ok()
                .and_then(|p| fs::read(p).ok())
                .is_some_and(|b| looks_destructive(&String::from_utf8_lossy(strip_utf8_bom(&b))))
        });

    let (backup_id, applied_files, skipped_files, schemas_touched) =
        backup::with_database(realm_root, |db| {
            let existing = db.load()?;
            let backup_id = if has_pending_migrations(&existing, &plan)
                && (create_backup || needs_destructive_backup)
            {
                on_progress(ModuleOperationProgress {
                    module_id: module_id.to_string(),
                    operation: "install".to_string(),
                    stage: "BACKING_UP".to_string(),
                    progress_pct: 15,
                    message: "Creating safety database backup before SQL migrations...".to_string(),
                    detail: None,
                    current_step: None,
                    total_steps: None,
                });
                let meta = plugins::meta_dir(realm_root);
                let kind = if plan.target_schemas.iter().any(|s| s == "world") {
                    backup::Kind::Full
                } else {
                    backup::Kind::Database
                };
                let point = backup::create(
                    realm_root,
                    &meta,
                    kind,
                    backup::Trigger::BeforeMigration,
                    Some(format!("Before SQL for plugin {module_id}")),
                    &|msg| {
                        on_progress(ModuleOperationProgress {
                            module_id: module_id.to_string(),
                            operation: "install".to_string(),
                            stage: "BACKING_UP".to_string(),
                            progress_pct: 30,
                            message: "Creating safety database backup before SQL migrations...".to_string(),
                            detail: Some(msg.to_string()),
                            current_step: None,
                            total_steps: None,
                        });
                    },
                )?;
                Some(point.id)
            } else {
                None
            };

            on_progress(ModuleOperationProgress {
                module_id: module_id.to_string(),
                operation: "install".to_string(),
                stage: "APPLYING_SQL".to_string(),
                progress_pct: 50,
                message: "Applying SQL migrations...".to_string(),
                detail: None,
                current_step: Some(0),
                total_steps: Some(plan.files.len() as u32),
            });

            let (applied, skipped, schemas) =
                apply_with_store_progress(db, &sql_root, &plan, &|idx, total, rel_path, schema| {
                    let pct = if total > 0 {
                        50 + ((idx.saturating_sub(1) * 35) / total) as u32
                    } else {
                        50
                    };
                    on_progress(ModuleOperationProgress {
                        module_id: module_id.to_string(),
                        operation: "install".to_string(),
                        stage: "APPLYING_SQL".to_string(),
                        progress_pct: pct,
                        message: format!("Applying SQL migration {idx}/{total}..."),
                        detail: Some(format!("{rel_path} -> {schema}")),
                        current_step: Some(idx as u32),
                        total_steps: Some(total as u32),
                    });
                })?;

            on_progress(ModuleOperationProgress {
                module_id: module_id.to_string(),
                operation: "install".to_string(),
                stage: "APPLYING_SQL".to_string(),
                progress_pct: 88,
                message: "SQL migrations finished.".to_string(),
                detail: None,
                current_step: Some(plan.files.len() as u32),
                total_steps: Some(plan.files.len() as u32),
            });

            Ok((backup_id, applied, skipped, schemas))
        })?;

    Ok(PluginSqlApplyReport {
        module_id: module_id.to_string(),
        applied_files,
        skipped_files,
        backup_id,
        schemas_touched,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct MockStore {
        rows: RefCell<Vec<LedgerRow>>,
        executed: RefCell<Vec<(String, String, Vec<u8>)>>,
        fail_on: Option<String>,
    }

    impl MockStore {
        fn new() -> Self {
            Self {
                rows: RefCell::new(Vec::new()),
                executed: RefCell::new(Vec::new()),
                fail_on: None,
            }
        }
    }

    impl Store for MockStore {
        fn load(&self) -> Result<Vec<LedgerRow>> {
            Ok(self.rows.borrow().clone())
        }

        fn put(&self, row: &LedgerRow) -> Result<()> {
            let mut rows = self.rows.borrow_mut();
            rows.retain(|r| !(r.db == row.db && r.id.eq_ignore_ascii_case(&row.id)));
            rows.push(row.clone());
            Ok(())
        }

        fn run_file(&self, schema: &str, file: &Path) -> Result<()> {
            let name = file.file_name().unwrap().to_string_lossy().into_owned();
            if self.fail_on.as_deref() == Some(name.as_str()) {
                return Err(Error::Invalid(format!("syntax error in {name}")));
            }
            let bytes = fs::read(file)?;
            self.executed
                .borrow_mut()
                .push((schema.to_string(), name, bytes));
            Ok(())
        }
    }

    #[test]
    fn orders_base_before_updates_and_is_idempotent() {
        let dir = tempfile::tempdir().unwrap();
        let sql_root = dir.path();
        fs::create_dir_all(sql_root.join("db-world/base")).unwrap();
        fs::create_dir_all(sql_root.join("db-world/updates")).unwrap();

        let f_base = sql_root.join("db-world/base/01_init.sql");
        let f_upd = sql_root.join("db-world/updates/02_patch.sql");
        fs::write(&f_base, "CREATE TABLE t1 (id INT);").unwrap();
        fs::write(&f_upd, "INSERT INTO t1 VALUES (1);").unwrap();

        let mut files = vec![
            PluginSqlEntry {
                rel_path: "db-world/updates/02_patch.sql".into(),
                target_schema: "world".into(),
                sha256: fsx::sha256_bytes(b"INSERT INTO t1 VALUES (1);"),
                has_ddl: false,
                line_count: 1,
            },
            PluginSqlEntry {
                rel_path: "db-world/base/01_init.sql".into(),
                target_schema: "world".into(),
                sha256: fsx::sha256_bytes(b"CREATE TABLE t1 (id INT);"),
                has_ddl: true,
                line_count: 1,
            },
        ];
        sort_sql_entries(&mut files);

        let plan = PluginSqlPlan {
            module_id: "npc-buffer".into(),
            version: "1.0.0".into(),
            files,
            target_schemas: vec!["world".into()],
            has_ddl: true,
            ambiguous_files: vec![],
        };

        let store = MockStore::new();
        let (applied, skipped, schemas) = apply_with_store(&store, sql_root, &plan).unwrap();
        assert_eq!(
            applied,
            vec!["db-world/base/01_init.sql", "db-world/updates/02_patch.sql"]
        );
        assert!(skipped.is_empty());
        assert_eq!(schemas, vec!["acore_world"]);
        let ran: Vec<(String, String)> = store
            .executed
            .borrow()
            .iter()
            .map(|(s, n, _)| (s.clone(), n.clone()))
            .collect();
        assert_eq!(
            ran,
            vec![
                ("acore_world".into(), "01_init.sql".into()),
                ("acore_world".into(), "02_patch.sql".into()),
            ]
        );

        // Second run must skip identically checksummed files.
        let (applied2, skipped2, _) = apply_with_store(&store, sql_root, &plan).unwrap();
        assert!(applied2.is_empty());
        assert_eq!(skipped2.len(), 2);

        // Changing a file with a different checksum fails closed.
        fs::write(&f_upd, "INSERT INTO t1 VALUES (999);").unwrap();
        let mut modified_plan = plan.clone();
        modified_plan.files[1].sha256 = fsx::sha256_bytes(b"INSERT INTO t1 VALUES (999);");
        let err = apply_with_store(&store, sql_root, &modified_plan)
            .unwrap_err()
            .to_string();
        assert!(err.contains("different checksum"), "{err}");
    }

    #[test]
    fn rejects_ambiguous_schema_and_records_failures() {
        let dir = tempfile::tempdir().unwrap();
        let sql_root = dir.path();
        fs::write(sql_root.join("mystery.sql"), "SELECT 1;").unwrap();
        let bad_plan = PluginSqlPlan {
            module_id: "x".into(),
            version: "1.0.0".into(),
            files: vec![PluginSqlEntry {
                rel_path: "mystery.sql".into(),
                target_schema: "unspecified".into(),
                sha256: fsx::sha256_bytes(b"SELECT 1;"),
                has_ddl: false,
                line_count: 1,
            }],
            target_schemas: vec![],
            has_ddl: false,
            ambiguous_files: vec!["mystery.sql".into()],
        };
        let store = MockStore::new();
        assert!(apply_with_store(&store, sql_root, &bad_plan).is_err());

        fs::write(sql_root.join("broken.sql"), "BAD SQL;").unwrap();
        let fail_plan = PluginSqlPlan {
            module_id: "x".into(),
            version: "1.0.0".into(),
            files: vec![PluginSqlEntry {
                rel_path: "broken.sql".into(),
                target_schema: "world".into(),
                sha256: fsx::sha256_bytes(b"BAD SQL;"),
                has_ddl: false,
                line_count: 1,
            }],
            target_schemas: vec!["world".into()],
            has_ddl: false,
            ambiguous_files: vec![],
        };
        let mut fail_store = MockStore::new();
        fail_store.fail_on = Some("broken.sql".into());
        assert!(apply_with_store(&fail_store, sql_root, &fail_plan).is_err());
        let rows = fail_store.load().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].status, Status::Failed);
    }

    #[test]
    fn ledger_id_stays_valid_and_bounded() {
        let id = ledger_id_for("very-long-module-name", &"a/b/c/".repeat(30));
        assert!(id.len() <= 150);
        assert!(id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '-')));
    }

    #[test]
    fn skips_uninstall_and_archive_sql_paths() {
        assert!(is_installable_sql_path("data/sql/db-world/npc_buffer.sql"));
        assert!(is_installable_sql_path("sql/world/base/01_init.sql"));
        assert!(!is_installable_sql_path("data/sql/db-world/uninstall.sql"));
        assert!(!is_installable_sql_path("data/sql/db-world/revert_npc.sql"));
        assert!(!is_installable_sql_path("data/sql/db-world/rollback.sql"));
        assert!(!is_installable_sql_path("data/sql/db-world/remove_old.sql"));
        assert!(!is_installable_sql_path("data/sql/db-world/drop_tables.sql"));
        assert!(!is_installable_sql_path("data/sql/archive/old_patch.sql"));
        assert!(!is_installable_sql_path("data/sql/old/v1.sql"));
        assert!(!is_installable_sql_path("data/sql/optional/extra.sql"));
        assert!(!is_installable_sql_path("sql/uninstall/clean.sql"));
    }

    #[test]
    fn strips_utf8_bom_and_inspects_legacy_flat_sql_files() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir.path().join(".manager/plugin-store/npc-buffer/1.0.0");
        fs::create_dir_all(&store).unwrap();

        let body = b"REPLACE INTO `creature_template` (`entry`) VALUES (190010);\n";
        let mut with_bom = UTF8_BOM.to_vec();
        with_bom.extend_from_slice(body);
        fs::write(store.join("npc_buffer.sql"), &with_bom).unwrap();
        fs::write(store.join("uninstall.sql"), b"DELETE FROM `creature_template`;").unwrap();
        fs::write(
            store.join("plugin.json"),
            r#"{"id":"npc-buffer","version":"1.0.0","sql_files":["npc_buffer.sql","uninstall.sql"]}"#,
        )
        .unwrap();

        let (plan, sql_root) =
            inspect_packaged_sql_with_root(dir.path(), "npc-buffer", "1.0.0").unwrap();
        assert_eq!(sql_root, store);
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].rel_path, "npc_buffer.sql");
        assert_eq!(plan.files[0].target_schema, "world");
        assert_eq!(plan.files[0].sha256, fsx::sha256_bytes(body));
        assert!(plan.ambiguous_files.is_empty());

        let preview = read_packaged_sql_preview(dir.path(), "npc-buffer", "1.0.0", "npc_buffer.sql").unwrap();
        assert!(!preview.starts_with('\u{feff}'));
        assert!(preview.contains("creature_template"));

        let mock = MockStore::new();
        let (applied, skipped, schemas) = apply_with_store(&mock, &sql_root, &plan).unwrap();
        assert_eq!(applied, vec!["npc_buffer.sql"]);
        assert!(skipped.is_empty());
        assert_eq!(schemas, vec!["acore_world"]);
        let executed = mock.executed.borrow();
        assert_eq!(executed.len(), 1);
        assert!(!executed[0].2.starts_with(UTF8_BOM), "BOM must be stripped before running SQL");
        assert_eq!(executed[0].2, body);
    }
}
