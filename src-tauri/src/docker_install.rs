//! The Linux (Docker) side of the install commands. `lib.rs` asks `coa_core::platform::flavor()` once per command and
//! calls this module for a Docker install; the code for a repack install stays where it was and is not changed by what
//! happens here.

use std::path::{Path, PathBuf};

use coa_core::docker::{self, install as core_install, SystemDocker};
use coa_core::download::Cancel;
use coa_core::install::{Preflight, Source};
use coa_core::registry::Registry;
use coa_core::{Error, Result};
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use super::{blocking, data_dir, summary, AppState, InstallRequirements, ServerSummary, UiError};

/// What the install screen needs to know about this computer before it asks anything.
#[derive(Serialize)]
pub struct Environment {
    pub flavor: coa_core::platform::Flavor,
    pub default_dir: String,
    /// Why Docker cannot be used (not installed, not running, no permission), in Docker's own words; none when it works.
    pub docker_problem: Option<String>,
}

pub fn default_dir() -> String {
    default_dir_in(std::env::var("HOME").ok().as_deref())
}

fn default_dir_in(home: Option<&str>) -> String {
    match home
        .map(|h| h.trim_end_matches('/'))
        .filter(|h| !h.is_empty())
    {
        Some(h) => format!("{h}/CoaServer"),
        None => "/srv/coa".into(),
    }
}

pub fn docker_problem() -> Option<String> {
    docker::check_docker(&SystemDocker)
        .err()
        .map(|e| e.to_string())
}

pub fn environment() -> Environment {
    Environment {
        flavor: coa_core::platform::flavor(),
        default_dir: default_dir(),
        docker_problem: docker_problem(),
    }
}

pub fn preflight(
    dest: &str,
    data: Option<String>,
    needed: Option<u64>,
    registry: &Registry,
) -> Preflight {
    // The size comes from the signed package list when the screen already has it; it is checked again at install time.
    core_install::preflight(
        Path::new(dest),
        Path::new(data.as_deref().unwrap_or("")),
        needed.unwrap_or(1024 * 1024 * 1024),
        registry,
    )
}

/// A package the owner named (a folder or an address), if any.
fn custom_package(custom: Option<String>) -> Option<Source> {
    let pick = custom.filter(|s| !s.trim().is_empty()).or_else(|| {
        std::env::var("COA_PACKAGE_SOURCE")
            .ok()
            .filter(|s| !s.trim().is_empty())
    })?;
    Some(if pick.to_ascii_lowercase().starts_with("http") {
        Source::Url(pick)
    } else {
        Source::Dir(PathBuf::from(pick))
    })
}

/// Where a new Linux server comes from and the key its package must carry: a package the owner named
/// (signed with the stable key), else the signed `preview-linux` channel (preview key). A Linux preview
/// package is a complete server with the plugin-host core, so the server needs no first update.
pub fn package_source(custom: Option<String>) -> Result<(Source, String)> {
    package_source_with(custom, || coa_core::channels::resolve("preview-linux"))
}

fn package_source_with(
    custom: Option<String>,
    channel: impl FnOnce() -> Result<Source>,
) -> Result<(Source, String)> {
    if let Some(source) = custom_package(custom) {
        let key = named_package_key(&source);
        return Ok((source, key));
    }
    match channel() {
        Ok(source) => Ok((source, trusted_key(coa_core::signing::PREVIEW_PUBLIC_KEY))),
        Err(Error::PackageNotPublished(_)) => Err(Error::Invalid(
            "No Linux Modules Preview server has been published yet. Choose a server package (a folder or an address)."
                .into(),
        )),
        Err(error) => Err(error),
    }
}

/// A package the owner named may be a stable server (stable key) or a Linux Modules Preview server that is not on
/// the channel yet (preview key): the key whose signature its manifest carries. When neither verifies, the stable
/// key, so the install reports the bad signature.
fn named_package_key(source: &Source) -> String {
    let stable = trusted_key(coa_core::signing::EMBEDDED_PUBLIC_KEY);
    let preview = trusted_key(coa_core::signing::PREVIEW_PUBLIC_KEY);
    coa_core::pkgsource::signing_key_of(source, &[&stable, &preview])
        .unwrap_or(&stable)
        .to_string()
}

