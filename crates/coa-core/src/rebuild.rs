//! Keeps installed plugins usable across core changes.
//!
//! A plugin loads only into the core whose ABI fingerprint it was built with, and the core changes almost
//! every day. After a core update (or a rollback) every plugin that should run is brought to the current
//! fingerprint: an earlier build already in the store is reused, otherwise it is rebuilt from the sources
//! it was last built from. A plugin that cannot be brought up to date is switched off with the reason; the
//! core update itself always goes ahead.

use std::fs;
use std::path::Path;

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::build_engine;
use crate::error::Result;
use crate::plugins;

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(tag = "result", rename_all = "camelCase")]
pub enum ModuleRebuild {
    /// Already built for this core.
    UpToDate { id: String },
    /// An earlier build for this core was still in the store (a rollback to a core seen before).
    Reused { id: String },
    Rebuilt { id: String, seconds: u64 },
    /// A module the core recommends, built and switched on for the first time (the move from a core
    /// with the module built in to a core that loads it as a plugin).
    Installed { id: String, seconds: u64 },
    /// Switched off; `also` lists the plugins that depend on it and were switched off with it.
    Disabled { id: String, reason: String, also: Vec<String> },
}

/// Whether a plugin takes part: enabled, or switched off earlier only because a rebuild failed.
fn wanted(entry: &plugins::PluginEntry) -> bool {
    entry.installed && (entry.enabled || entry.disabled_reason.is_some())
}

/// Brings every plugin that should run to the realm's current core. Does nothing for a core without
/// plugin support. Never fails because of one plugin: each outcome is reported.
pub fn rebuild_for_current_core(
    realm_root: &Path,
    progress: &dyn Fn(&str, &str),
) -> Result<Vec<ModuleRebuild>> {
    let Some(host) = crate::provenance::realm_host_fingerprint(realm_root) else {
        return Ok(Vec::new());
    };
    let mut out = install_recommended(realm_root, progress);
    let registry = plugins::load_registry(realm_root)?;
    for (id, entry) in registry.plugins.iter().filter(|(_, e)| wanted(e)) {
        if out.iter().any(|o| matches!(o, ModuleRebuild::Installed { id: done, .. } if done == id)) {
            continue;
        }
        if built_into_core(realm_root, id) {
            plugins::disable_with_reason(realm_root, id, "this version of the server has the module built in")?;
            continue;
        }
        if entry.enabled && plugins::installed_plugin_fingerprint(realm_root, id).as_deref() == Some(host.as_str()) {
            out.push(ModuleRebuild::UpToDate { id: id.clone() });
            continue;
        }
        if out.iter().any(|o| matches!(o, ModuleRebuild::Disabled { also, .. } if also.contains(id))) {
            continue; // switched off together with a plugin it depends on
        }
        progress(id, "Building the module for the new core");
        let result = bring_up_to_date(realm_root, id, &host, progress).and_then(|done| {
            if !plugins::load_registry(realm_root).map_err(|e| e.to_string())?.plugins.get(id).is_some_and(|e| e.enabled) {
                plugins::set_enabled(realm_root, id, true).map_err(|e| e.to_string())?;
            }
            Ok(done)
        });
        out.push(match result {
            Ok(done) => done,
            Err(reason) => {
                let reason = first_line(&reason);
                progress(id, &format!("Switched off: {reason}"));
                let off = plugins::disable_with_reason(realm_root, id, &reason)?;
                ModuleRebuild::Disabled { id: id.clone(), reason, also: off.into_iter().skip(1).collect() }
            }
        });
    }
    Ok(out)
}

fn bring_up_to_date(
    realm_root: &Path,
    id: &str,
    host: &str,
    progress: &dyn Fn(&str, &str),
) -> std::result::Result<ModuleRebuild, String> {
    if let Some(sha) = stored_build_for(realm_root, id, host) {
        reuse_stored(realm_root, id, &sha).map_err(|e| e.to_string())?;
        return Ok(ModuleRebuild::Reused { id: id.to_string() });
    }
    if let Some(res) = try_install_prebuilt(realm_root, id, host, None, Apply::Update) {
        res?;
        return Ok(ModuleRebuild::Reused { id: id.to_string() });
    }
    let recipe = build_engine::read_build_recipe(realm_root, id);
    let has_local_sources = recipe.as_ref().is_some_and(|r| {
        !r.source_dir.as_os_str().is_empty()
            && r.source_dir.is_dir()
            && r.bundled.iter().all(|b| b.is_dir())
    });
    if !has_local_sources {
        if let Some(rec) = recommended(realm_root).and_then(|r| r.modules.into_iter().find(|m| m.id == id)) {
            let started = std::time::Instant::now();
            install_module_sources(realm_root, &rec, Apply::Update, None)?;
            return Ok(ModuleRebuild::Rebuilt { id: id.to_string(), seconds: started.elapsed().as_secs() });
        }
        if recipe.is_none() {
            return Err("the manager does not know which sources this module was built from; install it again".into());
        }
        return Err("the module's sources are no longer on this PC; install it again".into());
    }
    let recipe = recipe.unwrap();
    let started = std::time::Instant::now();
    let built = build_engine::build_module_with_bundle(&recipe.source_dir, &recipe.bundled, realm_root, None, None)
        .map_err(|e| e.to_string())?;
    if !built.success {
        // Never fall through to a package left by an earlier build: that one was made for the old core.
        return Err(build_failure_reason(&built.errors));
    }
    if built.module_id != id {
        return Err(format!("the sources now build module '{}', not '{id}'", built.module_id));
    }
    progress(id, "Installing the rebuilt module");
    let (meta, dll, confs) = crate::preview::built_package(realm_root, id, &built.version).map_err(|e| e.to_string())?;
    let confs: Vec<(String, &[u8])> = confs.iter().map(|(n, b)| (n.clone(), b.as_slice())).collect();
    plugins::update(realm_root, meta, &dll, None, &confs).map_err(|e| e.to_string())?;
    if plugins::installed_plugin_fingerprint(realm_root, id).as_deref() != Some(host) {
        return Err("the rebuilt module does not match the installed core".into());
    }
    Ok(ModuleRebuild::Rebuilt { id: id.to_string(), seconds: started.elapsed().as_secs() })
}

/// Why a module did not build for the new core, from the compiler's first error.
fn build_failure_reason(errors: &[build_engine::BuildErrorDiagnostic]) -> String {
    match errors.first() {
        Some(e) if !e.file.is_empty() => {
            let file = e.file.rsplit(['/', '\\']).next().unwrap_or(&e.file);
            format!("it does not build for the new core: {} ({file}:{}, {})", first_line(&e.message), e.line, e.error_code)
        }
        Some(e) => format!("it does not build for the new core: {}", first_line(&e.message)),
        None => "it does not build for the new core".into(),
    }
}

/// The store keeps every build by content hash: find one made for `host`.
fn stored_build_for(realm_root: &Path, id: &str, host: &str) -> Option<String> {
    let dir = plugins::store_dir(realm_root).join(id);
    fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let dll = e.path().join(format!("{id}.{}", crate::plugins::PLUGIN_EXT));
        (crate::provenance::file_abi_fingerprint(&dll).as_deref() == Some(host))
            .then(|| e.file_name().to_string_lossy().into_owned())
    })
}

