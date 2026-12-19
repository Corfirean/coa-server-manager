//! CSM Modules Preview Orchestration Layer.
//!
//! Provides the end-to-end workflows for:
//! - Automated Toolchain discovery
//! - GitHub module intake and compatibility qualification
//! - Controlled Build Engine execution
//! - Transactional plugin installation with Stop-Gate and SQL Review Gate
//! - Plugin lifecycle operations (enable, disable, remove, repair)
//! - Sanitized diagnostic report generation

use std::fs;
use std::path::Path;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::analyzer::{CompatibilityReport, SqlFileAudit};
use crate::error::{Error, Result};
use crate::plugins::{
    acknowledge_and_enable, install, load_registry, remove, require_server_stopped,
    resolve_store_display_name, set_enabled, set_plugin_provenance, PluginMetadata,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SqlReviewPlan {
    pub module_id: String,
    pub total_sql_files: usize,
    pub files: Vec<SqlFileAudit>,
    pub target_schemas: Vec<String>,
    pub contains_schema_mutations: bool,
    pub warning: String,
    pub user_confirmation_required: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModuleOperationProgress {
    pub module_id: String,
    pub operation: String,
    pub stage: String,
    pub progress_pct: u32,
    pub message: String,
    #[serde(default)]
    pub detail: Option<String>,
    #[serde(default)]
    pub current_step: Option<u32>,
    #[serde(default)]
    pub total_steps: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PreviewInstallResult {
    pub success: bool,
    pub module_id: String,
    pub display_name: String,
    pub enabled: bool,
    pub sql_applied: bool,
    #[serde(default)]
    pub sql_files_applied: usize,
    #[serde(default)]
    pub sql_files_skipped: usize,
    #[serde(default)]
    pub backup_id: Option<String>,
    pub message: String,
    pub sql_plan: Option<SqlReviewPlan>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InstalledPreviewPluginView {
    pub id: String,
    pub name: String,
    pub version: String,
    pub enabled: bool,
    pub sha256: String,
    pub store_path: String,
    pub conf_files: Vec<String>,
    #[serde(default)]
    pub source_commit: Option<String>,
    #[serde(default)]
    pub disabled_reason: Option<String>,
    #[serde(default)]
    pub sql_only: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginUpdateStatus {
    pub module_id: String,
    pub installed_version: String,
    pub source_commit: Option<String>,
    pub source_repo: Option<String>,
    pub upstream_pushed_at: Option<String>,
    pub update_available: bool,
    pub reason: String,
}

/// Lists all dynamically installed plugins for a realm from .manager/plugins.json.
pub fn list_installed_preview_plugins(realm_root: &Path) -> Result<Vec<InstalledPreviewPluginView>> {
    let reg = load_registry(realm_root)?;
    let mut views = Vec::new();
    for (id, entry) in reg.plugins {
        let store_dir = realm_root.join(".manager").join(&entry.store_path);
        let (display_name, source_commit) = resolve_store_display_name(&store_dir, &id, &entry.conf_files);

        views.push(InstalledPreviewPluginView {
            id,
            name: display_name,
            version: entry.version,
            enabled: entry.enabled,
            sha256: entry.sha256,
            store_path: entry.store_path,
            conf_files: entry.conf_files,
            source_commit,
            disabled_reason: entry.disabled_reason,
            sql_only: entry.sql_only,
        });
    }
    Ok(views)
}

/// Generates an SQL review plan for a given module source directory.
pub fn plan_sql_review(module_id: &str, report: &CompatibilityReport) -> Option<SqlReviewPlan> {
    if report.sql_files.is_empty() {
        return None;
    }

    let mut schemas = Vec::new();
    let mut mutations = false;

    for s in &report.sql_files {
        if !schemas.contains(&s.target_schema) {
            schemas.push(s.target_schema.clone());
        }
        if s.has_create_table || s.has_alter_table {
            mutations = true;
        }
    }

    Some(SqlReviewPlan {
        module_id: module_id.to_string(),
        total_sql_files: report.sql_files.len(),
        files: report.sql_files.clone(),
        target_schemas: schemas,
        contains_schema_mutations: mutations,
        warning: if mutations {
            "Module contains DDL schema mutations (CREATE/ALTER TABLE). DDL cannot be rolled back via standard transactions. Verify against test database before proceeding.".into()
        } else {
            "Module contains DML data inserts or queries.".into()
        },
        user_confirmation_required: true,
    })
}

/// A module the build engine packaged into `.manager/plugin-store/<id>/<version>`: its metadata,
/// platform plugin binary (`.dll` or `.so`, if not SQL-only) and configuration templates, ready for the registry.
pub fn built_package(realm_root: &Path, module_id: &str, version: &str) -> Result<(PluginMetadata, Vec<u8>, Vec<(String, Vec<u8>)>)> {
    let store_dir = realm_root.join(".manager").join("plugin-store").join(module_id).join(version);
    let plugin_json_path = store_dir.join("plugin.json");
    let manifest_val = fs::read_to_string(&plugin_json_path)
        .ok()
        .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok());
    let sql_only = manifest_val
        .as_ref()
        .and_then(|v| v.get("sql_only").and_then(|b| b.as_bool()))
        .unwrap_or(false);

    let (dll_bytes, sha256) = if sql_only {
        let digest = manifest_val
            .as_ref()
            .and_then(|v| v.get("sha256").and_then(|s| s.as_str()))
            .map(str::to_string)
            .unwrap_or_else(|| crate::plugins::sha256_digest(version.as_bytes()));
        (Vec::new(), digest)
    } else {
        let dll_name = crate::plugins::artifact_name(module_id);
        let dll_path = store_dir.join(&dll_name);
        if !dll_path.is_file() {
            return Err(Error::Invalid(format!(
                "Plugin package not found in store: {}", dll_path.display()
            )));
        }
        let bytes = fs::read(&dll_path)?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        (bytes, format!("{:x}", hasher.finalize()))
    };

    // Collect dist confs
    let mut dist_confs = Vec::new();
    if let Ok(entries) = fs::read_dir(&store_dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.extension().map(|e| e == "dist").unwrap_or(false) {
                if let Ok(bytes) = fs::read(&p) {
                    let name = p.file_name().unwrap().to_string_lossy().into_owned();
                    dist_confs.push((name, bytes));
                }
            }
        }
    }

    let conf_names: Vec<String> = dist_confs.iter().map(|(n, _)| n.clone()).collect();
    let (display_name, _) = resolve_store_display_name(&store_dir, module_id, &conf_names);

    let meta = PluginMetadata {
        id: module_id.to_string(),
        name: display_name,
        version: version.to_string(),
        description: std::collections::BTreeMap::new(),
        sha256,
        required: false,
        deps: vec![],
        conf_files: conf_names,
        enable_key: None,
        status: Some("release".into()),
        icon: None,
        sql_only,
    };

    Ok((meta, dll_bytes, dist_confs))
}

fn is_official_module(module_id: &str, source_repo: Option<&str>) -> bool {
    let in_catalog = crate::modules::catalog().into_iter().any(|m| {
        m.id == module_id
            || source_repo.is_some_and(|r| r.eq_ignore_ascii_case(&m.repo))
    });
    in_catalog
}

/// Installs a qualified build package into the realm's Plugin Store and enables it.
/// Enforces Stop-Gate and SQL Review Gate, executing packaged SQL migrations before enabling.
pub fn install_qualified_module(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    apply_sql: bool,
    sql_plan: Option<&SqlReviewPlan>,
) -> Result<PreviewInstallResult> {
    install_qualified_module_with_options(
        realm_root,
        module_id,
        version,
        apply_sql,
        sql_plan,
        true,
        true,
        None,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn install_qualified_module_with_options(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    apply_sql: bool,
    sql_plan: Option<&SqlReviewPlan>,
    create_backup: bool,
    acknowledge_risk: bool,
    source_repo: Option<&str>,
    commit_sha: Option<&str>,
) -> Result<PreviewInstallResult> {
    install_qualified_module_with_progress(
        realm_root,
        module_id,
        version,
        apply_sql,
        sql_plan,
        create_backup,
        acknowledge_risk,
        source_repo,
        commit_sha,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
pub fn install_qualified_module_with_progress(
    realm_root: &Path,
    module_id: &str,
    version: &str,
    apply_sql: bool,
    sql_plan: Option<&SqlReviewPlan>,
    create_backup: bool,
    acknowledge_risk: bool,
    source_repo: Option<&str>,
    commit_sha: Option<&str>,
    on_progress: Option<&dyn Fn(ModuleOperationProgress)>,
) -> Result<PreviewInstallResult> {
    let emit = |stage: &str, pct: u32, message: &str, detail: Option<String>, cur: Option<u32>, tot: Option<u32>| {
        if let Some(cb) = on_progress {
            cb(ModuleOperationProgress {
                module_id: module_id.to_string(),
                operation: "install".to_string(),
                stage: stage.to_string(),
                progress_pct: pct,
                message: message.to_string(),
                detail,
                current_step: cur,
                total_steps: tot,
            });
        }
    };

    emit("CHECKING", 5, "Checking realm state and package integrity...", None, None, None);

    // 1. Enforce Stop-Gate
    require_server_stopped(realm_root)?;

    // 2. Enforce Third-Party Risk Acknowledgment
    let official = is_official_module(module_id, source_repo);
    if !official && !acknowledge_risk {
        return Err(Error::Invalid(
            "[RISK_ACK_REQUIRED] Third-party plugin installation requires explicit risk acknowledgment.".into(),
        ));
    }

    // 3. Check SQL Review Gate from packaged sql_manifest (or passed SqlReviewPlan)
    let pkg_sql = crate::plugin_sql::inspect_packaged_sql(realm_root, module_id, version).ok();
    let total_sql = pkg_sql
        .as_ref()
        .map(|p| p.files.len())
        .filter(|&n| n > 0)
        .or_else(|| sql_plan.map(|p| p.total_sql_files))
        .unwrap_or(0);

    if !apply_sql && total_sql > 0 {
        return Ok(PreviewInstallResult {
            success: false,
            module_id: module_id.to_string(),
            display_name: module_id.to_string(),
            enabled: false,
            sql_applied: false,
            sql_files_applied: 0,
            sql_files_skipped: 0,
            backup_id: None,
            message: "SQL Review required before activating module. User confirmation needed.".into(),
            sql_plan: sql_plan.cloned(),
        });
    }

    // 4. Locate package in plugin store
    let (meta, dll_bytes, dist_confs) = built_package(realm_root, module_id, version)?;
    let display_name = meta.name.clone();

    // 5. Execute real SQL migrations when requested and packaged SQL exists
    let (sql_applied, sql_files_applied, sql_files_skipped, backup_id) = if apply_sql
        && pkg_sql.as_ref().is_some_and(|p| !p.files.is_empty())
    {
        let cb_forward = |ev: ModuleOperationProgress| {
            if let Some(cb) = on_progress {
                cb(ev);
            }
        };
        let report = crate::plugin_sql::apply_plugin_sql_with_progress(
            realm_root,
            module_id,
            version,
            create_backup,
            &cb_forward,
        )?;
        let count = report.applied_files.len();
        let skipped = report.skipped_files.len();
        (!report.applied_files.is_empty(), count, skipped, report.backup_id)
    } else {
        (false, 0, 0, None)
    };

    emit("INSTALLING", 92, &format!("Installing '{}' into realm plugins...", display_name), None, None, None);

    let dist_confs_ref: Vec<(String, &[u8])> = dist_confs.iter().map(|(n, b)| (n.clone(), b.as_slice())).collect();

    // 6. Execute transactional install into store & enable in plugins.lock
    install(realm_root, meta, &dll_bytes, None, &dist_confs_ref, true)?;
    let ack_commit = if acknowledge_risk {
        commit_sha.or(Some("acknowledged"))
    } else {
        None
    };
    if source_repo.is_some() || ack_commit.is_some() {
        let _ = set_plugin_provenance(realm_root, module_id, source_repo, ack_commit);
    }

    emit("DONE", 100, &format!("Plugin '{}' installed and enabled.", display_name), None, None, None);

    let message = match (sql_files_applied, sql_files_skipped) {
        (0, 0) => format!(
            "Plugin '{}' v{} installed and enabled successfully in test realm.",
            display_name, version
        ),
        (applied, 0) => format!(
            "Plugin '{}' v{} installed and enabled ({} SQL migration(s) applied).",
            display_name, version, applied
        ),
        (0, skipped) => format!(
            "Plugin '{}' v{} installed and enabled ({} SQL migration(s) already applied).",
            display_name, version, skipped
        ),
        (applied, skipped) => format!(
            "Plugin '{}' v{} installed and enabled ({} SQL migration(s) applied, {} already applied).",
            display_name, version, applied, skipped
        ),
    };

    Ok(PreviewInstallResult {
        success: true,
        module_id: module_id.to_string(),
        display_name,
        enabled: true,
        sql_applied,
        sql_files_applied,
        sql_files_skipped,
        backup_id,
        message,
        sql_plan: None,
    })
}

pub fn acknowledge_and_enable_plugin(
    realm_root: &Path,
    module_id: &str,
    commit_sha: Option<&str>,
) -> Result<()> {
    acknowledge_and_enable(realm_root, module_id, commit_sha)
}

/// Checks cached catalogue metadata to report whether newer commits exist for installed dynamic plugins.
pub fn check_installed_plugin_updates(
    realm_root: &Path,
    cache_dir: &Path,
) -> Result<Vec<PluginUpdateStatus>> {
    let reg = load_registry(realm_root)?;
    let cat = crate::catalogue::fetch_or_load_catalogue(cache_dir, false).ok();
    let mut out = Vec::new();
    for (id, entry) in &reg.plugins {
        if !entry.installed {
            continue;
        }
        let store_dir = realm_root.join(".manager").join(&entry.store_path);
        let (_, store_commit) = resolve_store_display_name(&store_dir, id, &entry.conf_files);
        let recipe = crate::build_engine::read_build_recipe(realm_root, id);
        let installed_commit = store_commit.or_else(|| recipe.as_ref().and_then(|r| r.source_commit.clone()));
        let built_at = fs::read_to_string(store_dir.join("plugin.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<serde_json::Value>(&s).ok())
            .and_then(|v| v.get("built_at_iso").and_then(|b| b.as_str()).map(str::to_string));

        let mut upstream_pushed_at = None;
        let mut update_available = false;
        let mut reason = "Up to date".to_string();

        if let Some(ref cat_resp) = cat {
            let found = cat_resp.items.iter().find(|item| {
                entry.source_repo.as_deref().is_some_and(|sr| sr.eq_ignore_ascii_case(&item.html_url))
                    || item.name.eq_ignore_ascii_case(id)
                    || item.name.eq_ignore_ascii_case(&format!("mod-{id}"))
            });
            if let Some(item) = found {
                upstream_pushed_at = item.pushed_at.clone();
                if let (Some(pushed), Some(built)) = (&item.pushed_at, &built_at) {
                    if pushed.as_str() > built.as_str() {
                        update_available = true;
                        reason = format!("Upstream updated at {pushed}");
                    }
                }
            }
        }

        out.push(PluginUpdateStatus {
            module_id: id.clone(),
            installed_version: entry.version.clone(),
            source_commit: installed_commit,
            source_repo: entry.source_repo.clone(),
            upstream_pushed_at,
            update_available,
            reason,
        });
    }
    Ok(out)
}

/// Toggles a module's enabled state with Stop-Gate protection.
pub fn toggle_preview_module(realm_root: &Path, module_id: &str, enable: bool) -> Result<String> {
    require_server_stopped(realm_root)?;
    set_enabled(realm_root, module_id, enable)?;
    Ok(format!(
        "Plugin '{}' has been {}",
        module_id,
        if enable { "ENABLED" } else { "DISABLED" }
    ))
}

/// Safely removes a module from the realm. Preserves SQL data.
pub fn remove_preview_module(realm_root: &Path, module_id: &str) -> Result<String> {
    require_server_stopped(realm_root)?;
    remove(realm_root, module_id)?;
    Ok(format!(
        "Plugin '{}' removed from realm plugins. Database tables and user data were preserved.",
        module_id
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn built_package_loads_platform_artifact() {
        let dir = tempfile::tempdir().unwrap();
        let store = dir
            .path()
            .join(".manager/plugin-store/npc-buffer/1.0.0");
        fs::create_dir_all(&store).unwrap();
        let artifact = crate::plugins::artifact_name("npc-buffer");
        let bytes = b"fake-plugin-binary";
        fs::write(store.join(&artifact), bytes).unwrap();
        fs::write(
            store.join("plugin.json"),
            r#"{"display_name":"NPC Buffer","version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(store.join("npc_buffer.conf.dist"), b"NPCBuffer.Enable = 1\n").unwrap();

        let (meta, got_bytes, confs) =
            built_package(dir.path(), "npc-buffer", "1.0.0").expect("built_package failed");
        assert_eq!(meta.id, "npc-buffer");
        assert_eq!(meta.name, "NPC Buffer");
        assert_eq!(got_bytes, bytes);
        assert_eq!(confs.len(), 1);
        assert_eq!(confs[0].0, "npc_buffer.conf.dist");
    }

    #[test]
    fn install_qualified_module_reports_sql_applied_false_when_no_sql_packaged() {
        let dir = tempfile::tempdir().unwrap();
        let realm = dir.path();
        let store = realm.join(".manager/plugin-store/no-sql-mod/1.0.0");
        fs::create_dir_all(&store).unwrap();
        let artifact = crate::plugins::artifact_name("no-sql-mod");
        fs::write(store.join(&artifact), b"fake-plugin-binary").unwrap();
        fs::write(
            store.join("plugin.json"),
            r#"{"id":"no-sql-mod","display_name":"No SQL Mod","version":"1.0.0"}"#,
        )
        .unwrap();

        let res = install_qualified_module(realm, "no-sql-mod", "1.0.0", true, None).unwrap();
        assert!(res.success);
        assert!(!res.sql_applied, "must never report sql_applied=true when no SQL was packaged");
        assert_eq!(res.sql_files_applied, 0);
        assert_eq!(res.sql_files_skipped, 0);
        assert!(res.backup_id.is_none());
    }

    #[test]
    fn install_qualified_module_blocks_without_confirmation_when_packaged_sql_exists() {
        let dir = tempfile::tempdir().unwrap();
        let realm = dir.path();
        let store = realm.join(".manager/plugin-store/with-sql-mod/1.0.0");
        let sql_dir = store.join("sql/data/sql/db-world");
        fs::create_dir_all(&sql_dir).unwrap();
        let artifact = crate::plugins::artifact_name("with-sql-mod");
        fs::write(store.join(&artifact), b"fake-plugin-binary").unwrap();
        let sql = b"REPLACE INTO `creature_template` (`entry`) VALUES (190010);\n";
        fs::write(sql_dir.join("npc.sql"), sql).unwrap();
        fs::write(
            store.join("plugin.json"),
            serde_json::to_string(&serde_json::json!({
                "id": "with-sql-mod",
                "display_name": "With SQL Mod",
                "version": "1.0.0",
                "sql_files": ["data/sql/db-world/npc.sql"],
                "sql_manifest": [{
                    "rel_path": "data/sql/db-world/npc.sql",
                    "target_schema": "world",
                    "sha256": crate::fsx::sha256_bytes(sql),
                    "has_ddl": false,
                    "line_count": 1
                }]
            }))
            .unwrap(),
        )
        .unwrap();

        let res = install_qualified_module(realm, "with-sql-mod", "1.0.0", false, None).unwrap();
        assert!(!res.success, "must block unconfirmed install when packaged SQL exists");
        assert!(!res.enabled);
        assert!(!res.sql_applied);
        let reg = load_registry(realm).unwrap();
        assert!(
            !reg.plugins.contains_key("with-sql-mod"),
            "module must not be installed into plugins.json before SQL confirmation"
        );
    }

    #[test]
    fn third_party_install_requires_risk_ack_and_sql_applied_is_false_without_sql() {
        let dir = tempfile::tempdir().unwrap();
        let realm = dir.path();
        let pkg = realm.join(".manager/plugin-store/custom-mod/1.0.0");
        fs::create_dir_all(&pkg).unwrap();
        let dll = b"MZ fake dll";
        fs::write(pkg.join(crate::plugins::artifact_name("custom-mod")), dll).unwrap();
        fs::write(
            pkg.join("plugin.json"),
            r#"{"id":"custom-mod","name":"Custom Mod","version":"1.0.0"}"#,
        )
        .unwrap();

        let err = install_qualified_module_with_options(
            realm,
            "custom-mod",
            "1.0.0",
            false,
            None,
            false,
            false,
            Some("https://github.com/someone/custom-mod"),
            None,
        )
        .unwrap_err();
        assert!(err.to_string().contains("RISK_ACK_REQUIRED"), "{err}");

        let ok = install_qualified_module_with_options(
            realm,
            "custom-mod",
            "1.0.0",
            true,
            None,
            false,
            true,
            Some("https://github.com/someone/custom-mod"),
            Some("abc123"),
        )
        .unwrap();
        assert!(ok.success);
        // Must NEVER report sql_applied=true when zero SQL files were applied!
        assert!(!ok.sql_applied);
        assert_eq!(ok.sql_files_applied, 0);
        let reg = load_registry(realm).unwrap();
        assert_eq!(
            reg.plugins["custom-mod"].risk_acknowledged_commit.as_deref(),
            Some("abc123")
        );
    }
}