/// The key a Linux package must be signed with. A debug build (`tauri dev`) may name another one in `COA_DEV_TRUSTED_KEY`,
/// to try the installer on a package signed with a throwaway key; a release build always uses the real key.
fn trusted_key(real: &str) -> String {
    #[cfg(debug_assertions)]
    if let Ok(k) = std::env::var("COA_DEV_TRUSTED_KEY") {
        if !k.trim().is_empty() {
            return k.trim().to_string();
        }
    }
    real.to_string()
}

pub async fn requirements(
    package: Option<String>,
) -> std::result::Result<InstallRequirements, UiError> {
    blocking(move || {
        let (source, key) = package_source(package)?;
        let (m, _) = coa_core::pkgsource::fetch_manifest(&source, &key)?;
        let archive = m
            .archive
            .ok_or_else(|| Error::InvalidManifest("no archive".into()))?;
        Ok(InstallRequirements {
            download_bytes: archive.parts.iter().map(|p| p.size).sum(),
            unpacked_bytes: archive.unpacked_size,
            version: m.version,
        })
    })
    .await
}

pub async fn install(
    app: AppHandle,
    state: State<'_, AppState>,
    dest: String,
    package: Option<String>,
    data: Option<String>,
) -> std::result::Result<ServerSummary, UiError> {
    let data_dir_path = PathBuf::from(
        data.filter(|d| !d.trim().is_empty())
            .ok_or_else(|| Error::Invalid("Choose the folder that holds the game data.".into()))?,
    );
    let cancel = Cancel::default();
    *state
        .install_cancel
        .lock()
        .map_err(|_| Error::Invalid("state poisoned".into()))? = Some(cancel.clone());
    let registry = Registry::at(data_dir().join("installs.json"));
    let dest_path = PathBuf::from(dest);
    let result = tauri::async_runtime::spawn_blocking(move || {
        let (source, key) = package_source(package)?;
        let done = core_install::install(
            &core_install::Params {
                source,
                dest: dest_path,
                data_dir: data_dir_path,
                trusted_key: &key,
                registry: &registry,
                cancel,
            },
            &|step| {
                let _ = app.emit("install-progress", step);
            },
        )?;
        // As on Windows, a new Modules Preview server starts with the bare core; the owner adds modules
        // from the Modules page.
        let root = PathBuf::from(&done.path);
        if coa_core::provenance::realm_host_fingerprint(&root).is_some() {
            coa_core::rebuild::decline_recommended(&root)?;
        }
        Ok::<_, Error>(done)
    })
    .await;
    if let Ok(mut c) = state.install_cancel.lock() {
        *c = None;
    }
    let done = result.map_err(|e| Error::Invalid(e.to_string()))??;
    Ok(summary(done.id, PathBuf::from(done.path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_folder_is_in_the_home_folder() {
        assert_eq!(default_dir_in(Some("/home/ana")), "/home/ana/CoaServer");
        assert_eq!(default_dir_in(Some("/home/ana/")), "/home/ana/CoaServer");
        assert_eq!(default_dir_in(None), "/srv/coa");
        assert_eq!(default_dir_in(Some("")), "/srv/coa");
    }

    #[test]
    fn a_named_package_wins_else_the_linux_preview_channel_with_its_key() {
        std::env::remove_var("COA_PACKAGE_SOURCE");
        std::env::remove_var("COA_DEV_TRUSTED_KEY");
        let unpublished = || Err(Error::PackageNotPublished("preview-linux.json".into()));
        assert!(package_source_with(None, unpublished).is_err());
        assert!(package_source_with(Some("   ".into()), unpublished).is_err());
        let (src, key) = package_source_with(None, || Ok(Source::Url("https://example.org/rel".into()))).unwrap();
        assert!(matches!(src, Source::Url(_)));
        assert_eq!(key, coa_core::signing::PREVIEW_PUBLIC_KEY);
        let (src, key) = package_source_with(Some("/tmp/pkg".into()), unpublished).unwrap();
        assert!(matches!(src, Source::Dir(_)));
        assert_eq!(key, coa_core::signing::EMBEDDED_PUBLIC_KEY);
        assert!(matches!(
            package_source_with(Some("https://example.org/pkg".into()), unpublished).unwrap().0,
            Source::Url(_)
        ));
    }
}