fn reuse_stored(realm_root: &Path, id: &str, sha: &str) -> Result<()> {
    let dir = plugins::store_dir(realm_root).join(id).join(sha);
    let meta = plugins::load_store_metadata(realm_root, id, sha)?;
    let dll = fs::read(dir.join(format!("{id}.{}", crate::plugins::PLUGIN_EXT)))?;
    let mut confs = Vec::new();
    for name in &meta.conf_files {
        if let Ok(bytes) = fs::read(dir.join(name)) {
            confs.push((name.clone(), bytes));
        }
    }
    let confs: Vec<(String, &[u8])> = confs.iter().map(|(n, b)| (n.clone(), b.as_slice())).collect();
    plugins::update(realm_root, meta, &dll, None, &confs)
}

// ---------------------------------------------------------------------------------------------------
// Modules the core recommends
// ---------------------------------------------------------------------------------------------------

static SOURCE_CACHE: OnceLock<PathBuf> = OnceLock::new();

/// Where module sources are downloaded (the app's own cache); set once at startup.
pub fn set_source_cache(dir: PathBuf) {
    let _ = SOURCE_CACHE.set(dir);
}

fn source_cache() -> PathBuf {
    SOURCE_CACHE.get().cloned().unwrap_or_else(|| std::env::temp_dir().join("coa_github_cache"))
}

/// `Core/plugins/recommended.json`, shipped with a plugin-host core: the modules a server of the
/// monolithic release had built in, at the commits this core was qualified with.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Recommended {
    pub schema: u32,
    pub modules: Vec<RecommendedModule>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RecommendedModule {
    pub id: String,
    /// `owner/name` on GitHub.
    pub repo: String,
    pub commit: String,
    /// Source trees compiled into the same plugin: a folder of this repository, or of another one.
    #[serde(default)]
    pub bundled: Vec<BundledSource>,
    /// When to install it: "always" (default), "config:<file>:<key>=<value>" (the owner had it switched
    /// on in that module config), or "unless:<id>" (a module that excludes it is switched on).
    #[serde(default)]
    pub when: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BundledSource {
    #[serde(default)]
    pub repo: Option<String>,
    #[serde(default)]
    pub commit: Option<String>,
    #[serde(default)]
    pub path: String,
}

/// The repository of the core itself. Modules kept in its `modules/` folder only come as prebuilt plugins.
const CORE_REPOSITORY: &str = "Corfirean/azerothcore-wotlk-coa";

/// Modules that were part of the world server until they became plugins. A core that does not list them still has them
/// inside.
const ONCE_IN_THE_CORE: &[&str] = &["ah-bot", "mod-pbc", "npc-enchanter", "time-is-time"];

/// How a module that was left out is recorded; anything else means it was installed or declined.
const NOT_WANTED: &str = "not wanted";

/// The modules this core loads as plugins; None for a core without such a list (everything built in, or a bare host).
pub fn plugin_modules(realm_root: &Path) -> Option<Vec<String>> {
    recommended(realm_root).map(|r| r.modules.into_iter().map(|m| m.id).collect())
}

/// Whether this core carries the module inside the world server, so its plugin must stay switched off.
pub fn built_into_core(realm_root: &Path, id: &str) -> bool {
    ONCE_IN_THE_CORE.contains(&id) && plugin_modules(realm_root).is_some_and(|ids| !ids.iter().any(|m| m == id))
}

/// Whether the module was never installed here, as opposed to removed by the owner.
pub fn never_installed(realm_root: &Path, id: &str) -> bool {
    load_handled(realm_root).get(id).is_none_or(|how| how.starts_with(NOT_WANTED))
}

/// Remembers that the owner removed a module, so that no core update brings it back.
pub(crate) fn mark_removed(realm_root: &Path, id: &str) {
    let mut handled = load_handled(realm_root);
    handled.insert(id.to_string(), "removed by the owner".into());
    save_handled(realm_root, &handled);
}

/// Makes sure the plugin of a module that is about to be switched on is there and fits this core. A module installed
/// now stays switched off until the caller switches it on. Does nothing for a module this core has built in.
pub fn ensure_installed(realm_root: &Path, id: &str) -> std::result::Result<(), String> {
    let Some(m) = recommended(realm_root).and_then(|r| r.modules.into_iter().find(|m| m.id == id)) else {
        return Ok(());
    };
    plugins::require_server_stopped(realm_root).map_err(|e| e.to_string())?;
    if plugins::load_registry(realm_root).map_err(|e| e.to_string())?.plugins.contains_key(id) {
        if let Some(host) = crate::provenance::realm_host_fingerprint(realm_root) {
            if plugins::installed_plugin_fingerprint(realm_root, id).as_deref() != Some(host.as_str()) {
                bring_up_to_date(realm_root, id, &host, &|_, _| {})?;
            }
        }
        return Ok(());
    }
    install_one(realm_root, &m, false)?;
    let mut handled = load_handled(realm_root);
    handled.insert(m.id.clone(), m.commit.clone());
    save_handled(realm_root, &handled);
    Ok(())
}

fn recommended(realm_root: &Path) -> Option<Recommended> {
    let path = plugins::plugins_install_dir(realm_root).join("recommended.json");
    let r: Recommended = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    (r.schema == 1).then_some(r)
}

/// `.manager/recommended-modules.json`: recommended modules already dealt with (installed, or not wanted
/// by their rule), so a module the owner later removes is not installed again.
fn handled_path(realm_root: &Path) -> PathBuf {
    plugins::meta_dir(realm_root).join("recommended-modules.json")
}

fn load_handled(realm_root: &Path) -> BTreeMap<String, String> {
    fs::read(handled_path(realm_root)).ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| serde_json::from_value(v.get("handled")?.clone()).ok())
        .unwrap_or_default()
}

fn save_handled(realm_root: &Path, handled: &BTreeMap<String, String>) {
    let body = serde_json::json!({ "schema": 1, "handled": handled });
    let _ = fs::create_dir_all(plugins::meta_dir(realm_root));
    let text = serde_json::to_string_pretty(&body).unwrap_or_default();
    let _ = crate::fsx::atomic_write(&handled_path(realm_root), text.as_bytes());
}

/// Whether `rule` asks for the module on this server, given the plugins already switched on.
fn rule_allows(realm_root: &Path, rule: Option<&str>, enabled: &[String]) -> bool {
    let rule = rule.unwrap_or("always");
    if rule == "always" {
        return true;
    }
    if let Some(other) = rule.strip_prefix("unless:") {
        return !enabled.iter().any(|e| e == other);
    }
    if let Some(spec) = rule.strip_prefix("config:") {
        let Some((file, kv)) = spec.split_once(':') else { return false };
        let Some((key, value)) = kv.split_once('=') else { return false };
        if file.contains('/') || file.contains('\\') || file.contains("..") {
            return false;
        }
        let path = plugins::modules_config_dir(realm_root).join(file);
        return fs::read(&path).ok()
            .and_then(|b| crate::config::parser::ConfFile::parse_bytes(&b).ok())
            .and_then(|c| c.get(key).map(|v| v.trim().trim_matches('"') == value))
            .unwrap_or(false);
    }
    false
}

fn split_repo(repo: &str) -> std::result::Result<(&str, &str), String> {
    repo.split_once('/')
        .filter(|(o, r)| !o.is_empty() && !r.is_empty() && !r.contains('/'))
        .ok_or_else(|| format!("invalid repository '{repo}'"))
}

