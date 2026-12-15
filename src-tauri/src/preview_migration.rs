use std::collections::HashSet;
use std::fs;
use std::path::Path;

use coa_core::fsx;
use coa_core::registry::Registry;
use serde::Serialize;

const MARKER_FILE: &str = ".migrated-from-preview";
const PREF_FILES: &[&str] = &[
    "close-to-tray.json",
    "clear-game-cache.json",
    "public-server-browsing.json",
];
const STATE_DIRS: &[&str] = &["registry", "remote-client", "control", "portable"];

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct MigrationSummary {
    pub migrated: bool,
    pub servers_added: usize,
    pub files_copied: usize,
    pub dirs_copied: usize,
}

#[derive(Serialize)]
struct MigrationMarker<'a> {
    schema: u32,
    source: String,
    servers_added: usize,
    files_copied: usize,
    dirs_copied: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    migrated_at_unix: Option<u64>,
    #[serde(skip_serializing_if = "str::is_empty")]
    note: &'a str,
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        let target = dst.join(entry.file_name());
        if file_type.is_dir() {
            copy_dir_recursive(&entry.path(), &target)?;
        } else if file_type.is_file() {
            fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

fn same_location(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (fsx::canonicalize_lenient(a), fsx::canonicalize_lenient(b)) {
        (Ok(ca), Ok(cb)) => ca == cb,
        _ => false,
    }
}

fn unique_id(base: &str, used: &HashSet<String>) -> String {
    if !used.contains(base) {
        return base.to_string();
    }
    let with_suffix = format!("{base}-preview");
    if !used.contains(&with_suffix) {
        return with_suffix;
    }
    loop {
        let candidate = uuid::Uuid::new_v4().to_string();
        if !used.contains(&candidate) {
            return candidate;
        }
    }
}

/// One-time migration from CSM Modules Preview's data directory into the stable data directory.
/// Leaves `preview_dir` intact (notably `github_cache/`, which third-party plugin build recipes
/// reference by absolute path) and never overwrites existing stable state.
pub fn migrate_if_needed(preview_dir: &Path, target_dir: &Path) -> MigrationSummary {
    if same_location(preview_dir, target_dir) || !preview_dir.is_dir() {
        return MigrationSummary::default();
    }
    let marker = target_dir.join(MARKER_FILE);
    if marker.is_file() {
        return MigrationSummary::default();
    }

    if let Err(err) = fs::create_dir_all(target_dir) {
        tracing::warn!(error = %err, target = %target_dir.display(), "Could not create stable manager directory for preview migration");
        return MigrationSummary::default();
    }

    let mut summary = MigrationSummary {
        migrated: true,
        ..Default::default()
    };

    let preview_installs = preview_dir.join("installs.json");
    if preview_installs.is_file() {
        let preview_reg = Registry::at(&preview_installs);
        let target_reg = Registry::at(target_dir.join("installs.json"));
        match preview_reg.list() {
            Ok(entries) => {
                let mut used_ids: HashSet<String> = target_reg
                    .list()
                    .unwrap_or_default()
                    .into_iter()
                    .map(|(id, _)| id)
                    .collect();
                for (id, path) in entries {
                    if target_reg.find_by_path(&path).ok().flatten().is_some() {
                        continue;
                    }
                    let assigned = unique_id(&id, &used_ids);
                    match target_reg.register(&assigned, &path) {
                        Ok(()) => {
                            used_ids.insert(assigned);
                            summary.servers_added += 1;
                        }
                        Err(err) => {
                            tracing::warn!(error = %err, id = %id, path = %path.display(), "Skipping conflicting server entry during preview migration");
                        }
                    }
                }
            }
            Err(err) => {
                tracing::warn!(error = %err, path = %preview_installs.display(), "Could not read preview installs.json during migration");
            }
        }
    }

    for name in PREF_FILES {
        let src = preview_dir.join(name);
        let dst = target_dir.join(name);
        if src.is_file() && !dst.exists() {
            match fs::read(&src).and_then(|bytes| {
                fsx::atomic_write(&dst, &bytes).map_err(|e| std::io::Error::other(e.to_string()))
            }) {
                Ok(()) => summary.files_copied += 1,
                Err(err) => {
                    tracing::warn!(error = %err, file = %name, "Could not copy preference file from preview directory")
                }
            }
        }
    }

    for dir_name in STATE_DIRS {
        let src = preview_dir.join(dir_name);
        let dst = target_dir.join(dir_name);
        if src.is_dir() && !dst.exists() {
            match copy_dir_recursive(&src, &dst) {
                Ok(()) => summary.dirs_copied += 1,
                Err(err) => {
                    tracing::warn!(error = %err, dir = %dir_name, "Could not copy state subdirectory from preview directory")
                }
            }
        }
    }

    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|d| d.as_secs());
    let record = MigrationMarker {
        schema: 1,
        source: preview_dir.to_string_lossy().into_owned(),
        servers_added: summary.servers_added,
        files_copied: summary.files_copied,
        dirs_copied: summary.dirs_copied,
        migrated_at_unix: now,
        note: "github_cache preserved in preview directory",
    };
    if let Err(err) = fsx::atomic_write_json(&marker, &record) {
        tracing::warn!(error = %err, marker = %marker.display(), "Could not write preview migration marker");
    }

    summary
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct TempDir(PathBuf);

    impl TempDir {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "coa-preview-migration-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4().simple()
            ));
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn fresh_migration_copies_servers_prefs_and_dirs_while_preserving_github_cache() {
        let tmp = TempDir::new();
        let preview = tmp.path().join("CSMModulesPreview");
        let target = tmp.path().join("CoAServerManager");
        let server_a = tmp.path().join("Servers/Alpha");
        let server_b = tmp.path().join("Servers/Beta");
        let cache_file = preview.join("github_cache/github/repo/abc/file.txt");
        fs::create_dir_all(&server_a).unwrap();
        fs::create_dir_all(&server_b).unwrap();
        fs::create_dir_all(cache_file.parent().unwrap()).unwrap();
        fs::write(&cache_file, b"cached-source").unwrap();

        let prev_reg = Registry::at(preview.join("installs.json"));
        prev_reg.register("srv-a", &server_a).unwrap();
        prev_reg.register("srv-b", &server_b).unwrap();

        fs::write(preview.join("close-to-tray.json"), b"true").unwrap();
        fs::write(preview.join("clear-game-cache.json"), b"false").unwrap();
        fs::write(preview.join("public-server-browsing.json"), b"false").unwrap();
        fs::create_dir_all(preview.join("registry")).unwrap();
        fs::write(preview.join("registry/settings.json"), b"{\"ok\":1}").unwrap();
        fs::create_dir_all(preview.join("portable/realms/r1")).unwrap();
        fs::write(preview.join("portable/realms/r1/state.json"), b"{}").unwrap();

        let summary = migrate_if_needed(&preview, &target);
        assert_eq!(
            summary,
            MigrationSummary {
                migrated: true,
                servers_added: 2,
                files_copied: 3,
                dirs_copied: 2,
            }
        );

        let target_reg = Registry::at(target.join("installs.json"));
        let listed = target_reg.list().unwrap();
        assert_eq!(listed.len(), 2);
        assert!(target_reg.find_by_path(&server_a).unwrap().is_some());
        assert!(target_reg.find_by_path(&server_b).unwrap().is_some());

        assert_eq!(fs::read(target.join("close-to-tray.json")).unwrap(), b"true");
        assert_eq!(fs::read(target.join("clear-game-cache.json")).unwrap(), b"false");
        assert_eq!(fs::read(target.join("public-server-browsing.json")).unwrap(), b"false");
        assert_eq!(fs::read(target.join("registry/settings.json")).unwrap(), b"{\"ok\":1}");
        assert_eq!(fs::read(target.join("portable/realms/r1/state.json")).unwrap(), b"{}");

        // Preview directory and github_cache remain untouched
        assert_eq!(fs::read(&cache_file).unwrap(), b"cached-source");
        assert!(target.join(MARKER_FILE).is_file());
    }

    #[test]
    fn merge_deduplicates_paths_disambiguates_ids_and_preserves_existing_stable_files() {
        let tmp = TempDir::new();
        let preview = tmp.path().join("CSMModulesPreview");
        let target = tmp.path().join("CoAServerManager");
        let shared = tmp.path().join("Servers/Shared");
        let preview_only = tmp.path().join("Servers/PreviewOnly");
        let stable_only = tmp.path().join("Servers/StableOnly");
        fs::create_dir_all(&shared).unwrap();
        fs::create_dir_all(&preview_only).unwrap();
        fs::create_dir_all(&stable_only).unwrap();
        fs::create_dir_all(&preview).unwrap();
        fs::create_dir_all(&target).unwrap();

        let target_reg = Registry::at(target.join("installs.json"));
        target_reg.register("srv-1", &shared).unwrap();
        target_reg.register("main", &stable_only).unwrap();

        let prev_reg = Registry::at(preview.join("installs.json"));
        prev_reg.register("srv-other-id", &shared).unwrap();
        prev_reg.register("main", &preview_only).unwrap();

        fs::write(target.join("close-to-tray.json"), b"false").unwrap();
        fs::write(preview.join("close-to-tray.json"), b"true").unwrap();
        fs::write(preview.join("clear-game-cache.json"), b"true").unwrap();
        fs::create_dir_all(target.join("registry")).unwrap();
        fs::write(target.join("registry/existing.txt"), b"keep").unwrap();
        fs::create_dir_all(preview.join("registry")).unwrap();
        fs::write(preview.join("registry/preview.txt"), b"ignore").unwrap();

        let summary = migrate_if_needed(&preview, &target);
        assert!(summary.migrated);
        assert_eq!(summary.servers_added, 1);
        assert_eq!(summary.files_copied, 1);
        assert_eq!(summary.dirs_copied, 0);

        let listed = target_reg.list().unwrap();
        assert_eq!(listed.len(), 3);
        assert_eq!(target_reg.find_by_path(&shared).unwrap().as_deref(), Some("srv-1"));
        assert_eq!(target_reg.find_by_path(&stable_only).unwrap().as_deref(), Some("main"));
        assert_eq!(
            target_reg.find_by_path(&preview_only).unwrap().as_deref(),
            Some("main-preview")
        );

        assert_eq!(fs::read(target.join("close-to-tray.json")).unwrap(), b"false");
        assert_eq!(fs::read(target.join("clear-game-cache.json")).unwrap(), b"true");
        assert!(target.join("registry/existing.txt").is_file());
        assert!(!target.join("registry/preview.txt").exists());
    }

    #[test]
    fn marker_prevents_readding_unregistered_servers() {
        let tmp = TempDir::new();
        let preview = tmp.path().join("CSMModulesPreview");
        let target = tmp.path().join("CoAServerManager");
        let srv = tmp.path().join("Servers/OnlyOnce");
        fs::create_dir_all(&srv).unwrap();
        fs::create_dir_all(&preview).unwrap();

        let prev_reg = Registry::at(preview.join("installs.json"));
        prev_reg.register("only-once", &srv).unwrap();

        let first = migrate_if_needed(&preview, &target);
        assert!(first.migrated);
        assert_eq!(first.servers_added, 1);

        let target_reg = Registry::at(target.join("installs.json"));
        target_reg.unregister("only-once").unwrap();
        assert!(target_reg.list().unwrap().is_empty());

        let second = migrate_if_needed(&preview, &target);
        assert_eq!(second, MigrationSummary::default());
        assert!(target_reg.list().unwrap().is_empty());
    }

    #[test]
    fn noop_when_same_directory_or_preview_missing() {
        let tmp = TempDir::new();
        let preview = tmp.path().join("CSMModulesPreview");
        let target = tmp.path().join("CoAServerManager");
        assert_eq!(migrate_if_needed(&preview, &target), MigrationSummary::default());

        fs::create_dir_all(&preview).unwrap();
        assert_eq!(migrate_if_needed(&preview, &preview), MigrationSummary::default());
        assert!(!preview.join(MARKER_FILE).exists());
    }
}