/// Mark a server that starts with the bare core: the modules the core recommends are not installed on it
/// (the owner adds modules from the Modules page). Taken into account the first time a plugin-host core
/// arrives; after that every recommended module counts as dealt with.
pub fn decline_recommended(realm_root: &Path) -> Result<()> {
    let body = serde_json::json!({ "schema": 1, "handled": load_handled(realm_root), "declineAll": true });
    fs::create_dir_all(plugins::meta_dir(realm_root))?;
    crate::fsx::atomic_write(&handled_path(realm_root), serde_json::to_string_pretty(&body)?.as_bytes())
}

fn declined_all(realm_root: &Path) -> bool {
    fs::read(handled_path(realm_root)).ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.get("declineAll")?.as_bool())
        .unwrap_or(false)
}

fn install_recommended(realm_root: &Path, progress: &dyn Fn(&str, &str)) -> Vec<ModuleRebuild> {
    let Some(rec) = recommended(realm_root) else { return Vec::new() };
    let mut handled = load_handled(realm_root);
    if declined_all(realm_root) {
        for m in &rec.modules {
            handled.entry(m.id.clone()).or_insert_with(|| "not installed: new server with the bare core".into());
        }
        save_handled(realm_root, &handled); // drops the mark: it applies to this first core only
        return Vec::new();
    }
    let mut out = Vec::new();
    for m in &rec.modules {
        let registry = plugins::load_registry(realm_root).unwrap_or_default();
        if registry.plugins.contains_key(&m.id) {
            continue;
        }
        // Left out earlier because it was switched off: the owner may have switched it on in its settings since.
        if handled.get(&m.id).is_some_and(|how| {
            !how.starts_with(NOT_WANTED) || config_switch(realm_root, &m.id, false) != Some(true)
        }) {
            continue;
        }
        let enabled: Vec<String> = registry.plugins.iter().filter(|(_, e)| e.enabled).map(|(k, _)| k.clone()).collect();
        if !rule_allows(realm_root, m.when.as_deref(), &enabled) {
            handled.insert(m.id.clone(), format!("{NOT_WANTED} ({})", m.when.as_deref().unwrap_or("")));
            continue;
        }
        if config_switch(realm_root, &m.id, true) == Some(false) {
            handled.insert(m.id.clone(), format!("{NOT_WANTED} (disabled in config)"));
            continue;
        }
        progress(&m.id, "Downloading and building the module for this core");
        let started = std::time::Instant::now();
        match install_one(realm_root, m, true) {
            Ok(()) => {
                handled.insert(m.id.clone(), m.commit.clone());
                out.push(ModuleRebuild::Installed { id: m.id.clone(), seconds: started.elapsed().as_secs() });
            }
            // Not marked as handled: the next core change tries again.
            Err(reason) => out.push(ModuleRebuild::Disabled { id: m.id.clone(), reason: first_line(&reason), also: Vec::new() }),
        }
    }
    save_handled(realm_root, &handled);
    out
}

/// The module's own switch in its settings file; with `defaults` also in the template when there is no file yet.
pub(crate) fn config_switch(realm_root: &Path, id: &str, defaults: bool) -> Option<bool> {
    let entry = crate::modules::catalog().into_iter().find(|e| e.id == id).filter(|e| !e.enable_key.is_empty())?;
    let conf_dir = plugins::modules_config_dir(realm_root);
    let names: Vec<&str> = [Some(entry.conf.as_str()), entry.alt_conf.as_deref()].into_iter().flatten().collect();
    let path = names
        .iter()
        .map(|name| conf_dir.join(name))
        .chain(names.iter().filter(|_| defaults).map(|name| conf_dir.join(format!("{name}.dist"))))
        .find(|p| p.is_file())?;
    let conf = crate::config::parser::ConfFile::parse_bytes(&fs::read(path).ok()?).ok()?;
    match conf.get(&entry.enable_key)?.trim().trim_matches('"').to_ascii_lowercase().as_str() {
        "1" | "true" | "yes" | "on" => Some(true),
        "0" | "false" | "no" | "off" => Some(false),
        _ => None,
    }
}

/// The commit this core recommends for an installed module when it differs from the one the module was built
/// from. Never acted on by itself: the owner decides when to update (the Modules page asks).
pub fn available_update(realm_root: &Path, id: &str) -> Option<String> {
    let rec = recommended(realm_root)?;
    let want = &rec.modules.iter().find(|m| m.id == id)?.commit;
    let have = build_engine::read_build_recipe(realm_root, id)?.source_commit?;
    let same = have.starts_with(want.as_str()) || want.starts_with(have.as_str());
    (!same).then(|| want.clone())
}

/// Rebuild one installed module from the commit this core recommends and swap it in (the world must be stopped).
/// The module's settings are merged, not reset, and the previous build stays in the plugin store.
pub fn update_to_recommended(realm_root: &Path, id: &str) -> std::result::Result<String, String> {
    update_to_recommended_with_progress(realm_root, id, None)
}

pub fn update_to_recommended_with_progress(
    realm_root: &Path,
    id: &str,
    progress: Option<std::sync::Arc<dyn Fn(crate::preview::ModuleOperationProgress) + Send + Sync>>,
) -> std::result::Result<String, String> {
    let rec = recommended(realm_root).ok_or("this server's core does not list recommended modules")?;
    let m = rec.modules.iter().find(|m| m.id == id).ok_or_else(|| format!("'{id}' is not a recommended module of this core"))?;
    if !plugins::load_registry(realm_root).map_err(|e| e.to_string())?.plugins.contains_key(id) {
        return Err(format!("'{id}' is not installed"));
    }
    if let Some(host) = crate::provenance::realm_host_fingerprint(realm_root) {
        if let Some(res) = try_install_prebuilt(realm_root, &m.id, &host, Some(&m.commit), Apply::Update) {
            res?;
            let mut handled = load_handled(realm_root);
            handled.insert(m.id.clone(), m.commit.clone());
            save_handled(realm_root, &handled);
            return Ok(m.commit.clone());
        }
    }
    install_module_sources(realm_root, m, Apply::Update, progress)?;
    let mut handled = load_handled(realm_root);
    handled.insert(m.id.clone(), m.commit.clone());
    save_handled(realm_root, &handled);
    Ok(m.commit.clone())
}

fn install_one(realm_root: &Path, m: &RecommendedModule, enable: bool) -> std::result::Result<(), String> {
    if let Some(host) = crate::provenance::realm_host_fingerprint(realm_root) {
        if let Some(res) = try_install_prebuilt(realm_root, &m.id, &host, Some(&m.commit), Apply::Install { enable }) {
            return res;
        }
    }
    install_module_sources(realm_root, m, Apply::Install { enable }, None)
}

/// What to do with a module package: swap it in for the installed one, or add it, switched on or off.
#[derive(Clone, Copy)]
enum Apply {
    Update,
    Install { enable: bool },
}

impl Apply {
    fn run(self, realm_root: &Path, meta: plugins::PluginMetadata, dll: &[u8], confs: &[(String, &[u8])]) -> Result<()> {
        match self {
            Apply::Update => plugins::update(realm_root, meta, dll, None, confs),
            Apply::Install { enable } => plugins::install(realm_root, meta, dll, None, confs, enable),
        }
    }
}

fn commits_match(have: &str, want: &str) -> bool {
    !have.is_empty() && !want.is_empty() && (have.starts_with(want) || want.starts_with(have))
}

/// Installs or updates a plugin from CI-built binaries under `Core/prebuilt-plugins/<id>/` when present,
/// uncorrupted, matching `host`, and (if requested) matching `expected_commit`. Returns `None` to fall back
/// cleanly to local source compilation if no suitable prebuilt package exists.
fn try_install_prebuilt(
    realm_root: &Path,
    id: &str,
    host: &str,
    expected_commit: Option<&str>,
    apply: Apply,
) -> Option<std::result::Result<(), String>> {
    let dir = plugins::prebuilt_dir(realm_root).join(id);
    if !dir.is_dir() {
        return None;
    }
    let dll_path = dir.join(plugins::artifact_name(id));
    let json_path = dir.join("plugin.json");
    if !dll_path.is_file() || !json_path.is_file() {
        return None;
    }
    let manifest: serde_json::Value = serde_json::from_slice(&fs::read(&json_path).ok()?).ok()?;
    if manifest.get("id").and_then(|v| v.as_str()) != Some(id) {
        return None;
    }
    if crate::provenance::file_abi_fingerprint(&dll_path).as_deref() != Some(host) {
        return None;
    }
    let dll_bytes = fs::read(&dll_path).ok()?;
    let sha256 = plugins::sha256_digest(&dll_bytes);
    if manifest.get("dll_sha256").and_then(|v| v.as_str()) != Some(sha256.as_str()) {
        return None;
    }
    let source_commit = manifest
        .get("source_commit")
        .and_then(|v| v.as_str())
        .map(String::from);
    if let Some(want) = expected_commit {
        let have = source_commit.as_deref()?;
        if !commits_match(have, want) {
            return None;
        }
    }

    let mut conf_paths: Vec<(String, Vec<u8>)> = Vec::new();
    if let Ok(entries) = fs::read_dir(&dir) {
        let mut dists: Vec<PathBuf> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("dist")))
            .collect();
        dists.sort();
        for p in dists {
            if let (Some(name), Ok(bytes)) = (p.file_name().map(|n| n.to_string_lossy().into_owned()), fs::read(&p)) {
                conf_paths.push((name, bytes));
            }
        }
    }

    let name = manifest
        .get("name")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or(id)
        .to_string();
    let version = manifest
        .get("version")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .unwrap_or("1.0.0")
        .to_string();

    let meta = plugins::PluginMetadata {
        id: id.to_string(),
        name,
        version,
        description: BTreeMap::new(),
        sha256,
        required: false,
        deps: vec![],
        conf_files: conf_paths.iter().map(|(n, _)| n.clone()).collect(),
        enable_key: None,
        status: Some("release".into()),
        icon: None,
        sql_only: false,
    };

    let confs: Vec<(String, &[u8])> = conf_paths.iter().map(|(n, b)| (n.clone(), b.as_slice())).collect();
    if let Err(e) = apply.run(realm_root, meta, &dll_bytes, &confs) {
        return Some(Err(e.to_string()));
    }
    if plugins::installed_plugin_fingerprint(realm_root, id).as_deref() != Some(host) {
        return Some(Err("the prebuilt module does not match the installed core".into()));
    }
    if let Err(e) = build_engine::record_prebuilt_commit(realm_root, id, source_commit) {
        return Some(Err(e.to_string()));
    }
    Some(Ok(()))
}

fn install_module_sources(
    realm_root: &Path,
    m: &RecommendedModule,
    apply: Apply,
    progress: Option<std::sync::Arc<dyn Fn(crate::preview::ModuleOperationProgress) + Send + Sync>>,
) -> std::result::Result<(), String> {
    if m.repo == CORE_REPOSITORY {
        return Err(format!("the package of '{}' is missing from this server or damaged; update or repair the server", m.id));
    }
    use crate::preview::ModuleOperationProgress;
    let op = if matches!(apply, Apply::Update) { "update" } else { "install" };
    let emit = |stage: &str, pct: u32, msg: String, detail: Option<String>, cur: Option<u32>, tot: Option<u32>| {
        if let Some(ref cb) = progress {
            cb(ModuleOperationProgress {
                module_id: m.id.clone(),
                operation: op.to_string(),
                stage: stage.to_string(),
                progress_pct: pct,
                message: msg,
                detail,
                current_step: cur,
                total_steps: tot,
            });
        }
    };

    emit(
        "FETCHING",
        5,
        "Downloading module sources...".to_string(),
        Some(format!("{}@{}", m.repo, &m.commit[..m.commit.len().min(8)])),
        None,
        None,
    );
    let cache = source_cache();
    let (owner, name) = split_repo(&m.repo)?;
    let primary = crate::module_sources::fetch_pinned(owner, name, &m.commit, &cache).map_err(|e| e.to_string())?;
    let mut bundled = Vec::new();
    for (idx, b) in m.bundled.iter().enumerate() {
        emit(
            "FETCHING",
            12,
            format!("Fetching bundled dependency ({}/{})...", idx + 1, m.bundled.len()),
            b.repo.as_deref().map(|r| {
                let c = b.commit.as_deref().unwrap_or("");
                format!("{r}@{}", &c[..c.len().min(8)])
            }),
            None,
            None,
        );
        let base = match (&b.repo, &b.commit) {
            (Some(repo), Some(commit)) => {
                let (o, n) = split_repo(repo)?;
                crate::module_sources::fetch_pinned(o, n, commit, &cache).map_err(|e| e.to_string())?
            }
            (None, None) => primary.clone(),
            _ => return Err(format!("a bundled source of '{}' needs both repo and commit", m.id)),
        };
        let dir = if b.path.is_empty() { base } else { crate::fsx::safe_join(&base, &b.path).map_err(|e| e.to_string())? };
        if !dir.is_dir() {
            return Err(format!("bundled source '{}' is missing", b.path));
        }
        bundled.push(dir);
    }

    let build_cb: Option<Box<dyn Fn(build_engine::BuildProgressEvent) + Send>> = progress.as_ref().map(|cb| {
        let cb = std::sync::Arc::clone(cb);
        let mod_id = m.id.clone();
        let op_str = op.to_string();
        Box::new(move |ev: build_engine::BuildProgressEvent| {
            let scaled_pct = 15 + ((ev.progress_pct.min(100) * 73) / 100);
            cb(ModuleOperationProgress {
                module_id: mod_id.clone(),
                operation: op_str.clone(),
                stage: ev.step,
                progress_pct: scaled_pct,
                message: ev.message,
                detail: ev.current_file,
                current_step: ev.compiled_files,
                total_steps: ev.total_files,
            });
        }) as Box<dyn Fn(build_engine::BuildProgressEvent) + Send>
    });

    let built = build_engine::build_module_with_bundle(&primary, &bundled, realm_root, None, build_cb).map_err(|e| e.to_string())?;
    if !built.success {
        // Never install a package left by an earlier build: it was made from other sources.
        return Err(build_failure_reason(&built.errors));
    }
    if built.module_id != m.id {
        return Err(format!("the sources build module '{}', not '{}'", built.module_id, m.id));
    }
    emit("INSTALLING", 92, "Installing built module into realm...".to_string(), None, None, None);
    let (meta, dll, confs) = crate::preview::built_package(realm_root, &m.id, &built.version).map_err(|e| e.to_string())?;
    let confs: Vec<(String, &[u8])> = confs.iter().map(|(n, b)| (n.clone(), b.as_slice())).collect();
    apply.run(realm_root, meta, &dll, &confs).map_err(|e| e.to_string())?;
    emit("DONE", 100, "Module updated successfully.".to_string(), None, None, None);
    Ok(())
}


fn first_line(s: &str) -> String {
    let line = s.lines().find(|l| !l.trim().is_empty()).unwrap_or(s).trim();
    if line.chars().count() > 300 { line.chars().take(300).collect::<String>() + "…" } else { line.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::{PluginMetadata, PluginsRegistry};
    use std::collections::BTreeMap;

    /// The smallest PE image with a ".coapl" section, as plugins and plugin hosts carry it.
    fn image(id: &str, fp: &str) -> Vec<u8> {
        let text = format!("COAPLUGIN1|{id}|{fp}\0");
        let mut b = vec![0u8; 0x200];
        b[0] = b'M';
        b[1] = b'Z';
        b[0x3C..0x40].copy_from_slice(&0x40u32.to_le_bytes());
        b[0x40..0x44].copy_from_slice(b"PE\0\0");
        b[0x46..0x48].copy_from_slice(&1u16.to_le_bytes()); // one section, no optional header
        let sec = 0x40 + 24;
        b[sec..sec + 6].copy_from_slice(b".coapl");
        let len = text.len() as u32;
        b[sec + 8..sec + 12].copy_from_slice(&len.to_le_bytes());
        b[sec + 16..sec + 20].copy_from_slice(&len.to_le_bytes());
        b[sec + 20..sec + 24].copy_from_slice(&0x100u32.to_le_bytes());
        b[0x100..0x100 + text.len()].copy_from_slice(text.as_bytes());
        b
    }

    fn meta(id: &str, dll: &[u8]) -> PluginMetadata {
        PluginMetadata {
            id: id.into(),
            name: id.into(),
            version: "1.0.0".into(),
            description: BTreeMap::new(),
            sha256: plugins::sha256_digest(dll),
            required: false,
            deps: vec![],
            conf_files: vec![],
            enable_key: None,
            status: None,
            icon: None,
            sql_only: false,
        }
    }

    fn registry(server: &Path) -> PluginsRegistry {
        plugins::load_registry(server).unwrap()
    }

    #[test]
    fn plugins_follow_the_core_or_are_switched_off_with_a_reason() {
        let old_fp = "a".repeat(64);
        let new_fp = "b".repeat(64);
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &old_fp)).unwrap();

        // "kept" was built for both cores (the store has both builds); "lost" only for the old one and
        // the manager has no recipe to rebuild it from.
        let kept_new = image("kept", &new_fp);
        let kept_old = image("kept", &old_fp);
        plugins::install(server, meta("kept", &kept_new), &kept_new, None, &[], true).unwrap();
        plugins::update(server, meta("kept", &kept_old), &kept_old, None, &[]).unwrap();
        let lost = image("lost", &old_fp);
        plugins::install(server, meta("lost", &lost), &lost, None, &[], true).unwrap();
        // A plugin the owner switched off stays off and is not rebuilt.
        let idle = image("idle", &old_fp);
        plugins::install(server, meta("idle", &idle), &idle, None, &[], false).unwrap();

        // Same core: nothing to do.
        let same = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(same, vec![
            ModuleRebuild::UpToDate { id: "kept".into() },
            ModuleRebuild::UpToDate { id: "lost".into() },
        ]);

        // New core.
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &new_fp)).unwrap();
        let out = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(out[0], ModuleRebuild::Reused { id: "kept".into() });
        assert!(matches!(&out[1], ModuleRebuild::Disabled { id, reason, .. } if id == "lost" && reason.contains("install it again")));
        assert_eq!(out.len(), 2);
        let reg = registry(server);
        assert!(reg.plugins["kept"].enabled);
        assert_eq!(plugins::installed_plugin_fingerprint(server, "kept").as_deref(), Some(new_fp.as_str()));
        assert!(!reg.plugins["lost"].enabled);
        assert!(reg.plugins["lost"].disabled_reason.is_some());
        assert!(!reg.plugins["idle"].enabled && reg.plugins["idle"].disabled_reason.is_none());
        let lock = fs::read_to_string(plugins::lockfile_path(server)).unwrap();
        assert!(lock.contains("kept") && !lock.contains("\"lost\""), "{lock}");

        // Back to the old core (a rollback): the old builds are put back, "lost" is switched on again.
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &old_fp)).unwrap();
        let back = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(back, vec![
            ModuleRebuild::Reused { id: "kept".into() },
            ModuleRebuild::Reused { id: "lost".into() },
        ]);
        let reg = registry(server);
        assert!(reg.plugins["kept"].enabled && reg.plugins["lost"].enabled);
        assert!(reg.plugins["lost"].disabled_reason.is_none());
    }

    #[test]
    fn recommended_modules_follow_what_the_owner_used() {
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/configs/modules")).unwrap();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &"c".repeat(64))).unwrap();
        let conf = server.join("Core/configs/modules/playerbots.conf");

        fs::write(&conf, "AiPlayerbot.Enabled = 1\n").unwrap();
        assert!(rule_allows(server, Some("config:playerbots.conf:AiPlayerbot.Enabled=1"), &[]));
        fs::write(&conf, "AiPlayerbot.Enabled = 0\n").unwrap();
        assert!(!rule_allows(server, Some("config:playerbots.conf:AiPlayerbot.Enabled=1"), &[]));
        assert!(!rule_allows(server, Some("config:../x.conf:A=1"), &[]));
        assert!(!rule_allows(server, Some("unless:playerbots"), &["playerbots".into()]));
        assert!(rule_allows(server, Some("unless:playerbots"), &["companions".into()]));
        assert!(rule_allows(server, None, &[]));
        assert!(!rule_allows(server, Some("sometimes"), &[]));

        // SQUID was off on the old server: it is not installed, and is not offered again later. A module
        // whose sources cannot be fetched is reported and retried at the next core change.
        fs::write(server.join("Core/plugins/recommended.json"), r#"{"schema":1,"modules":[
            {"id":"playerbots","repo":"Zyth45/mod-playerbots","commit":"0000000000000000000000000000000000000000","when":"config:playerbots.conf:AiPlayerbot.Enabled=1"},
            {"id":"companions","repo":"not-a-repo","commit":"0000000000000000000000000000000000000000","when":"unless:playerbots"}]}"#).unwrap();
        let out = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], ModuleRebuild::Disabled { id, reason, .. } if id == "companions" && reason.contains("invalid repository")));
        let handled = load_handled(server);
        assert!(handled["playerbots"].starts_with("not wanted"));
        assert!(!handled.contains_key("companions"));
    }

    #[test]
    fn a_new_server_with_the_bare_core_installs_no_recommended_module() {
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/configs/modules")).unwrap();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &"c".repeat(64))).unwrap();
        decline_recommended(server).unwrap();
        // the mark is written before the plugin-host core (and its recommended.json) arrives
        fs::write(server.join("Core/plugins/recommended.json"), r#"{"schema":1,"modules":[
            {"id":"companions","repo":"not-a-repo","commit":"0000000000000000000000000000000000000000"}]}"#).unwrap();
        let out = rebuild_for_current_core(server, &|_, _| panic!("nothing is built")).unwrap();
        assert!(out.is_empty(), "{out:?}");
        assert!(load_handled(server)["companions"].contains("bare core"));
        assert!(!declined_all(server), "the mark applies to the first plugin-host core only");
        // a later core change does not bring it back either
        assert!(rebuild_for_current_core(server, &|_, _| panic!("nothing is built")).unwrap().is_empty());
    }

    #[test]
    fn a_newer_recommended_build_is_offered_never_applied_by_itself() {
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/plugins/recommended.json"), r#"{"schema":1,"modules":[
            {"id":"companions","repo":"Corfirean/mod-coa-playerbots","commit":"178a7fde6abe1c3c8813d338073b2c83835da497"}]}"#).unwrap();
        // no recipe: the manager cannot tell what is installed, so it offers nothing
        assert_eq!(available_update(server, "companions"), None);
        let recipes = plugins::meta_dir(server).join("build-recipes");
        fs::create_dir_all(&recipes).unwrap();
        let recipe = |commit: &str| {
            format!(r#"{{"schema":1,"source_dir":"x","bundled":[],"source_commit":"{commit}"}}"#)
        };
        fs::write(recipes.join("companions.json"), recipe("447558bc27d6bb447aaf10eefcb2e85ac2b15c32")).unwrap();
        assert_eq!(
            available_update(server, "companions").as_deref(),
            Some("178a7fde6abe1c3c8813d338073b2c83835da497")
        );
        // already built from the recommended commit (a short form counts too)
        fs::write(recipes.join("companions.json"), recipe("178a7fde")).unwrap();
        assert_eq!(available_update(server, "companions"), None);
        assert_eq!(available_update(server, "unknown-module"), None);
        // a core change rebuilds the old sources and does not move the module to the newer commit
        assert!(load_handled(server).is_empty());
    }

    /// Real run: COA_TEST_RECOMMENDED_REALM is a plugin-host realm with Core/plugins/recommended.json (or
    /// plugins/recommended.json); the modules are downloaded from GitHub, built and switched on.
    #[test]
    fn recommended_modules_install_on_a_real_realm() {
        let Ok(realm) = std::env::var("COA_TEST_RECOMMENDED_REALM") else { return };
        let realm = Path::new(&realm);
        let out = rebuild_for_current_core(realm, &|id, what| println!("{id}: {what}")).unwrap();
        println!("{out:#?}");
        let host = crate::provenance::realm_host_fingerprint(realm).unwrap();
        for o in &out {
            let ModuleRebuild::Installed { id, .. } = o else { panic!("not installed: {o:?}") };
            assert_eq!(plugins::installed_plugin_fingerprint(realm, id).as_deref(), Some(host.as_str()));
        }
        let lock = fs::read_to_string(plugins::lockfile_path(realm)).unwrap();
        println!("{lock}");
    }

    #[test]
    fn a_failed_build_names_the_compiler_error() {
        let e = build_engine::BuildErrorDiagnostic {
            file: "C:\\brk\\src\\PlayerbotAIConfig.cpp".into(),
            line: 1,
            error_code: "C1189".into(),
            message: "#error: coa e2e: this module deliberately does not build\nmore".into(),
            explanation: None,
            resolution: None,
        };
        assert_eq!(
            build_failure_reason(&[e]),
            "it does not build for the new core: #error: coa e2e: this module deliberately does not build (PlayerbotAIConfig.cpp:1, C1189)"
        );
        assert_eq!(build_failure_reason(&[]), "it does not build for the new core");
    }

    #[test]
    fn a_monolithic_core_needs_no_rebuild() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("Core")).unwrap();
        fs::write(dir.path().join("Core/worldserver.exe"), b"MZ no plugin host").unwrap();
        assert!(rebuild_for_current_core(dir.path(), &|_, _| {}).unwrap().is_empty());
    }

    fn write_prebuilt_fixture(server: &Path, id: &str, host_fp: &str, commit: &str, name: &str) -> Vec<u8> {
        let prebuilt = plugins::prebuilt_dir(server).join(id);
        fs::create_dir_all(&prebuilt).unwrap();
        let dll = image(id, host_fp);
        let sha = plugins::sha256_digest(&dll);
        fs::write(prebuilt.join(plugins::artifact_name(id)), &dll).unwrap();
        fs::write(prebuilt.join("mod_test.conf.dist"), format!("{name}.Enabled = 1\n")).unwrap();
        let manifest = serde_json::json!({
            "id": id,
            "name": name,
            "version": "1.0.0",
            "source_commit": commit,
            "dll_sha256": sha,
            "abi_fingerprint": host_fp,
        });
        fs::write(prebuilt.join("plugin.json"), serde_json::to_vec_pretty(&manifest).unwrap()).unwrap();
        dll
    }

    #[test]
    fn prebuilt_recommended_installs_without_compiler_or_network() {
        let host_fp = "d".repeat(64);
        let commit = "1111111111111111111111111111111111111111";
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &host_fp)).unwrap();
        write_prebuilt_fixture(server, "content-scaling", &host_fp, commit, "Content Scaling");
        fs::write(
            server.join("Core/plugins/recommended.json"),
            format!(r#"{{"schema":1,"modules":[{{"id":"content-scaling","repo":"Corfirean/mod-coa-content-scaling","commit":"{commit}"}}]}}"#),
        ).unwrap();

        let out = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(out.len(), 1);
        assert!(matches!(&out[0], ModuleRebuild::Installed { id, .. } if id == "content-scaling"), "{out:?}");
        assert_eq!(plugins::installed_plugin_fingerprint(server, "content-scaling").as_deref(), Some(host_fp.as_str()));
        assert_eq!(build_engine::read_build_recipe(server, "content-scaling").and_then(|r| r.source_commit).as_deref(), Some(commit));
        assert_eq!(available_update(server, "content-scaling"), None);
    }

    #[test]
    fn prebuilt_upgrades_existing_plugin_across_core_change_without_compiler() {
        let old_fp = "a".repeat(64);
        let new_fp = "b".repeat(64);
        let old_commit = "1111111111111111111111111111111111111111";
        let new_commit = "2222222222222222222222222222222222222222";
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &old_fp)).unwrap();
        let old_dll = image("companions", &old_fp);
        plugins::install(server, meta("companions", &old_dll), &old_dll, None, &[], true).unwrap();
        build_engine::record_prebuilt_commit(server, "companions", Some(old_commit.into())).unwrap();

        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &new_fp)).unwrap();
        write_prebuilt_fixture(server, "companions", &new_fp, new_commit, "CoA Companions");

        let out = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(out, vec![ModuleRebuild::Reused { id: "companions".into() }]);
        assert_eq!(plugins::installed_plugin_fingerprint(server, "companions").as_deref(), Some(new_fp.as_str()));
        assert_eq!(build_engine::read_build_recipe(server, "companions").and_then(|r| r.source_commit).as_deref(), Some(new_commit));
    }

    #[test]
    fn corrupt_or_mismatched_prebuilt_is_ignored_and_not_installed() {
        let host_fp = "e".repeat(64);
        let commit = "1111111111111111111111111111111111111111";
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &host_fp)).unwrap();

        // Wrong ABI
        write_prebuilt_fixture(server, "companions", &"f".repeat(64), commit, "CoA Companions");
        assert!(try_install_prebuilt(server, "companions", &host_fp, Some(commit), Apply::Install { enable: true }).is_none());

        // Corrupt digest
        write_prebuilt_fixture(server, "companions", &host_fp, commit, "CoA Companions");
        fs::write(plugins::prebuilt_dir(server).join("companions").join(plugins::artifact_name("companions")), image("companions", &host_fp)).unwrap();
        // Overwrite manifest sha with bad value
        let bad_manifest = serde_json::json!({
            "id": "companions",
            "source_commit": commit,
            "dll_sha256": "0".repeat(64),
        });
        fs::write(plugins::prebuilt_dir(server).join("companions/plugin.json"), serde_json::to_vec(&bad_manifest).unwrap()).unwrap();
        assert!(try_install_prebuilt(server, "companions", &host_fp, Some(commit), Apply::Install { enable: true }).is_none());
    }

    #[test]
    fn update_to_recommended_uses_matching_prebuilt() {
        let host_fp = "1".repeat(64);
        let c1 = "1111111111111111111111111111111111111111";
        let c2 = "2222222222222222222222222222222222222222";
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &host_fp)).unwrap();
        let old_dll = image("content-scaling", &host_fp);
        plugins::install(server, meta("content-scaling", &old_dll), &old_dll, None, &[], true).unwrap();
        build_engine::record_prebuilt_commit(server, "content-scaling", Some(c1.into())).unwrap();

        fs::write(
            server.join("Core/plugins/recommended.json"),
            format!(r#"{{"schema":1,"modules":[{{"id":"content-scaling","repo":"Corfirean/mod-coa-content-scaling","commit":"{c2}"}}]}}"#),
        ).unwrap();
        write_prebuilt_fixture(server, "content-scaling", &host_fp, c2, "Content Scaling");
        assert_eq!(available_update(server, "content-scaling").as_deref(), Some(c2));

        let updated = update_to_recommended(server, "content-scaling").unwrap();
        assert_eq!(updated, c2);
        assert_eq!(available_update(server, "content-scaling"), None);
    }

    #[test]
    fn recommended_skips_explicitly_disabled_modules_but_installs_active_ones() {
        let host_fp = "2".repeat(64);
        let c1 = "1111111111111111111111111111111111111111";
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::create_dir_all(server.join("Core/configs/modules")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &host_fp)).unwrap();
        write_prebuilt_fixture(server, "content-scaling", &host_fp, c1, "Content Scaling");
        write_prebuilt_fixture(server, "companions", &host_fp, c1, "CoA Companions");
        fs::write(
            server.join("Core/plugins/recommended.json"),
            format!(
                r#"{{"schema":1,"modules":[{{"id":"content-scaling","repo":"Corfirean/mod-coa-content-scaling","commit":"{c1}"}},{{"id":"companions","repo":"Corfirean/mod-coa-playerbots","commit":"{c1}","when":"unless:playerbots"}},{{"id":"playerbots","repo":"Zyth45/mod-playerbots","commit":"{c1}","when":"config:playerbots.conf:AiPlayerbot.Enabled=1"}}]}}"#
            ),
        ).unwrap();
        fs::write(server.join("Core/configs/modules/mod-coa-content-scaling.conf"), "CoAContentScaling.Enable = 0\n").unwrap();

        let out = rebuild_for_current_core(server, &|_, _| {}).unwrap();
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(matches!(&out[0], ModuleRebuild::Installed { id, .. } if id == "companions"));
        assert!(load_handled(server)["content-scaling"].contains("disabled"));

        // Fresh realm without active .conf files gets default-on recommended modules (content-scaling + companions)
        let fresh_dir = tempfile::tempdir().unwrap();
        let fresh = fresh_dir.path();
        fs::create_dir_all(fresh.join("Core/plugins")).unwrap();
        fs::write(fresh.join("Core/worldserver.exe"), image("worldserver", &host_fp)).unwrap();
        write_prebuilt_fixture(fresh, "content-scaling", &host_fp, c1, "Content Scaling");
        write_prebuilt_fixture(fresh, "companions", &host_fp, c1, "CoA Companions");
        fs::write(
            fresh.join("Core/plugins/recommended.json"),
            format!(
                r#"{{"schema":1,"modules":[{{"id":"content-scaling","repo":"Corfirean/mod-coa-content-scaling","commit":"{c1}"}},{{"id":"companions","repo":"Corfirean/mod-coa-playerbots","commit":"{c1}","when":"unless:playerbots"}},{{"id":"playerbots","repo":"Zyth45/mod-playerbots","commit":"{c1}","when":"config:playerbots.conf:AiPlayerbot.Enabled=1"}}]}}"#
            ),
        ).unwrap();
        let fresh_out = rebuild_for_current_core(fresh, &|_, _| {}).unwrap();
        assert_eq!(fresh_out.len(), 2, "{fresh_out:?}");
    }

    const C1: &str = "1111111111111111111111111111111111111111";

    /// A server as its owner had it: Companions installed and on, SQUID left out because it was off at the time.
    fn bots_server() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let fp = "3".repeat(64);
        let dir = tempfile::tempdir().unwrap();
        let server = dir.path().join("server");
        let meta_dir = dir.path().join("meta");
        fs::create_dir_all(&meta_dir).unwrap();
        fs::create_dir_all(server.join("Core/plugins")).unwrap();
        fs::create_dir_all(server.join("Core/configs/modules")).unwrap();
        fs::write(server.join("Core/worldserver.exe"), image("worldserver", &fp)).unwrap();
        for id in ["companions", "playerbots", "npc-enchanter"] {
            write_prebuilt_fixture(&server, id, &fp, C1, id);
        }
        fs::write(
            server.join("Core/plugins/recommended.json"),
            format!(
                r#"{{"schema":1,"modules":[{{"id":"playerbots","repo":"Zyth45/mod-playerbots","commit":"{C1}","when":"config:playerbots.conf:AiPlayerbot.Enabled=1"}},{{"id":"companions","repo":"Corfirean/mod-coa-playerbots","commit":"{C1}","when":"unless:playerbots"}},{{"id":"npc-enchanter","repo":"Corfirean/azerothcore-wotlk-coa","commit":"{C1}"}}]}}"#
            ),
        )
        .unwrap();
        let conf = |name: &str, text: &str| fs::write(server.join("Core/configs/modules").join(name), text).unwrap();
        conf("playerbots.conf", "AiPlayerbot.Enabled = 0\n");
        conf("mod_coa_playerbots.conf", "CoaBots.Enable = 1\n");
        conf("npc_enchanter.conf", "Enchanter.Enable = 0\n");
        conf("coa.conf", "CoA.Any = 1\n");
        (dir, server, meta_dir)
    }

    fn set_conf(server: &Path, name: &str, text: &str) {
        fs::write(server.join("Core/configs/modules").join(name), text).unwrap();
    }

    fn conf_value(server: &Path, name: &str, key: &str) -> String {
        let bytes = fs::read(server.join("Core/configs/modules").join(name)).unwrap();
        crate::config::parser::ConfFile::parse_bytes(&bytes).unwrap().get(key).unwrap_or_default().to_string()
    }

    fn card(server: &Path, id: &str) -> crate::modules::ModuleView {
        crate::modules::list(server).into_iter().find(|m| m.id == id).unwrap()
    }

    #[test]
    fn switching_squid_on_installs_it_and_only_then_switches_companions_off() {
        let (_dir, server, meta_dir) = bots_server();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        assert!(registry(&server).plugins["companions"].enabled);
        assert!(!registry(&server).plugins.contains_key("playerbots"));
        assert!(!card(&server, "playerbots").installed, "a settings file alone is not the module");

        crate::modules::switch(&server, &meta_dir, "playerbots", true).unwrap();
        let reg = registry(&server);
        assert!(reg.plugins["playerbots"].enabled && !reg.plugins["companions"].enabled);
        assert!(fs::read_to_string(plugins::lockfile_path(&server)).unwrap().contains("playerbots"));
        assert_eq!(conf_value(&server, "playerbots.conf", "AiPlayerbot.Enabled"), "1");
        assert_eq!(conf_value(&server, "mod_coa_playerbots.conf", "CoaBots.Enable"), "0");
        let view = card(&server, "playerbots");
        assert!(view.installed && view.enabled && view.can_remove);

        crate::modules::switch(&server, &meta_dir, "companions", true).unwrap();
        let reg = registry(&server);
        assert!(!reg.plugins["playerbots"].enabled && reg.plugins["companions"].enabled);
        assert_eq!(conf_value(&server, "playerbots.conf", "AiPlayerbot.Enabled"), "0");
    }

    #[test]
    fn companions_stay_on_when_squid_cannot_be_installed() {
        let (_dir, server, meta_dir) = bots_server();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        fs::remove_dir_all(plugins::prebuilt_dir(&server).join("playerbots")).unwrap();
        let path = server.join("Core/plugins/recommended.json");
        let broken = fs::read_to_string(&path).unwrap().replace("Zyth45/mod-playerbots", "not-a-repository");
        fs::write(&path, broken).unwrap();

        assert!(crate::modules::switch(&server, &meta_dir, "playerbots", true).is_err());
        let reg = registry(&server);
        assert!(reg.plugins["companions"].enabled && !reg.plugins.contains_key("playerbots"));
        assert_eq!(conf_value(&server, "playerbots.conf", "AiPlayerbot.Enabled"), "0");
        assert_eq!(conf_value(&server, "mod_coa_playerbots.conf", "CoaBots.Enable"), "1");
    }

    /// What Manager 1.0.3 left behind: SQUID on in its settings without its plugin, and Companions switched off.
    #[test]
    fn a_module_switched_on_only_in_its_settings_is_reported_and_repaired() {
        let (_dir, server, meta_dir) = bots_server();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        plugins::set_enabled(&server, "companions", false).unwrap();
        set_conf(&server, "playerbots.conf", "AiPlayerbot.Enabled = 1\n");
        set_conf(&server, "mod_coa_playerbots.conf", "CoaBots.Enable = 0\n");
        let view = card(&server, "playerbots");
        assert!(view.missing && !view.installed && !view.enabled);
        assert!(!card(&server, "npc-enchanter").missing);

        // Going back to Companions works and clears the leftover setting.
        crate::modules::switch(&server, &meta_dir, "companions", true).unwrap();
        assert_eq!(conf_value(&server, "playerbots.conf", "AiPlayerbot.Enabled"), "0");
        assert!(!card(&server, "playerbots").missing);

        // The next core update installs what the settings ask for.
        plugins::set_enabled(&server, "companions", false).unwrap();
        set_conf(&server, "playerbots.conf", "AiPlayerbot.Enabled = 1\n");
        let out = rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        assert!(
            out.iter().any(|o| matches!(o, ModuleRebuild::Installed { id, .. } if id == "playerbots")),
            "{out:?}"
        );
        assert!(registry(&server).plugins["playerbots"].enabled);
    }

    #[test]
    fn a_module_moved_out_of_the_core_follows_its_settings_and_can_be_removed_for_good() {
        let (_dir, server, meta_dir) = bots_server();
        set_conf(&server, "npc_enchanter.conf", "Enchanter.Enable = 1\n");
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        let view = card(&server, "npc-enchanter");
        assert!(view.installed && view.enabled && view.can_remove);
        assert_eq!(view.component_type, crate::modules::ComponentType::DynamicDll);
        // Still part of the core: listed by its settings, without a Remove button.
        let core = card(&server, "client-compat");
        assert!(core.installed && !core.can_remove);

        plugins::remove(&server, "npc-enchanter").unwrap();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        let view = card(&server, "npc-enchanter");
        assert!(!view.installed && !view.missing, "removed by the owner, not lost");

        crate::modules::switch(&server, &meta_dir, "npc-enchanter", true).unwrap();
        assert!(card(&server, "npc-enchanter").enabled);
        crate::modules::switch(&server, &meta_dir, "npc-enchanter", false).unwrap();
        assert!(!registry(&server).plugins["npc-enchanter"].enabled);
        assert_eq!(conf_value(&server, "npc_enchanter.conf", "Enchanter.Enable"), "0");
    }

    #[test]
    fn a_squid_plugin_built_by_the_owner_and_removed_is_not_installed_again() {
        let (_dir, server, _) = bots_server();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        plugins::set_enabled(&server, "companions", false).unwrap();
        let dll = image("playerbots", &"3".repeat(64));
        plugins::install(&server, meta("playerbots", &dll), &dll, None, &[], true).unwrap();
        set_conf(&server, "playerbots.conf", "AiPlayerbot.Enabled = 1\n");
        plugins::remove(&server, "playerbots").unwrap();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        assert!(!registry(&server).plugins.contains_key("playerbots"));
        assert!(!card(&server, "playerbots").missing);
    }

    #[test]
    fn an_older_core_keeps_the_modules_it_has_built_in() {
        let (_dir, server, meta_dir) = bots_server();
        set_conf(&server, "npc_enchanter.conf", "Enchanter.Enable = 1\n");
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        // Back to a core that lists only the bots: NPC Enchanter is inside the world server again.
        let path = server.join("Core/plugins/recommended.json");
        let full = fs::read(&path).unwrap();
        let mut rec: serde_json::Value = serde_json::from_slice(&full).unwrap();
        rec["modules"].as_array_mut().unwrap().retain(|m| m["id"] != "npc-enchanter");
        fs::write(&path, serde_json::to_vec(&rec).unwrap()).unwrap();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        assert!(!registry(&server).plugins["npc-enchanter"].enabled, "the world server already has the module");
        let view = card(&server, "npc-enchanter");
        assert!(view.installed && view.enabled && !view.can_remove);
        assert_eq!(view.component_type, crate::modules::ComponentType::CoreEmbedded);
        crate::modules::switch(&server, &meta_dir, "npc-enchanter", false).unwrap();
        crate::modules::switch(&server, &meta_dir, "npc-enchanter", true).unwrap();
        assert!(!registry(&server).plugins["npc-enchanter"].enabled);
        assert!(card(&server, "npc-enchanter").enabled);
        // And forward again: the plugin takes over.
        fs::write(&path, full).unwrap();
        rebuild_for_current_core(&server, &|_, _| {}).unwrap();
        assert!(registry(&server).plugins["npc-enchanter"].enabled);
    }

    #[test]
    fn a_core_module_without_its_package_asks_for_a_repair_instead_of_fetching_the_whole_core() {
        let (_dir, server, meta_dir) = bots_server();
        fs::remove_dir_all(plugins::prebuilt_dir(&server).join("npc-enchanter")).unwrap();
        let error = crate::modules::switch(&server, &meta_dir, "npc-enchanter", true).unwrap_err().to_string();
        assert!(error.contains("npc-enchanter") && error.contains("package"), "{error}");
        assert_eq!(conf_value(&server, "npc_enchanter.conf", "Enchanter.Enable"), "0");
    }
}
