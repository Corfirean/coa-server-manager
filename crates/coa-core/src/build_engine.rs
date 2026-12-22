//! Controlled Build Engine for CoA Dynamic Plugin Architecture.
//!
//! Provides isolated, deterministic, and sandboxed compilation of supported
//! AzerothCore external modules into dynamic DLLs using MSVC, CMake, Ninja,
//! and the CoA Plugin SDK.
//!
//! Enforces:
//! - Strictly controlled build recipes (never executes upstream CMakeLists.txt or arbitrary scripts)
//! - Automatically generated C ABI adapter
//! - Single active concurrent compilation lock with Job Object cancellation
//! - Real-time Ninja/MSVC streaming progress and diagnostics extraction
//! - Output DLL qualification (PE x64, CoaPluginQuery/Init exports, ABI fingerprint matching)
//! - Transactional packaging into CSM Plugin Store (including SQL-only modules)

use std::fs;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use std::time::Instant;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::analyzer::{generate_adapter, AdapterGenerationResult, VerificationStatus};
use crate::error::{Error, Result};
use crate::provenance::parse_pe_exports;
use crate::win_job::JobHandle;

static BUILD_LOCK: Mutex<()> = Mutex::new(());
static ACTIVE_BUILD_CANCEL: AtomicBool = AtomicBool::new(false);
static ACTIVE_BUILD_JOB: Mutex<Option<JobHandle>> = Mutex::new(None);
static BUILD_CPU_PROFILE: AtomicU8 = AtomicU8::new(1); // 0 = Background, 1 = Balanced, 2 = Max

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BuildCpuProfile {
    Background,
    #[default]
    Balanced,
    Max,
}

impl BuildCpuProfile {
    fn as_u8(self) -> u8 {
        match self {
            Self::Background => 0,
            Self::Balanced => 1,
            Self::Max => 2,
        }
    }

    fn from_u8(v: u8) -> Self {
        match v {
            0 => Self::Background,
            2 => Self::Max,
            _ => Self::Balanced,
        }
    }
}

pub fn set_build_cpu_profile(profile: BuildCpuProfile) {
    BUILD_CPU_PROFILE.store(profile.as_u8(), Ordering::SeqCst);
}

pub fn get_build_cpu_profile() -> BuildCpuProfile {
    BuildCpuProfile::from_u8(BUILD_CPU_PROFILE.load(Ordering::SeqCst))
}

/// Request cancellation of the currently running module build and terminate its Windows Job tree.
pub fn cancel_active_build() -> bool {
    ACTIVE_BUILD_CANCEL.store(true, Ordering::SeqCst);
    if let Ok(mut guard) = ACTIVE_BUILD_JOB.lock() {
        if let Some(job) = guard.take() {
            job.terminate();
            return true;
        }
    }
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ToolchainStatus {
    pub msvc_available: bool,
    pub vcvars64_path: Option<String>,
    /// MSVC toolset directory passed to vcvars64 as `-vcvars_ver` (for example 14.44.35207).
    #[serde(default)]
    pub msvc_toolset: Option<String>,
    /// Version of that toolset's cl.exe (for example 19.44.35229).
    #[serde(default)]
    pub msvc_cl_version: Option<String>,
    /// The exact cl.exe version the realm's SDK was built with; plugins built with another one get
    /// another ABI fingerprint and are refused by the core.
    #[serde(default)]
    pub required_cl_version: Option<String>,
    pub cmake_available: bool,
    pub cmake_path: Option<String>,
    pub ninja_available: bool,
    pub ninja_path: Option<String>,
    pub sdk_available: bool,
    pub sdk_dir: Option<String>,
    pub sdk_abi_fingerprint: Option<String>,
    pub ready: bool,
    pub diagnostic_message: String,
    /// "msvc" (Windows) or "docker-clang" (Linux: modules compile in the plugin builder image).
    #[serde(default)]
    pub backend: String,
    /// Linux: the builder image the realm's SDK names (`name@sha256:...`).
    #[serde(default)]
    pub builder_image: Option<String>,
    /// Linux: the image is already on this computer (otherwise the first build downloads it).
    #[serde(default)]
    pub builder_image_present: bool,
    /// Linux: the docker daemon answers.
    #[serde(default)]
    pub docker_ok: bool,
    /// The compiler plugins are built with, as the SDK names it (`MSVC-19.44.35230.0`, `Clang-21.1.8`).
    #[serde(default)]
    pub compiler: Option<String>,
}

/// Which toolchain compiles modules on this computer.
pub fn backend_name() -> &'static str {
    if cfg!(windows) {
        "msvc"
    } else if crate::plugin_builder::host_toolchain_requested() {
        "host-clang"
    } else {
        "docker-clang"
    }
}

/// Linux: the SDK, Docker and the builder image the SDK names. Docker is the only thing the user installs;
/// the image is downloaded by the first build.
/// Downloads the module build image the realm's SDK names (Linux), so the first build does not have to.
pub fn pull_builder_image(realm_root: Option<&Path>) -> Result<ToolchainStatus> {
    let status = detect_toolchain_for(realm_root);
    let image = status.builder_image.clone().ok_or_else(|| {
        Error::Invalid("This server's Plugin SDK names no module build image.".into())
    })?;
    crate::plugin_builder::ensure_image(&crate::docker::SystemDocker, &image)?;
    Ok(detect_toolchain_for(realm_root))
}

fn detect_linux_toolchain(realm_root: Option<&Path>) -> ToolchainStatus {
    use crate::plugin_builder as pb;
    let sdk_dir = std::env::var("COA_PLUGIN_SDK_DIR").ok().filter(|p| Path::new(p).join("CoAPluginSDKConfig.cmake").is_file())
        .or_else(|| realm_root.and_then(realm_sdk_cmake_dir).map(|p| p.to_string_lossy().into_owned()));
    let sdk_path = sdk_dir.as_deref().map(Path::new);
    let builder_image = sdk_path.and_then(pb::builder_image);
    let compiler = sdk_path.and_then(pb::sdk_compiler);
    let host = pb::host_toolchain_requested();
    let (docker_ok, builder_image_present) = match (&builder_image, host) {
        (_, true) => (true, true),
        (Some(image), false) => pb::image_status(&crate::docker::SystemDocker, image),
        (None, false) => (pb::image_status(&crate::docker::SystemDocker, "-").0, false),
    };
    let cmake_path = if host { which_cmd("cmake") } else { builder_image.clone() };
    let ninja_path = if host { which_cmd("ninja") } else { builder_image.clone() };
    let sdk_available = sdk_dir.is_some();
    let ready = sdk_available && docker_ok && (host || builder_image.is_some());
    let diagnostic_message = if ready {
        if builder_image_present || host {
            "Docker, the module build image and the CoA Plugin SDK for this core are ready.".to_string()
        } else {
            "Ready. The first build downloads the module build image (about 1.2 GB).".to_string()
        }
    } else {
        let mut missing = Vec::new();
        if !docker_ok { missing.push("Docker (the daemon is not running or not installed)"); }
        if !sdk_available { missing.push("CoA Plugin SDK for this realm's core"); }
        if sdk_available && builder_image.is_none() && !host { missing.push("a build image named by the SDK (this SDK is not a Linux SDK)"); }
        format!("Build toolchain incomplete. Missing: {}", missing.join(", "))
    };
    ToolchainStatus {
        msvc_available: false,
        vcvars64_path: None,
        msvc_toolset: None,
        msvc_cl_version: None,
        required_cl_version: None,
        cmake_available: host && cmake_path.is_some() || !host && builder_image.is_some(),
        cmake_path,
        ninja_available: host && ninja_path.is_some() || !host && builder_image.is_some(),
        ninja_path,
        sdk_available,
        sdk_abi_fingerprint: sdk_dir.as_deref().and_then(|d| sdk_abi_fingerprint(Path::new(d)).ok()),
        sdk_dir,
        ready,
        diagnostic_message,
        backend: backend_name().into(),
        builder_image,
        builder_image_present,
        docker_ok,
        compiler,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildErrorDiagnostic {
    pub file: String,
    pub line: u32,
    pub error_code: String,
    pub message: String,
    pub explanation: Option<String>,
    pub resolution: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildProgressEvent {
    pub step: String,
    pub progress_pct: u32,
    pub message: String,
    pub log_line: Option<String>,
    #[serde(default)]
    pub compiled_files: Option<u32>,
    #[serde(default)]
    pub total_files: Option<u32>,
    #[serde(default)]
    pub current_file: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildResult {
    pub success: bool,
    pub module_id: String,
    pub module_name: String,
    pub display_name: String,
    pub version: String,
    pub source_commit: Option<String>,
    pub package_path: Option<String>,
    pub dll_path: Option<String>,
    pub dll_sha256: Option<String>,
    pub abi_fingerprint: Option<String>,
    pub duration_seconds: f64,
    pub errors: Vec<BuildErrorDiagnostic>,
    pub log_output: Vec<String>,
    pub verification_status: Option<VerificationStatus>,
}

/// Where a realm keeps the plugin SDKs of its cores: `<realm>/.manager/sdk/<first 8 hex of the host
/// fingerprint>/`. The full fingerprint is checked against the SDK's sdk.json; the short name keeps header
/// paths in Ninja's dependency log under Windows' 260-character limit (beyond it Ninja cannot stat a
/// header, treats it as changed and recompiles everything on every build).
pub fn realm_sdk_store(realm_root: &Path) -> PathBuf {
    let root = if realm_root.is_absolute() {
        realm_root.to_path_buf()
    } else {
        std::env::current_dir()
            .map(|cwd| cwd.join(realm_root))
            .unwrap_or_else(|_| realm_root.to_path_buf())
    };
    root.join(".manager").join("sdk")
}

/// The SDK directory of one host fingerprint inside the realm's store (short 8-hex key).
pub fn realm_sdk_dir(realm_root: &Path, host_fp: &str) -> PathBuf {
    realm_sdk_store(realm_root).join(&host_fp[..host_fp.len().min(8)])
}

/// The cmake directory of the SDK that matches the realm's installed worldserver.exe: a plugin built with
/// any other SDK would be rejected by this host. None when the host records no ABI or no SDK for it is
/// installed. Checks the short 8-hex path first, with a fallback to older 16-hex unpacked SDKs.
pub fn realm_sdk_cmake_dir(realm_root: &Path) -> Option<PathBuf> {
    let host_fp = crate::provenance::realm_host_fingerprint(realm_root)?;
    let short_cmake = realm_sdk_dir(realm_root, &host_fp).join("cmake");
    let legacy_cmake = realm_sdk_store(realm_root)
        .join(&host_fp[..host_fp.len().min(16)])
        .join("cmake");
    let ready = |cmake: &Path| {
        cmake.join("CoAPluginSDKConfig.cmake").is_file()
            && sdk_abi_fingerprint(cmake).ok().as_deref() == Some(host_fp.as_str())
    };
    if ready(&short_cmake) {
        return Some(short_cmake);
    }
    if legacy_cmake != short_cmake && ready(&legacy_cmake) {
        return Some(legacy_cmake);
    }
    // The core package ships its SDK as Core/plugin-sdk.zip (or on-demand via Core/plugins/sdk-source.json);
    // unpack it once into the store.
    if let Ok(true) = unpack_bundled_sdk(realm_root, &host_fp) {
        if ready(&short_cmake) {
            return Some(short_cmake);
        }
    }
    match download_on_demand_sdk(realm_root, &host_fp) {
        Ok(true) if ready(&short_cmake) => Some(short_cmake),
        _ => None,
    }
}

/// The SDK archive a core package ships next to worldserver.exe (repack and flat layouts).
fn bundled_sdk_zip(realm_root: &Path) -> Option<PathBuf> {
    [realm_root.join("Core").join("plugin-sdk.zip"), realm_root.join("plugin-sdk.zip")]
        .into_iter()
        .find(|p| p.is_file())
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SdkSource {
    schema: u32,
    url: String,
    sha256: String,
    #[serde(default)]
    size: u64,
    abi_fingerprint: String,
}

const TRUSTED_SDK_URL_PREFIX: &str = "https://github.com/Corfirean/coa-server-build/releases/download/";

fn sdk_source_path(realm_root: &Path) -> Option<PathBuf> {
    [
        realm_root.join("Core/plugins/sdk-source.json"),
        realm_root.join("plugins/sdk-source.json"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}

fn validated_sdk_source(path: &Path, host_fp: &str) -> Result<SdkSource> {
    let src: SdkSource = serde_json::from_slice(&fs::read(path)?)
        .map_err(|e| Error::Invalid(format!("[SDK_SOURCE] {}: {e}", path.display())))?;
    if src.schema != 1 {
        return Err(Error::Invalid(format!(
            "[SDK_SOURCE] Unsupported sdk-source.json schema {}.",
            src.schema
        )));
    }
    if src.abi_fingerprint != host_fp {
        return Err(Error::Invalid(format!(
            "[SDK_SOURCE] ABI fingerprint {} differs from host {host_fp}.",
            src.abi_fingerprint
        )));
    }
    if src.sha256.len() != 64 || !src.sha256.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(Error::Invalid("[SDK_SOURCE] Invalid sdk-source.json sha256.".into()));
    }
    if src.size == 0 {
        return Err(Error::Invalid("[SDK_SOURCE] sdk-source.json size must be > 0.".into()));
    }
    if !src.url.starts_with(TRUSTED_SDK_URL_PREFIX) {
        return Err(Error::Invalid(format!(
            "[SDK_SOURCE] Untrusted SDK download URL: {}",
            src.url
        )));
    }
    Ok(src)
}

fn download_on_demand_sdk(realm_root: &Path, host_fp: &str) -> Result<bool> {
    let Some(meta_path) = sdk_source_path(realm_root) else {
        return Ok(false);
    };
    let src = validated_sdk_source(&meta_path, host_fp)?;
    let store = realm_sdk_store(realm_root);
    let temp_zip = store.join(format!(".download-{}.zip", &host_fp[..host_fp.len().min(16)]));
    let _ = fs::remove_file(&temp_zip);
    let result = crate::download::fetch(
        &crate::download::Job {
            url: src.url,
            dest: temp_zip.clone(),
            sha256: src.sha256,
            size: src.size,
        },
        &crate::download::Cancel::default(),
        &|_| {},
    )
    .and_then(|()| unpack_sdk_zip(realm_root, &temp_zip, host_fp));
    let _ = fs::remove_file(&temp_zip);
    result
}

/// Unpacks the bundled SDK into the realm's store when it belongs to the installed host. Returns false when
/// there is no bundled SDK or it is for another core (an update replaced worldserver.exe but not the zip).
fn unpack_bundled_sdk(realm_root: &Path, host_fp: &str) -> Result<bool> {
    let Some(zip_path) = bundled_sdk_zip(realm_root) else { return Ok(false) };
    unpack_sdk_zip(realm_root, &zip_path, host_fp)
}

fn unpack_sdk_zip(realm_root: &Path, zip_path: &Path, host_fp: &str) -> Result<bool> {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(fs::File::open(zip_path)?)
        .map_err(|e| Error::Invalid(format!("[SDK_ARCHIVE] {}: {}", zip_path.display(), e)))?;
    let entry_name = |raw: &str| raw.replace('\\', "/");
    let mut sdk_json = String::new();
    {
        let idx = (0..archive.len())
            .find(|&i| archive.by_index(i).map(|e| entry_name(e.name()) == "sdk.json").unwrap_or(false));
        let Some(idx) = idx else { return Ok(false) };
        archive.by_index(idx).map_err(|e| Error::Invalid(e.to_string()))?.read_to_string(&mut sdk_json)?;
    }
    let zip_fp = serde_json::from_str::<serde_json::Value>(&sdk_json)
        .ok()
        .and_then(|v| v.get("abiFingerprint").and_then(|f| f.as_str()).map(str::to_owned));
    if zip_fp.as_deref() != Some(host_fp) {
        return Ok(false);
    }
    let store = realm_sdk_store(realm_root);
    let staging = store.join(format!(".incoming-{}", &host_fp[..host_fp.len().min(8)]));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| Error::Invalid(e.to_string()))?;
        let name = entry_name(entry.name());
        let rel = Path::new(&name);
        if rel.is_absolute() || rel.components().any(|c| !matches!(c, std::path::Component::Normal(_))) {
            return Err(Error::Invalid(format!("[SDK_ARCHIVE] unsafe entry '{}' in {}", name, zip_path.display())));
        }
        let dest = staging.join(rel);
        if name.ends_with('/') {
            fs::create_dir_all(&dest)?;
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)?;
        }
        std::io::copy(&mut entry, &mut fs::File::create(&dest)?)?;
    }
    let dest = realm_sdk_dir(realm_root, host_fp);
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(&staging, &dest)?;
    Ok(true)
}

/// Installs an SDK (a directory with sdk.json, cmake/, include/, lib/) for the realm's current core. The SDK
/// must have been exported from that core: its fingerprint must equal the one worldserver.exe records.
pub fn install_realm_sdk(realm_root: &Path, sdk_root: &Path) -> Result<PathBuf> {
    let host_fp = crate::provenance::realm_host_fingerprint(realm_root).ok_or_else(|| {
        Error::Invalid(format!(
            "[SDK_HOST_UNKNOWN] The worldserver.exe of '{}' records no plugin ABI; it is not a plugin host.",
            realm_root.display()
        ))
    })?;
    let sdk_fp = sdk_abi_fingerprint(&sdk_root.join("cmake"))?;
    if sdk_fp != host_fp {
        return Err(Error::Invalid(format!(
            "[SDK_HOST_MISMATCH] SDK '{}' is for ABI {}, the realm's core is {}.",
            sdk_root.display(), sdk_fp, host_fp
        )));
    }
    let store = realm_sdk_store(realm_root);
    let dest = realm_sdk_dir(realm_root, &host_fp);
    if realm_sdk_cmake_dir(realm_root).is_some() {
        return Ok(dest);
    }
    fs::create_dir_all(&store)?;
    let staging = store.join(format!(".incoming-{}", &host_fp[..host_fp.len().min(8)]));
    if staging.exists() {
        fs::remove_dir_all(&staging)?;
    }
    copy_dir_all(sdk_root, &staging)?;
    if dest.exists() {
        fs::remove_dir_all(&dest)?;
    }
    fs::rename(&staging, &dest)?;
    Ok(dest)
}

fn copy_dir_all(src: &Path, dest: &Path) -> Result<()> {
    fs::create_dir_all(dest)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let target = dest.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir_all(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Detects the MSVC toolchain, CMake and Ninja, without a realm (so without an SDK unless
/// `COA_PLUGIN_SDK_DIR` names one).
pub fn detect_toolchain() -> ToolchainStatus {
    detect_toolchain_for(None)
}

/// Detects the MSVC toolchain, CMake, Ninja, and the CoA Plugin SDK for `realm_root`'s core.
/// `COA_PLUGIN_SDK_DIR` overrides the SDK (development only; the build still checks it against the host).
pub fn detect_toolchain_for(realm_root: Option<&Path>) -> ToolchainStatus {
    if !cfg!(windows) {
        return detect_linux_toolchain(realm_root);
    }
    let installs = visual_studio_installs();
    let ide_tool = |rel: &str| installs.iter().map(|i| i.join(rel)).find(|p| p.is_file()).map(|p| p.to_string_lossy().into_owned());

    let cmake_path = std::env::var("COA_CMAKE").ok().filter(|p| Path::new(p).is_file())
        .or_else(|| ide_tool("Common7\\IDE\\CommonExtensions\\Microsoft\\CMake\\CMake\\bin\\cmake.exe"))
        .or_else(|| which_cmd("cmake.exe"));
    let ninja_path = std::env::var("COA_NINJA").ok().filter(|p| Path::new(p).is_file())
        .or_else(|| ide_tool("Common7\\IDE\\CommonExtensions\\Microsoft\\CMake\\Ninja\\ninja.exe"))
        .or_else(|| which_cmd("ninja.exe"));

    let sdk_dir = std::env::var("COA_PLUGIN_SDK_DIR")
        .ok()
        .map(PathBuf::from)
        .filter(|p| p.join("CoAPluginSDKConfig.cmake").is_file())
        .map(|p| {
            let abs = if p.is_absolute() {
                p
            } else {
                std::env::current_dir().map(|cwd| cwd.join(&p)).unwrap_or(p)
            };
            abs.to_string_lossy().into_owned()
        })
        .or_else(|| realm_root.and_then(realm_sdk_cmake_dir).map(|p| p.to_string_lossy().into_owned()));

    // Match exact cl.exe version first, then fall back to its major.minor toolset family (e.g. 19.44.*).
    let required_cl_version = sdk_dir.as_deref().and_then(|d| sdk_cl_version(Path::new(d)));
    let toolsets = msvc_toolsets(&installs);
    let chosen = match &required_cl_version {
        Some(want) => select_matching_toolset(&toolsets, want),
        None => toolsets.iter().max_by(|a, b| version_key(&a.cl_version).cmp(&version_key(&b.cl_version))),
    };
    let (vcvars64_path, msvc_toolset, msvc_cl_version) = match std::env::var("COA_VCVARS64").ok().filter(|p| Path::new(p).is_file()) {
        Some(over) => (Some(over), None, None),
        None => match chosen {
            Some(t) => (Some(t.vcvars64.to_string_lossy().into_owned()), Some(t.toolset.clone()), Some(t.cl_version.clone())),
            None => (None, None, None),
        },
    };

    let msvc_available = vcvars64_path.is_some();
    let cmake_available = cmake_path.is_some();
    let ninja_available = ninja_path.is_some();
    let sdk_available = sdk_dir.is_some();
    let ready = msvc_available && cmake_available && ninja_available && sdk_available;

    let diagnostic_message = if ready {
        "MSVC, CMake, Ninja, and the CoA Plugin SDK for this core are ready.".into()
    } else {
        let mut missing = Vec::new();
        let msvc_missing;
        if !msvc_available {
            msvc_missing = match &required_cl_version {
                Some(want) => format!("MSVC {} (Visual Studio Build Tools with the toolset this core's SDK names; installed: {})",
                    want, if toolsets.is_empty() { "none".to_string() } else {
                        toolsets.iter().map(|t| t.cl_version.as_str()).collect::<Vec<_>>().join(", ") }),
                None => "MSVC (Visual Studio Build Tools)".to_string(),
            };
            missing.push(msvc_missing.as_str());
        }
        if !cmake_available { missing.push("CMake"); }
        if !ninja_available { missing.push("Ninja"); }
        if !sdk_available { missing.push("CoA Plugin SDK for this realm's core"); }
        format!("Build toolchain incomplete. Missing: {}", missing.join(", "))
    };

    let compiler = msvc_cl_version_for_status(&toolsets, &required_cl_version);
    ToolchainStatus {
        msvc_available,
        vcvars64_path,
        msvc_toolset,
        msvc_cl_version,
        required_cl_version,
        cmake_available,
        cmake_path,
        ninja_available,
        ninja_path,
        sdk_available,
        sdk_abi_fingerprint: sdk_dir.as_deref().and_then(|d| sdk_abi_fingerprint(Path::new(d)).ok()),
        sdk_dir,
        ready,
        diagnostic_message,
        backend: backend_name().into(),
        builder_image: None,
        builder_image_present: false,
        docker_ok: false,
        compiler,
    }
}

fn msvc_cl_version_for_status(toolsets: &[MsvcToolset], required: &Option<String>) -> Option<String> {
    required.clone().or_else(|| toolsets.iter().map(|t| t.cl_version.clone()).max_by(|a, b| version_key(a).cmp(&version_key(b))))
        .map(|v| format!("MSVC-{v}"))
}

/// One installed MSVC toolset: the vcvars64.bat of its Visual Studio and the toolset directory name.
#[derive(Debug, Clone)]
struct MsvcToolset {
    vcvars64: PathBuf,
    toolset: String,
    cl_version: String,
}

/// Installation folders of every Visual Studio / Build Tools product, found with vswhere (installed
/// with any of them).
fn visual_studio_installs() -> Vec<PathBuf> {
    let mut out = Vec::new();
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let vswhere = Path::new(&pf86).join("Microsoft Visual Studio").join("Installer").join("vswhere.exe");
    if vswhere.is_file() {
        let mut cmd = Command::new(&vswhere);
        cmd.args(["-all", "-prerelease", "-products", "*", "-sort", "-property", "installationPath", "-utf8"]);
        hide_window(&mut cmd);
        if let Ok(o) = cmd.output() {
            for line in String::from_utf8_lossy(&o.stdout).lines() {
                let p = PathBuf::from(line.trim());
                if !line.trim().is_empty() && p.is_dir() && !out.contains(&p) {
                    out.push(p);
                }
            }
        }
    }
    out
}

fn hide_window(cmd: &mut Command) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    #[cfg(not(windows))]
    let _ = cmd;
}

/// Every MSVC x64 toolset under `installs`, with the version its cl.exe reports.
fn msvc_toolsets(installs: &[PathBuf]) -> Vec<MsvcToolset> {
    let mut out = Vec::new();
    for inst in installs {
        // A minimal Build Tools install (just the toolset component) has no vcvars64.bat; VsDevCmd.bat
        // is always there and takes the same -vcvars_ver.
        let Some(vcvars64) = [
            inst.join("VC").join("Auxiliary").join("Build").join("vcvars64.bat"),
            inst.join("Common7").join("Tools").join("VsDevCmd.bat"),
        ].into_iter().find(|p| p.is_file()) else { continue };
        let Ok(dirs) = fs::read_dir(inst.join("VC").join("Tools").join("MSVC")) else { continue };
        for d in dirs.flatten() {
            let cl = d.path().join("bin").join("Hostx64").join("x64").join("cl.exe");
            if let Some(cl_version) = cl.is_file().then(|| cl_exe_version(&cl)).flatten() {
                out.push(MsvcToolset { vcvars64: vcvars64.clone(), toolset: d.file_name().to_string_lossy().into_owned(), cl_version });
            }
        }
    }
    out
}

/// The version cl.exe prints in its banner (`19.44.35229`); the banner text itself is localised.
fn cl_exe_version(cl: &Path) -> Option<String> {
    let mut cmd = Command::new(cl);
    hide_window(&mut cmd);
    let o = cmd.output().ok()?;
    parse_cl_version(&String::from_utf8_lossy(&o.stderr))
}

fn parse_cl_version(banner: &str) -> Option<String> {
    banner.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|w| w.starts_with("19.") && w.split('.').count() >= 3)
        .map(|w| w.split('.').take(3).collect::<Vec<_>>().join("."))
}

/// Select an installed MSVC toolset by exact `cl_version` first, or newest patch within the same
/// `major.minor` family (e.g. `19.44.*`).
fn select_matching_toolset<'a>(toolsets: &'a [MsvcToolset], want: &str) -> Option<&'a MsvcToolset> {
    if let Some(exact) = toolsets.iter().find(|t| t.cl_version == want) {
        return Some(exact);
    }
    let mut parts = want.split('.');
    let major = parts.next()?;
    let minor = parts.next()?;
    let family_prefix = format!("{major}.{minor}.");
    let family_exact = format!("{major}.{minor}");
    toolsets
        .iter()
        .filter(|t| t.cl_version.starts_with(&family_prefix) || t.cl_version == family_exact)
        .max_by(|a, b| version_key(&a.cl_version).cmp(&version_key(&b.cl_version)))
}

/// The cl.exe version or family an SDK names via `compilerFull` or `compiler=MSVC-19.44[.35229]`.
fn sdk_cl_version(sdk_cmake_dir: &Path) -> Option<String> {
    let path = [sdk_cmake_dir.join("sdk.json"), sdk_cmake_dir.join("..").join("sdk.json")]
        .into_iter()
        .find(|p| p.is_file())?;
    let json: serde_json::Value = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if let Some(full) = json.get("compilerFull").and_then(|v| v.as_str()).filter(|s| !s.trim().is_empty()) {
        return Some(full.split('.').take(3).collect::<Vec<_>>().join("."));
    }
    let compiler = json
        .get("abiInputs")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str())
        .find_map(|i| i.strip_prefix("compiler=MSVC-"))?;
    let parts: Vec<&str> = compiler.split('.').take(3).collect();
    Some(parts.join("."))
}

fn version_key(v: &str) -> Vec<u32> {
    v.split('.').map(|p| p.parse().unwrap_or(0)).collect()
}

fn which_cmd(cmd_name: &str) -> Option<String> {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let candidate = dir.join(cmd_name);
            if candidate.is_file() {
                return Some(candidate.to_string_lossy().into_owned());
            }
        }
    }
    None
}

/// The ABI fingerprint of an SDK, from the sdk.json written next to its cmake directory.
fn sdk_abi_fingerprint(sdk_cmake_dir: &Path) -> Result<String> {
    let candidates = [sdk_cmake_dir.join("sdk.json"), sdk_cmake_dir.join("..").join("sdk.json")];
    let path = candidates.iter().find(|p| p.is_file()).ok_or_else(|| {
        Error::Invalid(format!("CoA Plugin SDK at {} has no sdk.json", sdk_cmake_dir.display()))
    })?;
    let json: serde_json::Value = serde_json::from_slice(&fs::read(path)?)
        .map_err(|e| Error::Invalid(format!("{}: {}", path.display(), e)))?;
    json.get("abiFingerprint")
        .and_then(|v| v.as_str())
        .filter(|fp| fp.len() == 64 && fp.bytes().all(|c| c.is_ascii_hexdigit()))
        .map(str::to_owned)
        .ok_or_else(|| Error::Invalid(format!("{} has no valid abiFingerprint", path.display())))
}

/// Copies `src` to `dest` only when the content differs, so an unchanged file keeps its timestamp and
/// Ninja does not rebuild it.
fn sync_file(src: &Path, dest: &Path) -> Result<()> {
    let data = fs::read(src)?;
    write_if_changed(dest, &data)
}

fn write_if_changed(path: &Path, data: &[u8]) -> Result<()> {
    if fs::read(path).map(|old| old == data).unwrap_or(false) {
        return Ok(());
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, data)?;
    Ok(())
}

/// Deletes staged sources that no longer exist upstream (renamed or removed files).
fn remove_unstaged(dir: &Path, keep: &std::collections::HashSet<PathBuf>) -> Result<()> {
    for entry in fs::read_dir(dir)?.flatten() {
        let path = entry.path();
        if path.is_dir() {
            remove_unstaged(&path, keep)?;
        } else if !keep.contains(&path) {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// The plugin id an analyzer-generated adapter declares.
/// `adapter_source` with the id in its COA_PLUGIN_DEFINE replaced by `plugin_id`.
fn with_plugin_id(adapter_source: &str, plugin_id: &str) -> String {
    match adapter_plugin_id(adapter_source) {
        Some(old) => adapter_source.replacen(&format!("COA_PLUGIN_DEFINE(\"{old}\""), &format!("COA_PLUGIN_DEFINE(\"{plugin_id}\""), 1),
        None => adapter_source.to_string(),
    }
}

/// The master loader of a module whose sources declare several (mod-ah-bot-plus keeps the old name's loader
/// beside its own; both register the same scripts).
fn known_loader(module_id: &str) -> Option<&'static str> {
    (module_id == "ah-bot").then_some("Addmod_ah_bot_plusScripts")
}

/// What a module's own CMake file sets and the controlled recipe has to repeat.
#[derive(Default)]
struct ModuleExtras {
    defines: &'static [&'static str],
    /// Folders of the module that its `#include`s start from.
    include_dirs: &'static [&'static str],
    openssl: bool,
}

fn module_extras(module_id: &str) -> ModuleExtras {
    match module_id {
        // mod-pbc.cmake: the CoA core API, the bundled JSON and HTTP libraries, and HTTPS to the model endpoints.
        "mod-pbc" => ModuleExtras {
            defines: &["PBC_COA_CORE", "CPPHTTPLIB_OPENSSL_SUPPORT"],
            include_dirs: &["deps"],
            openssl: true,
        },
        _ => ModuleExtras::default(),
    }
}

impl ModuleExtras {
    fn cmake(&self, target: &str) -> String {
        let mut out = String::new();
        if !self.defines.is_empty() {
            out += &format!("target_compile_definitions({target} PRIVATE {})\n", self.defines.join(" "));
        }
        if self.openssl {
            // Windows: the SDK carries the import libraries of the OpenSSL the server runs with. Linux: the build
            // image has the same package the server image has.
            out += &format!(
                "if(TARGET CoA::OpenSSL)\n  target_link_libraries({target} PRIVATE CoA::OpenSSL)\nelse()\n  find_package(OpenSSL REQUIRED)\n  target_link_libraries({target} PRIVATE OpenSSL::SSL OpenSSL::Crypto)\nendif()\nif(WIN32)\n  target_link_libraries({target} PRIVATE ws2_32 crypt32)\nendif()\n"
            );
        }
        out
    }
}

fn adapter_plugin_id(adapter_source: &str) -> Option<String> {
    let marker = "COA_PLUGIN_DEFINE(\"";
    let start = adapter_source.find(marker)? + marker.len();
    let end = adapter_source[start..].find('"')?;
    Some(adapter_source[start..start + end].to_string())
}

/// Adapter for modules whose shutdown work runs in hooks, and for bundles. A faulted plugin's hooks are
/// suppressed but its lifecycle phases still run, so the bot modules save and log out their bots in
/// onStopping as well (running it twice is harmless: the second pass finds no bot in the world).
/// SQUID's world-thread queue is cleared in onDrainBeforeDbClose: its static destructor otherwise logs
/// through the core's already destroyed Log at process exit (0xC0000005).
fn lifecycle_adapter(module_id: &str, plugin_id: &str, loader: &str, bundled_loaders: &[String]) -> Option<String> {
    let (includes, stopping, drain): (&[&str], &str, &str) = match module_id {
        "companions" => (&["BotMgr.h"], "if (BotMgr::BotsEnabled())\n            sBotMgr->LogoutAllBots();", ""),
        "playerbots" => (
            &["RandomPlayerbotMgr.h", "PlayerbotWorldThreadProcessor.h", "PlayerbotCommandServer.h"],
            "sRandomPlayerbotMgr.LogoutAllBots();",
            "PlayerbotWorldThreadProcessor::instance().ClearQueue();\n        PlayerbotCommandServer::instance().Stop();",
        ),
        _ if !bundled_loaders.is_empty() || known_loader(module_id) == Some(loader) => (&[], "", ""),
        _ => return None,
    };
    let loaders: Vec<&str> = std::iter::once(loader).chain(bundled_loaders.iter().map(String::as_str)).collect();
    let mut out = String::from("#include \"CoaPluginApi.h\"\n");
    for h in includes {
        out += &format!("#include \"{}\"\n", h);
    }
    out += "\n";
    for l in &loaders {
        out += &format!("void {}();\n", l);
    }
    out += "\nnamespace\n{\n    bool Register()\n    {\n";
    for l in &loaders {
        out += &format!("        {}();\n", l);
    }
    out += "        return true;\n    }\n\n    bool Startup()\n    {\n        return true;\n    }\n\n";
    out += &format!("    void Stopping()\n    {{\n        {}\n    }}\n\n", stopping);
    out += &format!("    bool Drain()\n    {{\n        {}\n        return true;\n    }}\n\n", drain);
    out += "    void Finalize()\n    {\n    }\n}\n\n";
    out += &format!("COA_PLUGIN_DEFINE(\"{}\", \"ext\", Register, Startup, Stopping, Drain, Finalize)\n", plugin_id);
    Some(out)
}

/// Computes SHA-256 of file bytes.
fn sha256_of_file(path: &Path) -> Result<String> {
    let bytes = fs::read(path)?;
    let mut hasher = Sha256::new();
    hasher.update(&bytes);
    Ok(format!("{:x}", hasher.finalize()))
}

/// Directories of a module repository that are never compiled into its plugin.
pub(crate) fn is_unbuilt_dir(name: &str) -> bool {
    matches!(name.to_ascii_lowercase().as_str(),
        "tests" | "test" | "stubs" | "stub" | "pilot" | "tools" | "build" | ".git" | ".github" | "cmake")
}

/// Recursively collects all files with specified extension, skipping non-module directories.
fn collect_files_with_ext(dir: &Path, ext: &str) -> Vec<PathBuf> {
    let mut results = Vec::new();
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if is_unbuilt_dir(name) {
                    continue;
                }
                results.extend(collect_files_with_ext(&path, ext));
            } else if let Some(e) = path.extension() {
                if e.to_string_lossy().eq_ignore_ascii_case(ext) {
                    results.push(path);
                }
            }
        }
    }
    results
}

const HEADER_EXTS: &[&str] = &["h", "hpp", "hxx", "inc", "inl", "ipp", "tpp"];

fn clean_cmake_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
    stripped.replace('\\', "/")
}

fn collect_header_files(dir: &Path) -> Vec<PathBuf> {
    HEADER_EXTS
        .iter()
        .flat_map(|ext| collect_files_with_ext(dir, ext))
        .collect()
}

fn push_staged_include_dirs(
    tree: &Path,
    dest_root: &Path,
    headers: &[PathBuf],
    include_dirs: &mut Vec<String>,
) {
    let mut push_unique = |p: &Path| {
        let d = clean_cmake_path(p);
        if !include_dirs.contains(&d) {
            include_dirs.push(d);
        }
    };
    push_unique(dest_root);
    for h in headers {
        if let Some(parent) = h.parent() {
            if let Ok(rel) = parent.strip_prefix(tree) {
                push_unique(&dest_root.join(rel));
            } else {
                push_unique(parent);
            }
        }
    }
}

/// Sanitizes module identifier for CMake targets and filenames.
pub fn sanitize_module_name(name: &str) -> String {
    name.replace('-', "_")
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect()
}

/// Decodes compiler / linker stdout/stderr bytes, ensuring valid UTF-8 without mojibake.
pub fn decode_msvc_output(bytes: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(bytes) {
        return s.to_string();
    }
    let mut out = String::with_capacity(bytes.len());
    for &b in bytes {
        if b < 0x80 {
            out.push(b as char);
        } else if (0x80..=0xAF).contains(&b) {
            // CP866: А..п
            if let Some(c) = char::from_u32(0x0410 + (b - 0x80) as u32) {
                out.push(c);
            } else {
                out.push('?');
            }
        } else if (0xE0..=0xEF).contains(&b) {
            // CP866: р..я
            if let Some(c) = char::from_u32(0x0440 + (b - 0xE0) as u32) {
                out.push(c);
            } else {
                out.push('?');
            }
        } else if b == 0xF0 {
            out.push('Ё');
        } else if b == 0xF1 {
            out.push('ё');
        } else if (0xC0..=0xFF).contains(&b) {
            // CP1251: А..я
            if let Some(c) = char::from_u32(0x0410 + (b - 0xC0) as u32) {
                out.push(c);
            } else {
                out.push('?');
            }
        } else {
            out.push('?');
        }
    }
    out
}

/// Resolves a canonical module identity, readable display name, and optional commit SHA.
pub fn resolve_module_identity(source_dir: &Path) -> (String, String, Option<String>) {
    let raw_name = source_dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "custom_module".into());

    let (canonical_raw, commit_sha) = if raw_name.len() == 40 && raw_name.chars().all(|c| c.is_ascii_hexdigit()) {
        let repo_dir = source_dir.parent();
        let repo_name = repo_dir
            .and_then(|p| p.file_name())
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| raw_name.clone());
        (repo_name, Some(raw_name))
    } else {
        (raw_name, None)
    };

    let raw_id = canonical_raw.trim_start_matches("mod-").replace('_', "-");

    let (module_id, display_name) = match raw_id.as_str() {
        "coa-content-scaling" | "content-scaling" | "scaling" => {
            ("content-scaling".to_string(), "Content Scaling".to_string())
        }
        "coa-playerbots" | "companions" => {
            ("companions".to_string(), "CoA Companions".to_string())
        }
        "squid-playerbots" | "playerbots" | "squid" => {
            ("playerbots".to_string(), "SQUID's Playerbots".to_string())
        }
        "dungeon-clear" | "mod-dungeon-clear" => {
            ("dungeon-clear".to_string(), "Dungeon Clear".to_string())
        }
        "npc-buffer" => ("npc-buffer".to_string(), "NPC Buffer".to_string()),
        "ah-bot" => ("ah-bot".to_string(), "Auction House Bot".to_string()),
        "guildhouse" => ("guildhouse".to_string(), "Guildhouse".to_string()),
        "congrats-on-level" => ("congrats-on-level".to_string(), "Congrats on Level".to_string()),
        "ah-bot-plus" => ("ah-bot".to_string(), "Auction House Bot".to_string()),
        "pbc" | "playerbots-characters" => ("mod-pbc".to_string(), "Playerbot Characters".to_string()),
        "npc-enchanter" => ("npc-enchanter".to_string(), "NPC Enchanter".to_string()),
        "reward-played-time" => ("reward-played-time".to_string(), "Reward Played Time".to_string()),
        "transmog" => ("transmog".to_string(), "Transmog".to_string()),
        "solocraft" => ("solocraft".to_string(), "Solocraft".to_string()),
        "autobalance" => ("autobalance".to_string(), "AutoBalance".to_string()),
        "individual-progression" => ("individual-progression".to_string(), "Individual Progression".to_string()),
        "ale" => ("ale".to_string(), "AzerothCore Lua Engine (ALE)".to_string()),
        "custom-races" => ("custom-races".to_string(), "Custom Races".to_string()),
        "TimeIsTime" | "timeistime" | "time-is-time" => ("time-is-time".to_string(), "TimeIsTime".to_string()),
        other => {
            let pretty = other.split('-')
                .map(|word| {
                    let mut chars = word.chars();
                    match chars.next() {
                        None => String::new(),
                        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                    }
                })
                .collect::<Vec<_>>()
                .join(" ");
            (other.to_string(), pretty)
        }
    };

    (module_id, display_name, commit_sha)
}

/// Parses MSVC compiler and linker error messages from stdout/stderr.
/// Ninja records headers relative to the build directory and stats `<build dir>\<relative path>` with the
/// classic Win32 API, which fails past 260 characters unless long paths are enabled. A header it cannot
/// stat counts as changed, so every build silently becomes a full rebuild. Refuse such a layout up front.
const NINJA_PATH_LIMIT: usize = 250;

fn check_dependency_path_lengths(build_dir: &Path, sdk_cmake_dir: &Path) -> Result<()> {
    let sdk_root = sdk_cmake_dir.parent().unwrap_or(sdk_cmake_dir);
    let include = sdk_root.join("include");
    let longest = longest_relative_file(&include);
    let Some(longest) = longest else { return Ok(()) };
    let header = include.join(&longest);
    let worst = ninja_stat_path_len(build_dir, &header);
    if worst > NINJA_PATH_LIMIT {
        return Err(Error::Invalid(format!(
            "[BUILD_PATH_TOO_LONG] Header paths would reach {} characters ({}), over the Windows limit Ninja can handle ({}). Move the server to a shorter folder (for example C:/CoA) or enable Windows long paths.",
            worst, header.display(), NINJA_PATH_LIMIT
        )));
    }
    Ok(())
}

/// The longest file path below `root`, relative to it.
fn longest_relative_file(root: &Path) -> Option<PathBuf> {
    let mut best: Option<PathBuf> = None;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else { continue };
        for e in entries.flatten() {
            let path = e.path();
            if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                stack.push(path);
            } else if let Ok(rel) = path.strip_prefix(root) {
                if best.as_ref().map_or(true, |b| rel.as_os_str().len() > b.as_os_str().len()) {
                    best = Some(rel.to_path_buf());
                }
            }
        }
    }
    best
}

/// Length of `<build dir>\<path of target relative to build dir>`, as Ninja forms it.
fn ninja_stat_path_len(build_dir: &Path, target: &Path) -> usize {
    let norm = |p: &Path| -> Vec<String> {
        p.components().map(|c| c.as_os_str().to_string_lossy().to_lowercase()).collect()
    };
    let (b, t) = (norm(build_dir), norm(target));
    let common = b.iter().zip(t.iter()).take_while(|(x, y)| x == y).count();
    if common == 0 {
        return target.as_os_str().len(); // another drive: Ninja keeps the absolute path
    }
    let ups = b.len() - common;
    let rest: usize = target.components().skip(common).map(|c| c.as_os_str().len() + 1).sum();
    build_dir.as_os_str().len() + 1 + ups * 3 + rest.saturating_sub(1)
}

/// Parallel compile jobs based on hardware limits and the active CPU profile.
fn build_jobs(profile: BuildCpuProfile) -> u32 {
    let hw = crate::population::hardware();
    let by_ram = ((hw.free_ram_gb / 2.5).floor() as u32).clamp(1, 16);
    match profile {
        BuildCpuProfile::Background => (hw.cores / 2).clamp(1, 4).min(by_ram),
        BuildCpuProfile::Balanced => hw.cores.saturating_sub(1).clamp(1, 12).min(by_ram),
        BuildCpuProfile::Max => hw.cores.min(by_ram).clamp(1, 16),
    }
}

fn parse_ninja_progress(line: &str) -> Option<(u32, u32, Option<String>)> {
    let trimmed = line.trim_start();
    let rest = trimmed.strip_prefix('[')?;
    let end = rest.find(']')?;
    let header = &rest[..end];
    let (done_s, total_s) = header.split_once('/')?;
    let done: u32 = done_s.trim().parse().ok()?;
    let total: u32 = total_s.trim().parse().ok()?;
    if total == 0 || done > total {
        return None;
    }
    let after = rest[end + 1..].trim();
    let current_file = after.split_whitespace().last().map(|s| s.to_string());
    Some((done, total, current_file))
}

/// A failure without a recognised MSVC diagnostic (out of memory, a crashed tool, a CMake error): the
/// step that failed and the end of the log, so the user never sees an empty error list.
fn unparsed_failure(exit_code: i32, logs: &[String], log_path: &Path) -> BuildErrorDiagnostic {
    let step = match exit_code {
        101 => "Visual Studio environment (vcvars64) could not be loaded",
        102 => "CMake configuration failed",
        103 => "Compilation or linking failed",
        125 => "Docker could not run the module build image",
        _ => "Build runner failed",
    };
    let tail: Vec<&str> = logs.iter().map(String::as_str)
        .filter(|l| !l.contains("Note: including file") && !l.trim().is_empty())
        .rev().take(30).collect::<Vec<_>>().into_iter().rev().collect();
    BuildErrorDiagnostic {
        file: log_path.to_string_lossy().into_owned(),
        line: 0,
        error_code: format!("BUILD_EXIT_{}", exit_code),
        message: format!("{} (exit code {}). Last output:
{}", step, exit_code, tail.join("
")),
        explanation: None,
        resolution: Some(format!("Full log: {}", log_path.display())),
    }
}

fn parse_msvc_errors(logs: &[String]) -> Vec<BuildErrorDiagnostic> {
    let mut diagnostics = Vec::new();
    for line in logs {
        // MSVC C-error: filename(line,col): [fatal] error Cxxxx: message
        if line.contains(": error C") || line.contains(": fatal error C") {
            let (left, right) = if let Some(idx) = line.find(": fatal error ") {
                (line[..idx].trim(), line[idx + 14..].trim())
            } else if let Some(idx) = line.find(": error ") {
                (line[..idx].trim(), line[idx + 8..].trim())
            } else {
                ("", line.trim())
            };

            if !right.is_empty() {
                let (file, line_num) = if let Some(idx) = left.rfind('(') {
                    let f = left[..idx].trim().to_string();
                    let rest = &left[idx + 1..];
                    let l = rest.split([',', ')']).next().unwrap_or("0").parse::<u32>().unwrap_or(0);
                    (f, l)
                } else {
                    (left.to_string(), 0)
                };

                let error_code = right.split(':').next().unwrap_or("").trim().to_string();
                let msg = right.split(':').skip(1).collect::<Vec<&str>>().join(":").trim().to_string();
                let clean_msg = if msg.is_empty() { right.to_string() } else { msg };

                diagnostics.push(BuildErrorDiagnostic {
                    file,
                    line: line_num,
                    error_code,
                    message: clean_msg,
                    explanation: None,
                    resolution: None,
                });
            }
        } else if line.contains("error LNK") {
            let code = if line.contains("LNK2019") {
                "LNK2019"
            } else if line.contains("LNK2001") {
                "LNK2001"
            } else if line.contains("LNK1120") {
                "LNK1120"
            } else {
                "LINKER_ERROR"
            };

            let (file, msg) = if let Some(idx) = line.find(" : error ") {
                (line[..idx].trim().to_string(), line[idx + 9..].trim().to_string())
            } else {
                ("linker".to_string(), line.trim().to_string())
            };

            let (explanation, resolution) = if msg.contains("Player::~Player") || msg.contains("??1Player@@") {
                (
                    Some("Модуль вызывает деструктор Player::~Player() на объекте игрока.".to_string()),
                    Some("Обновите Core/SDK до актуальной версии с нужными экспортами.".to_string()),
                )
            } else if msg.contains("OnAuctionSuccessful") || msg.contains("GetAuctionHouseEntryFromHouse") {
                (
                    Some("Модуль использует API аукциона (AuctionHouse), отсутствующее в старых версиях SDK.".to_string()),
                    Some("Обновите Core/SDK до актуальной версии.".to_string()),
                )
            } else if msg.contains("GameObject") || msg.contains("Creature") || msg.contains("SaveToDB") || msg.contains("DeleteFromDB") || msg.contains("AddObjectToRemoveList") || msg.contains("GetPhaseByAuras") {
                (
                    Some("Модуль напрямую создает, удаляет или сохраняет в БД объекты GameObject/Creature (Tier 3: Core-Integrated). Прямое управление памятью ядра не поддерживается динамическими DLL.".to_string()),
                    Some("Требуется сборка в составе ядра (in-tree core build) или реализация Host GameObjectServices.".to_string()),
                )
            } else {
                (None, None)
            };

            diagnostics.push(BuildErrorDiagnostic {
                file,
                line: 0,
                error_code: code.to_string(),
                message: msg,
                explanation,
                resolution,
            });
        }
    }
    diagnostics
}

/// Performs a controlled, deterministic compilation of an AzerothCore module.
pub fn build_module_from_source(
    module_source_dir: &Path,
    realm_root: &Path,
    custom_staging_dir: Option<&Path>,
    progress_callback: Option<Box<dyn Fn(BuildProgressEvent) + Send>>,
) -> Result<BuildResult> {
    build_module_with_bundle(module_source_dir, &[], realm_root, custom_staging_dir, progress_callback)
}

/// The sources a plugin was last built from, kept per realm so the manager can rebuild it on its own
/// after a core update.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BuildRecipe {
    pub schema: u32,
    pub source_dir: PathBuf,
    #[serde(default)]
    pub bundled: Vec<PathBuf>,
    #[serde(default)]
    pub source_commit: Option<String>,
}

fn build_recipe_path(realm_root: &Path, module_id: &str) -> PathBuf {
    crate::plugins::meta_dir(realm_root).join("build-recipes").join(format!("{module_id}.json"))
}

fn write_build_recipe(realm_root: &Path, module_id: &str, recipe: &BuildRecipe) -> Result<()> {
    let path = build_recipe_path(realm_root, module_id);
    fs::create_dir_all(path.parent().unwrap())?;
    crate::fsx::atomic_write(&path, serde_json::to_string_pretty(recipe)?.as_bytes())?;
    Ok(())
}

pub fn read_build_recipe(realm_root: &Path, module_id: &str) -> Option<BuildRecipe> {
    serde_json::from_slice(&fs::read(build_recipe_path(realm_root, module_id)).ok()?).ok()
}

pub fn record_prebuilt_commit(realm_root: &Path, module_id: &str, source_commit: Option<String>) -> Result<()> {
    let Some(commit) = source_commit.filter(|s| !s.trim().is_empty()) else {
        return Ok(());
    };
    let mut recipe = read_build_recipe(realm_root, module_id).unwrap_or_else(|| BuildRecipe {
        schema: 1,
        source_dir: PathBuf::new(),
        bundled: Vec::new(),
        source_commit: None,
    });
    recipe.source_commit = Some(commit);
    write_build_recipe(realm_root, module_id, &recipe)
}

/// Builds `module_source_dir` into one plugin DLL, together with `bundled` source trees that must live
/// in the same image (a module that derives from another module's C++ classes, such as Dungeon Clear
/// on SQUID). Each bundled tree's loader is called from the plugin's registration.
///
/// The staging and build directories persist between builds (per realm and module): sources are
/// synchronised file by file, unchanged files keep their timestamps, and Ninja recompiles only what
/// changed. Updating a bundled module therefore recompiles only its files and relinks the DLL.
pub fn build_module_with_bundle(
    module_source_dir: &Path,
    bundled: &[PathBuf],
    realm_root: &Path,
    custom_staging_dir: Option<&Path>,
    progress_callback: Option<Box<dyn Fn(BuildProgressEvent) + Send>>,
) -> Result<BuildResult> {
    let _lock = BUILD_LOCK.try_lock().map_err(|_| {
        Error::Invalid("Another module compilation is already in progress. Concurrent builds are restricted.".into())
    })?;
    ACTIVE_BUILD_CANCEL.store(false, Ordering::SeqCst);

    let start_time = Instant::now();
    let mut all_logs = Vec::new();
    let cb_slot = std::sync::Arc::new(Mutex::new(progress_callback));

    let emit_progress_detail = |step: &str,
                                pct: u32,
                                msg: &str,
                                log: Option<&str>,
                                compiled_files: Option<u32>,
                                total_files: Option<u32>,
                                current_file: Option<String>| {
        if let Ok(guard) = cb_slot.lock() {
            if let Some(cb) = guard.as_ref() {
                cb(BuildProgressEvent {
                    step: step.to_string(),
                    progress_pct: pct,
                    message: msg.to_string(),
                    log_line: log.map(|s| s.to_string()),
                    compiled_files,
                    total_files,
                    current_file,
                });
            }
        }
    };
    let emit_progress = |step: &str, pct: u32, msg: &str, log: Option<&str>| {
        emit_progress_detail(step, pct, msg, log, None, None, None);
    };

    let (module_id, display_name, source_commit) = resolve_module_identity(module_source_dir);
    if let Some(reason) = crate::catalogue::is_blocked_repo(&module_id) {
        return Err(Error::Invalid(format!("[MODULE_BLOCKED] Module '{}' is blocked by CoA project policy: {}", module_id, reason)));
    }
    let raw_module_name = module_source_dir.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| module_id.clone());

    // Fast path: SQL-only / config-only modules (zero .cpp sources) do not require MSVC or a DLL build.
    if bundled.is_empty() && collect_files_with_ext(module_source_dir, "cpp").is_empty() {
        let sql_found = collect_files_with_ext(module_source_dir, "sql");
        let dist_found: Vec<PathBuf> = collect_files_with_ext(module_source_dir, "dist")
            .into_iter()
            .filter(|c| {
                c.file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| crate::plugins::is_deployable_config(&module_id, n))
            })
            .collect();
        if sql_found.is_empty() && dist_found.is_empty() {
            return Err(Error::Invalid(format!(
                "No C++ (.cpp), SQL (.sql), or config (.dist) files found in '{}'",
                module_source_dir.display()
            )));
        }

        emit_progress("PACKAGING", 75, "Packaging SQL-only module into CSM Plugin Store...", None);
        let version = "1.0.0";
        let store_dir = realm_root.join(".manager").join("plugin-store").join(&module_id).join(version);
        fs::create_dir_all(&store_dir)?;
        let mut packaged_confs = Vec::new();
        let mut pkg_hasher = Sha256::new();
        for c in dist_found {
            let c_name = c.file_name().unwrap().to_string_lossy().into_owned();
            let bytes = fs::read(&c)?;
            pkg_hasher.update(c_name.as_bytes());
            pkg_hasher.update(&bytes);
            write_if_changed(&store_dir.join(&c_name), &bytes)?;
            packaged_confs.push(c_name);
        }
        let (packaged_sqls, sql_manifest) = package_sql_tree(&[module_source_dir], &store_dir)?;
        for entry in &sql_manifest {
            pkg_hasher.update(entry.rel_path.as_bytes());
            pkg_hasher.update(entry.sha256.as_bytes());
        }
        let pkg_sha256 = hex::encode(pkg_hasher.finalize());
        let manifest_content = serde_json::json!({
            "schema_version": "1",
            "id": module_id,
            "name": display_name,
            "version": version,
            "source_commit": source_commit,
            "sql_only": true,
            "sha256": pkg_sha256,
            "built_at_iso": chrono::Utc::now().to_rfc3339(),
            "configs": packaged_confs,
            "sql_files": packaged_sqls,
            "sql_manifest": sql_manifest,
        });
        write_if_changed(&store_dir.join("plugin.json"), serde_json::to_string_pretty(&manifest_content)?.as_bytes())?;
        let duration = start_time.elapsed().as_secs_f64();
        emit_progress("SUCCESS", 100, "SQL-only module packaged successfully.", None);
        return Ok(BuildResult {
            success: true,
            module_id,
            module_name: raw_module_name,
            display_name,
            version: version.into(),
            source_commit,
            package_path: Some(store_dir.to_string_lossy().into_owned()),
            dll_path: None,
            dll_sha256: Some(pkg_sha256),
            abi_fingerprint: None,
            duration_seconds: duration,
            errors: Vec::new(),
            log_output: vec!["Packaged as SQL-only module (no C++ compilation required).".into()],
            verification_status: None,
        });
    }

    emit_progress("PREPARING", 5, "Checking toolchain and build environment...", None);
    let toolchain = detect_toolchain_for(Some(realm_root));
    if !toolchain.ready {
        return Err(Error::Invalid(format!("[TOOLCHAIN_ERROR] {}", toolchain.diagnostic_message)));
    }
    // A plugin loads only on a host with the fingerprint it was built with: refuse to build one this
    // realm would reject (possible only with a COA_PLUGIN_SDK_DIR override).
    if let Some(host_fp) = crate::provenance::realm_host_fingerprint(realm_root) {
        if toolchain.sdk_abi_fingerprint.as_deref() != Some(host_fp.as_str()) {
            return Err(Error::Invalid(format!(
                "[SDK_HOST_MISMATCH] The SDK is for ABI {}, this realm's core is {}.",
                toolchain.sdk_abi_fingerprint.as_deref().unwrap_or("unknown"), host_fp
            )));
        }
    }

    let msvc = cfg!(windows);
    let vcvars64 = toolchain.vcvars64_path.clone().unwrap_or_default();
    let dev_cmd = Path::new(&vcvars64).file_name().is_some_and(|n| n.eq_ignore_ascii_case("VsDevCmd.bat"));
    let mut vcvars_ver = if dev_cmd { " -arch=amd64 -host_arch=amd64 -no_logo".to_string() } else { String::new() };
    if let Some(t) = toolchain.msvc_toolset.as_deref() {
        vcvars_ver.push_str(&format!(" -vcvars_ver={}", t));
    }
    let cmake = toolchain.cmake_path.clone().unwrap_or_default();
    let ninja = toolchain.ninja_path.clone().unwrap_or_default();
    let sdk_dir = toolchain.sdk_dir.clone().unwrap();

    let safe_target_name = format!("mod_{}", sanitize_module_name(&module_id));

    emit_progress("ANALYZING", 15, "Analyzing module architecture and entrypoint...", None);

    // 1. Generate Adapter
    let adapter_res = generate_adapter(module_source_dir)?;
    let (canonical_loader, adapter_source) = match adapter_res {
        AdapterGenerationResult::Success { canonical_loader, adapter_source, .. } => {
            (canonical_loader, adapter_source)
        }
        AdapterGenerationResult::ManualAdapterRequired { candidate_loaders, .. }
            if known_loader(&module_id).is_some_and(|l| candidate_loaders.iter().any(|c| c == l)) =>
        {
            (known_loader(&module_id).unwrap().to_string(), String::new())
        }
        AdapterGenerationResult::ManualAdapterRequired { reason, candidate_loaders } => {
            return Err(Error::Invalid(format!(
                "[MANUAL_ADAPTER_REQUIRED] {}: candidates [{}]",
                reason, candidate_loaders.join(", ")
            )));
        }
        AdapterGenerationResult::NoLoaderFound => {
            return Err(Error::Invalid(
                "[NO_LOADER_FOUND] Module does not declare a valid Add*Scripts entrypoint loader.".into()
            ));
        }
    };

    emit_progress("CONFIGURING", 30, "Generating controlled CMake recipe and staging sources...", None);

    // Every other loader the plugin must call: one per bundled source tree.
    let mut bundled_loaders = Vec::new();
    for tree in bundled {
        match generate_adapter(tree)? {
            AdapterGenerationResult::Success { canonical_loader, .. } => bundled_loaders.push(canonical_loader),
            _ => {
                return Err(Error::Invalid(format!(
                    "[NO_LOADER_FOUND] Bundled sources at '{}' have no single Add*Scripts loader.",
                    tree.display()
                )))
            }
        }
    }
    // The id inside the DLL is the one the registry and the plugin lock use: the core refuses a plugin
    // whose .coapl id differs from its lock entry.
    let plugin_id = module_id.clone();
    let adapter_source = lifecycle_adapter(&module_id, &plugin_id, &canonical_loader, &bundled_loaders)
        .unwrap_or_else(|| with_plugin_id(&adapter_source, &plugin_id));

    // 2. Prepare the persistent staging directory
    // The Manager's own builds use the module's build cache (unpacked for the build, packed again afterwards);
    // a caller-chosen folder is used as it is.
    let staging_dir = match custom_staging_dir {
        Some(p) => PathBuf::from(p),
        None => crate::build_cache::prepare(realm_root, &module_id, &sdk_abi_fingerprint(Path::new(&sdk_dir))?)?,
    };
    struct PackAfter<'a>(Option<(&'a Path, String)>);
    impl Drop for PackAfter<'_> {
        fn drop(&mut self) {
            if let Some((root, id)) = self.0.take() {
                crate::build_cache::finish(root, &id);
            }
        }
    }
    let _pack_after = PackAfter(custom_staging_dir.is_none().then(|| (realm_root, module_id.clone())));
    let log_path = match custom_staging_dir {
        Some(_) => staging_dir.join("build.log"),
        None => crate::build_cache::root(realm_root).join(format!("{module_id}.log")),
    };
    fs::create_dir_all(&staging_dir)?;
    let staging_src = staging_dir.join("src");
    fs::create_dir_all(&staging_src)?;
    let build_output_dir = staging_dir.join("build");
    fs::create_dir_all(&build_output_dir)?;

    // Helper to strip verbatim extended path prefix (\\?\) so CMake and MSVC can parse include dirs
    let clean_path = |p: &Path| -> String {
        let s = p.to_string_lossy();
        let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
        stripped.replace('\\', "/")
    };

    let adapter_path = staging_src.join("adapter.cpp");
    write_if_changed(&adapter_path, adapter_source.as_bytes())?;
    let mut staged: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    staged.insert(adapter_path.clone());

    let mut staged_cpp_paths = vec![clean_cmake_path(&adapter_path)];
    let mut include_dirs = vec![clean_cmake_path(&staging_src)];
    let extras = module_extras(&module_id);
    include_dirs.extend(extras.include_dirs.iter().map(|d| clean_cmake_path(&staging_src.join(d))));

    // Primary tree at the staging root, each bundled tree under bundle/<n>/. Every source is built as
    // it is: a symbol a module needs from the core must be exported by worldserver.exe, never
    // re-implemented (or stubbed) inside the plugin.
    let mut trees: Vec<(PathBuf, PathBuf)> = vec![(module_source_dir.to_path_buf(), staging_src.clone())];
    for (n, root) in bundled.iter().enumerate() {
        // A bundled repository is built from its src/ (its tests and tools stay out).
        let tree = if root.join("src").is_dir() { root.join("src") } else { root.clone() };
        trees.push((tree, staging_src.join("bundle").join(n.to_string())));
    }
    // A bundled tree inside the primary one (Content Scaling keeps its packs in content-packs/) is
    // compiled once, as the bundle: compiling it with the primary tree too defines its symbols twice.
    let bundled_roots: Vec<PathBuf> = bundled.iter().map(|b| b.canonicalize().unwrap_or_else(|_| b.clone())).collect();
    let in_bundle = |f: &Path| {
        let f = f.canonicalize().unwrap_or_else(|_| f.to_path_buf());
        bundled_roots.iter().any(|b| f.starts_with(b))
    };
    let mut source_count = 0;
    for (n, (tree, dest_root)) in trees.iter().enumerate() {
        let cpps: Vec<PathBuf> = collect_files_with_ext(tree, "cpp").into_iter()
            .filter(|f| n > 0 || !in_bundle(f)).collect();
        if cpps.is_empty() {
            return Err(Error::Invalid(format!("No C++ (.cpp) source files found in '{}'", tree.display())));
        }
        source_count += cpps.len();
        let headers = collect_header_files(tree);
        for file in cpps.iter().chain(headers.iter()) {
            let rel = file.strip_prefix(tree).unwrap_or_else(|_| Path::new(file.file_name().unwrap()));
            let dest = dest_root.join(rel);
            let rel_str = clean_path(rel);
            let applied_shim = if let Ok(text) = fs::read_to_string(file) {
                let (patched, notes) = crate::compat_shim::apply_staging_compat_shims(&text, &rel_str);
                if !notes.is_empty() {
                    for note in notes {
                        all_logs.push(format!("[COMPAT_SHIM] {note}"));
                    }
                    write_if_changed(&dest, patched.as_bytes())?;
                    true
                } else {
                    false
                }
            } else {
                false
            };
            if !applied_shim {
                sync_file(file, &dest)?;
            }
            staged.insert(dest.clone());
            if file.extension().map(|e| e.eq_ignore_ascii_case("cpp")).unwrap_or(false) {
                staged_cpp_paths.push(clean_cmake_path(&dest));
            }
        }
        push_staged_include_dirs(tree, dest_root, &headers, &mut include_dirs);
    }
    remove_unstaged(&staging_src, &staged)?;
    if msvc {
        check_dependency_path_lengths(&build_output_dir, Path::new(&sdk_dir))?;
    }
    emit_progress("CONFIGURING", 35, &format!(
        "Staged {} source files ({} tree(s)); unchanged files are not recompiled.", source_count, trees.len()), None);

    // 3. Write controlled CMakeLists.txt (eliminating D9025 /Zi vs /Z7 conflict)
    let sources_block = staged_cpp_paths.iter().map(|s| format!("  \"{}\"", s)).collect::<Vec<_>>().join("\n");
    let includes_block = include_dirs.iter().map(|s| format!("  \"{}\"", s)).collect::<Vec<_>>().join("\n");
    let cmake_sdk_path = clean_path(Path::new(&sdk_dir));
    let has_compat_shim_header = Path::new(&sdk_dir).join("include/tp/coa_plugin_compat.h").is_file()
        || Path::new(&sdk_dir).join("../include/tp/coa_plugin_compat.h").is_file();
    let compat_opts = if has_compat_shim_header {
        if msvc {
            " /DCOA_PLUGIN_COMPAT_SHIMS /FIcoa_plugin_compat.h"
        } else {
            " -DCOA_PLUGIN_COMPAT_SHIMS -include coa_plugin_compat.h"
        }
    } else {
        ""
    };
    let adapter_clean = clean_path(&adapter_path);
    let pch_block = if staged_cpp_paths.len() >= 7 {
        let mut c_props = format!(
            "set_source_files_properties(\"{}\" PROPERTIES SKIP_PRECOMPILE_HEADERS ON)\n",
            adapter_clean
        );
        for src_p in &staged_cpp_paths {
            if src_p.to_ascii_lowercase().ends_with(".c") {
                c_props.push_str(&format!(
                    "set_source_files_properties(\"{}\" PROPERTIES SKIP_PRECOMPILE_HEADERS ON)\n",
                    src_p
                ));
            }
        }
        format!(
            "target_precompile_headers({safe_target_name} PRIVATE <Define.h> <vector> <string> <memory> <unordered_map>)\n{c_props}"
        )
    } else {
        String::new()
    };

    let controlled_cmake = format!(r#"cmake_minimum_required(VERSION 3.22)
project(coa_plugin_{safe_target_name} LANGUAGES CXX)
set(CMAKE_CXX_STANDARD 20)
set(CMAKE_NINJA_FORCE_RESPONSE_FILE ON)

string(REPLACE "/Zi" "" CMAKE_CXX_FLAGS_RELWITHDEBINFO "${{CMAKE_CXX_FLAGS_RELWITHDEBINFO}}")
string(REPLACE "-Zi" "" CMAKE_CXX_FLAGS_RELWITHDEBINFO "${{CMAKE_CXX_FLAGS_RELWITHDEBINFO}}")

find_package(CoAPluginSDK REQUIRED CONFIG PATHS "{cmake_sdk_path}")

coa_add_plugin({safe_target_name}
{sources_block}
)
target_include_directories({safe_target_name} AFTER PRIVATE
{includes_block}
)
if(WIN32)
  target_compile_definitions({safe_target_name} PRIVATE
    _WIN32_WINNT=0x0601
    WIN32_LEAN_AND_MEAN
    NOMINMAX
  )
endif()
if(MSVC)
  # /D_USE_MATH_DEFINES= (empty, identical to Define.h's): M_PI for sources that include <cmath> before
  # any core header (Dungeon Clear documents why).
  target_compile_options({safe_target_name} PRIVATE /bigobj /D_USE_MATH_DEFINES={compat_opts})
else()
  target_compile_options({safe_target_name} PRIVATE {compat_opts})
endif()
{pch_block}
{extras_block}"#, extras_block = extras.cmake(&safe_target_name), safe_target_name = safe_target_name, cmake_sdk_path = cmake_sdk_path, sources_block = sources_block, includes_block = includes_block, compat_opts = compat_opts, pch_block = pch_block);

    write_if_changed(&staging_dir.join("CMakeLists.txt"), controlled_cmake.as_bytes())?;

    let profile = get_build_cpu_profile();
    let jobs = build_jobs(profile);
    let exit_code = if msvc {
        // 4. Create batch runner executing MSVC + CMake + Ninja with clean English UTF-8 output
        let launcher_arg = std::env::var("COA_COMPILER_LAUNCHER")
            .ok()
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty() && Path::new(s).is_file())
            .map(|s| {
                format!(
                    " -DCMAKE_POLICY_DEFAULT_CMP0141=NEW -DCMAKE_MSVC_DEBUG_INFORMATION_FORMAT=Embedded -DCMAKE_CXX_COMPILER_LAUNCHER=\"{}\"",
                    clean_path(Path::new(&s))
                )
            })
            .unwrap_or_default();
        let ninja_dir = Path::new(&ninja).parent().unwrap_or(Path::new("")).to_string_lossy();
        let runner_bat = staging_dir.join("run_build.bat");
        let runner_content = format!(r#"@echo off
set "VSLANG=1033"
chcp 65001 > nul
call "{vcvars64}"{vcvars_ver} > nul 2>&1
if %errorlevel% neq 0 exit /b 101
set "PATH={ninja_dir};%PATH%"
"{cmake}" -G Ninja -S "{staging_dir}" -B "{build_dir}" -DCMAKE_BUILD_TYPE=RelWithDebInfo -DCoAPluginSDK_DIR="{sdk_dir}"{launcher_arg}
if %errorlevel% neq 0 exit /b 102
"{cmake}" --build "{build_dir}" -- -j{jobs}
if errorlevel 1 exit /b 103
"#, jobs = jobs, vcvars64 = vcvars64, vcvars_ver = vcvars_ver, ninja_dir = ninja_dir, cmake = cmake, staging_dir = clean_path(&staging_dir), build_dir = clean_path(&build_output_dir), sdk_dir = clean_path(Path::new(&sdk_dir)), launcher_arg = launcher_arg);

        write_if_changed(&runner_bat, runner_content.as_bytes())?;

        if ACTIVE_BUILD_CANCEL.load(Ordering::SeqCst) {
            return Err(Error::Invalid("[BUILD_CANCELLED] Build cancelled by user.".into()));
        }

        emit_progress("COMPILING", 45, "Compiling C++ sources via MSVC Cl.exe...", None);

        // 5. Execute build command silently with streaming Ninja/MSVC output and Job Object cancellation
        let mut cmd = Command::new("cmd.exe");
        cmd.args(["/c", &runner_bat.to_string_lossy()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            let mut flags = crate::win_job::CREATE_NO_WINDOW;
            if profile != BuildCpuProfile::Max {
                flags |= crate::win_job::BELOW_NORMAL_PRIORITY_CLASS;
            }
            cmd.creation_flags(flags);
        }
        let mut child = match cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                return Err(Error::Invalid(format!("[PROCESS_ERROR] Failed to run MSVC build runner: {}", e)));
            }
        };
        struct ActiveJobGuard;
        impl Drop for ActiveJobGuard {
            fn drop(&mut self) {
                if let Ok(mut g) = ACTIVE_BUILD_JOB.lock() {
                    g.take();
                }
            }
        }
        if let Some(job) = crate::win_job::attach_child_job(&child) {
            if let Ok(mut g) = ACTIVE_BUILD_JOB.lock() {
                *g = Some(job);
            }
        }
        let _active_job_guard = ActiveJobGuard;
        if ACTIVE_BUILD_CANCEL.load(Ordering::SeqCst) {
            let _ = cancel_active_build();
        }

        let stdout_pipe = child.stdout.take();
        let stderr_pipe = child.stderr.take();

        let cb_out = std::sync::Arc::clone(&cb_slot);
        let out_handle = std::thread::spawn(move || {
            let mut lines = Vec::new();
            if let Some(pipe) = stdout_pipe {
                let mut reader = BufReader::new(pipe);
                let mut buf = Vec::new();
                while reader.read_until(b'\n', &mut buf).unwrap_or(0) > 0 {
                    let decoded = decode_msvc_output(&buf);
                    buf.clear();
                    for line in decoded.lines() {
                        let s = line.to_string();
                        if let Ok(guard) = cb_out.lock() {
                            if let Some(cb) = guard.as_ref() {
                                if let Some((done, total, cur)) = parse_ninja_progress(&s) {
                                    let pct = 45 + ((done * 35) / total).min(35);
                                    cb(BuildProgressEvent {
                                        step: "COMPILING".into(),
                                        progress_pct: pct,
                                        message: format!("Compiling [{done}/{total}]..."),
                                        log_line: Some(s.clone()),
                                        compiled_files: Some(done),
                                        total_files: Some(total),
                                        current_file: cur,
                                    });
                                } else {
                                    cb(BuildProgressEvent {
                                        step: "COMPILING".into(),
                                        progress_pct: 55,
                                        message: "Building...".into(),
                                        log_line: Some(s.clone()),
                                        compiled_files: None,
                                        total_files: None,
                                        current_file: None,
                                    });
                                }
                            }
                        }
                        lines.push(s);
                    }
                }
            }
            lines
        });

        let cb_err = std::sync::Arc::clone(&cb_slot);
        let err_handle = std::thread::spawn(move || {
            let mut lines = Vec::new();
            if let Some(pipe) = stderr_pipe {
                let mut reader = BufReader::new(pipe);
                let mut buf = Vec::new();
                while reader.read_until(b'\n', &mut buf).unwrap_or(0) > 0 {
                    let decoded = decode_msvc_output(&buf);
                    buf.clear();
                    for line in decoded.lines() {
                        let s = line.to_string();
                        if let Ok(guard) = cb_err.lock() {
                            if let Some(cb) = guard.as_ref() {
                                cb(BuildProgressEvent {
                                    step: "COMPILING".into(),
                                    progress_pct: 55,
                                    message: "Compiler output".into(),
                                    log_line: Some(s.clone()),
                                    compiled_files: None,
                                    total_files: None,
                                    current_file: None,
                                });
                            }
                        }
                        lines.push(format!("[STDERR] {}", s));
                    }
                }
            }
            lines
        });

        let code = match child.wait() {
            Ok(st) => st.code().unwrap_or(-1),
            Err(e) => {
                return Err(Error::Invalid(format!("[PROCESS_ERROR] Failed waiting for MSVC build runner: {}", e)));
            }
        };
        if let Ok(out_lines) = out_handle.join() {
            all_logs.extend(out_lines);
        }
        if let Ok(err_lines) = err_handle.join() {
            all_logs.extend(err_lines);
        }
        code
    } else {
        if ACTIVE_BUILD_CANCEL.load(Ordering::SeqCst) {
            return Err(Error::Invalid("[BUILD_CANCELLED] Build cancelled by user.".into()));
        }
        let (code, stdout, stderr) = run_linux_build(
            &toolchain,
            realm_root,
            &staging_dir,
            &build_output_dir,
            Path::new(&sdk_dir),
            &trees,
            jobs,
            &emit_progress,
        )?;
        for line in stdout.lines() {
            all_logs.push(line.to_string());
        }
        for line in stderr.lines() {
            all_logs.push(format!("[STDERR] {}", line));
        }
        code
    };

    if ACTIVE_BUILD_CANCEL.load(Ordering::SeqCst) {
        let _ = fs::write(&log_path, all_logs.join("\n"));
        emit_progress("CANCELLED", 100, "Build cancelled by user.", None);
        return Err(Error::Invalid("[BUILD_CANCELLED] Build cancelled by user.".into()));
    }

    // The full log stays next to the build, so a failure can always be read afterwards.
    let _ = fs::write(&log_path, all_logs.join("\n"));
    let expected_dll_path = build_output_dir.join(format!("{}.{}", safe_target_name, crate::plugins::PLUGIN_EXT));
    let mut errors = if msvc { parse_msvc_errors(&all_logs) } else { crate::plugin_builder::parse_clang_errors(&all_logs) };
    if (exit_code != 0 || !expected_dll_path.is_file()) && errors.is_empty() {
        errors.push(unparsed_failure(exit_code, &all_logs, &log_path));
    }
    if exit_code != 0 || !expected_dll_path.is_file() {
        let duration = start_time.elapsed().as_secs_f64();
        emit_progress("FAILED", 100, "Compilation or linking failed.", None);
        return Ok(BuildResult {
            success: false,
            module_id,
            module_name: raw_module_name,
            display_name,
            version: "1.0.0".into(),
            source_commit,
            package_path: None,
            dll_path: None,
            dll_sha256: None,
            abi_fingerprint: None,
            duration_seconds: duration,
            errors,
            log_output: all_logs,
            verification_status: Some(VerificationStatus {
                l0_static: "PASS".into(),
                l1_compile: "FAIL".into(),
                l2_link: "FAIL".into(),
                l3_contract: "NOT_RUN".into(),
                l4_engine_boot: "BLOCKED".into(),
                l5_gameplay: "GAMEPLAY_NOT_TESTED".into(),
                l6_teardown: "NOT_RUN".into(),
            }),
        });
    }

    emit_progress("QUALIFYING", 80, "Verifying PE exports, architecture and ABI fingerprint...", None);

    // 6. Inspect & Qualify generated DLL
    let dll_bytes = fs::read(&expected_dll_path)?;
    if msvc {
        let (machine, is_dll, exports, _) = parse_pe_exports(&dll_bytes)?;
        if !is_dll || machine != "AMD64 (x86_64)" {
            return Err(Error::Invalid(format!(
                "Generated artifact is not a valid 64-bit Windows PE DLL (machine: {}, is_dll: {})",
                machine, is_dll
            )));
        }

        let has_query = exports.iter().any(|e| e.decorated_name == "CoaPluginQuery" || e.decorated_name.contains("CoaPluginQuery"));
        if !has_query {
            return Err(Error::Invalid(
                "Generated DLL is missing required C ABI export 'CoaPluginQuery'".into()
            ));
        }
    } else {
        // What the core's loader checks before dlopen, here right after linking, so a missing core export
        // is named now and not at the next server start.
        let exports = crate::plugin_builder::host_exports(Path::new(&sdk_dir));
        let problems = crate::plugin_builder::qualify(&dll_bytes, exports.as_deref());
        if !problems.is_empty() {
            let duration = start_time.elapsed().as_secs_f64();
            emit_progress("FAILED", 100, "The plugin would be refused by the core.", None);
            return Ok(BuildResult {
                success: false,
                module_id,
                module_name: raw_module_name,
                display_name,
                version: "1.0.0".into(),
                source_commit,
                package_path: None,
                dll_path: None,
                dll_sha256: None,
                abi_fingerprint: None,
                duration_seconds: duration,
                errors: problems,
                log_output: all_logs,
                verification_status: Some(VerificationStatus {
                    l0_static: "PASS".into(),
                    l1_compile: "PASS".into(),
                    l2_link: "FAIL".into(),
                    l3_contract: "NOT_RUN".into(),
                    l4_engine_boot: "BLOCKED".into(),
                    l5_gameplay: "GAMEPLAY_NOT_TESTED".into(),
                    l6_teardown: "NOT_RUN".into(),
                }),
            });
        }
    }

    let dll_sha256 = sha256_of_file(&expected_dll_path)?;
    // The fingerprint the DLL was really built with (its .coapl section) must equal the SDK's; the host
    // checks the same value against its own before loading the plugin.
    let host_abi_fingerprint = sdk_abi_fingerprint(Path::new(&sdk_dir))?;
    let dll_fingerprint = crate::provenance::coapl_fingerprint(&dll_bytes).ok_or_else(|| {
        Error::Invalid("Generated DLL has no .coapl plugin section (not built with the CoA Plugin SDK)".into())
    })?;
    if dll_fingerprint != host_abi_fingerprint {
        return Err(Error::Invalid(format!(
            "Generated DLL carries ABI fingerprint {} but the SDK is {}",
            dll_fingerprint, host_abi_fingerprint
        )));
    }

    let section = format!("COAPLUGIN1|{}|{}", module_id, dll_fingerprint);
    if !dll_bytes.windows(section.len()).any(|w| w == section.as_bytes()) {
        return Err(Error::Invalid(format!(
            "Generated DLL does not identify itself as plugin '{}' (the core would refuse it)", module_id
        )));
    }

    emit_progress("PACKAGING", 90, "Packaging plugin into CSM Plugin Store...", None);

    // 7. Package into CSM Plugin Store
    let version = "1.0.0";
    let store_dir = realm_root.join(".manager").join("plugin-store").join(&module_id).join(version);
    fs::create_dir_all(&store_dir)?;

    let target_dll_name = crate::plugins::artifact_name(&module_id);
    let target_dll_path = store_dir.join(&target_dll_name);
    fs::copy(&expected_dll_path, &target_dll_path)?;

    // Copy configs if any (the bundled modules' too)
    let package_roots: Vec<&Path> = std::iter::once(module_source_dir).chain(bundled.iter().map(PathBuf::as_path)).collect();
    let conf_files: Vec<PathBuf> = package_roots.iter().flat_map(|r| collect_files_with_ext(r, "dist")).collect();
    let mut packaged_confs = Vec::new();
    for c in conf_files {
        let c_name = c.file_name().unwrap().to_string_lossy().into_owned();
        if !crate::plugins::is_deployable_config(&module_id, &c_name) {
            continue;
        }
        let dest = store_dir.join(&c_name);
        fs::copy(&c, &dest)?;
        packaged_confs.push(c_name);
    }

    // Copy SQL preserving relative paths and build sql_manifest for real migration execution
    let (packaged_sqls, sql_manifest) = package_sql_tree(&package_roots, &store_dir)?;

    // Write plugin.json manifest
    let manifest_content = serde_json::json!({
        "schema_version": "1",
        "id": module_id,
        "name": display_name,
        "version": version,
        "source_commit": source_commit,
        "dll_file": target_dll_name,
        "dll_sha256": dll_sha256,
        "abi_fingerprint": host_abi_fingerprint,
        "master_loader": canonical_loader,
        "compiler": if msvc { toolchain.msvc_cl_version.as_deref().map(|v| format!("MSVC {v} (x64 /MD)")) } else { toolchain.compiler.clone() },
        "platform": if msvc { "windows-x86_64" } else { "linux-x86_64" },
        "builder_image": toolchain.builder_image.clone(),
        "built_at_iso": chrono::Utc::now().to_rfc3339(),
        "configs": packaged_confs,
        "sql_files": packaged_sqls,
        "sql_manifest": sql_manifest,
        "verification_status": {
            "l0_static": "PASS",
            "l1_compile": "PASS",
            "l2_link": "PASS",
            "l3_contract": "PASS",
            "l4_engine_boot": "READY",
            "l5_gameplay": "GAMEPLAY_NOT_TESTED",
            "l6_teardown": "READY"
        }
    });
    write_if_changed(&store_dir.join("plugin.json"), serde_json::to_string_pretty(&manifest_content)?.as_bytes())?;
    // What to rebuild from when the core changes (crate::rebuild).
    write_build_recipe(realm_root, &module_id, &BuildRecipe {
        schema: 1,
        source_dir: module_source_dir.to_path_buf(),
        bundled: bundled.to_vec(),
        source_commit: source_commit.clone(),
    })?;

    let duration = start_time.elapsed().as_secs_f64();
    emit_progress("SUCCESS", 100, "Module built, qualified and packaged successfully.", None);

    Ok(BuildResult {
        success: true,
        module_id,
        module_name: raw_module_name,
        display_name,
        version: version.into(),
        source_commit,
        package_path: Some(store_dir.to_string_lossy().into_owned()),
        dll_path: Some(target_dll_path.to_string_lossy().into_owned()),
        dll_sha256: Some(dll_sha256),
        abi_fingerprint: Some(host_abi_fingerprint),
        duration_seconds: duration,
        errors,
        log_output: all_logs,
        verification_status: Some(VerificationStatus {
            l0_static: "PASS".into(),
            l1_compile: "PASS".into(),
            l2_link: "PASS".into(),
            l3_contract: "PASS".into(),
            l4_engine_boot: "READY".into(),
            l5_gameplay: "GAMEPLAY_NOT_TESTED".into(),
            l6_teardown: "READY".into(),
        }),
    })
}

/// Linux: compiles the staged module in the plugin builder image (or with the host toolchain when
/// `COA_BUILDER=host`). Every source tree is mounted read-only at its own path.
fn run_linux_build(
    toolchain: &ToolchainStatus,
    realm_root: &Path,
    staging_dir: &Path,
    build_dir: &Path,
    sdk_cmake_dir: &Path,
    trees: &[(PathBuf, PathBuf)],
    jobs: u32,
    emit_progress: &dyn Fn(&str, u32, &str, Option<&str>),
) -> Result<(i32, String, String)> {
    use crate::plugin_builder as pb;
    if pb::host_toolchain_requested() {
        emit_progress("COMPILING", 45, "Compiling C++ sources with the host clang (COA_BUILDER=host)...", None);
        return pb::run_build_on_host(staging_dir, build_dir, sdk_cmake_dir, jobs);
    }
    let image = toolchain.builder_image.clone().ok_or_else(|| {
        Error::Invalid("[TOOLCHAIN_ERROR] The SDK names no build image; it is not a Linux SDK.".into())
    })?;
    let docker = crate::docker::SystemDocker;
    if !toolchain.builder_image_present {
        emit_progress("PREPARING", 40, "Downloading the module build image (first build only, about 1.2 GB)...", None);
    }
    pb::ensure_image(&docker, &image)?;
    emit_progress("COMPILING", 45, "Compiling C++ sources with clang in the module build image...", None);
    let mounts: Vec<PathBuf> = trees.iter().map(|(src, _)| src.clone()).collect();
    let name = format!("coa-build-{}-{}", std::process::id(), sanitize_module_name(&staging_dir.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()));
    let owner = pb::owner_of(realm_root);
    let args = pb::run_args(&image, &name, owner.as_deref(), staging_dir, build_dir, sdk_cmake_dir, &mounts, jobs);
    let (code, out) = pb::run_build(&docker, &args)?;
    Ok((code, out.stdout, out.stderr))
}

/// Copies installable SQL files under `<store_dir>/sql/` preserving relative paths, strips UTF-8
/// BOMs, and returns both the ordered relative paths and `PluginSqlEntry` metadata.
fn package_sql_tree(
    package_roots: &[&Path],
    store_dir: &Path,
) -> Result<(Vec<String>, Vec<crate::plugin_sql::PluginSqlEntry>)> {
    let sql_out_root = store_dir.join("sql");
    let mut entries = Vec::new();
    for (tree_idx, root) in package_roots.iter().enumerate() {
        for s in collect_files_with_ext(root, "sql") {
            let rel = s
                .strip_prefix(root)
                .unwrap_or_else(|_| Path::new(s.file_name().unwrap()));
            let raw_rel = rel.to_string_lossy().replace('\\', "/");
            if !crate::plugin_sql::is_installable_sql_path(&raw_rel) {
                continue;
            }
            let rel_str = if tree_idx == 0 {
                raw_rel
            } else {
                format!("bundle_{}/{}", tree_idx - 1, raw_rel)
            };
            let dest = sql_out_root.join(&rel_str);
            if let Some(parent) = dest.parent() {
                fs::create_dir_all(parent)?;
            }
            let raw_bytes = fs::read(&s)?;
            let clean_bytes = crate::plugin_sql::strip_utf8_bom(&raw_bytes);
            write_if_changed(&dest, clean_bytes)?;
            let text = String::from_utf8_lossy(clean_bytes);
            entries.push(crate::plugin_sql::PluginSqlEntry {
                target_schema: crate::plugin_sql::infer_target_schema(&rel_str, &text).to_string(),
                sha256: crate::fsx::sha256_bytes(clean_bytes),
                has_ddl: crate::plugin_sql::has_ddl_statements(&text),
                line_count: clean_bytes.split(|&b| b == b'\n').count(),
                rel_path: rel_str,
            });
        }
    }
    crate::plugin_sql::sort_sql_entries(&mut entries);
    let paths = entries.iter().map(|e| e.rel_path.clone()).collect();
    Ok((paths, entries))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The build engine runs one compilation at a time; the real-build tests take turns.
    static REAL_BUILDS: Mutex<()> = Mutex::new(());

    fn real_build_turn() -> std::sync::MutexGuard<'static, ()> {
        REAL_BUILDS.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn modules_shipped_with_the_core_build_under_their_card_ids() {
        let t = tempfile::tempdir().unwrap();
        let sha = "a".repeat(40);
        for (folder, id) in [
            ("mod-npc-enchanter", "npc-enchanter"),
            ("mod-ah-bot-plus", "ah-bot"),
            ("mod-TimeIsTime", "time-is-time"),
            ("mod-pbc", "mod-pbc"),
        ] {
            let (found, name, commit) = resolve_module_identity(&t.path().join(folder).join(&sha));
            assert_eq!(found, id, "{folder}");
            let card = crate::modules::catalog().into_iter().find(|e| e.id == id).expect("the module has a card");
            assert_eq!(name, card.name);
            assert_eq!(commit.as_deref(), Some(sha.as_str()));
        }
    }

    #[test]
    fn the_auction_bot_registers_its_scripts_once() {
        let loader = known_loader("ah-bot").unwrap();
        let adapter = lifecycle_adapter("ah-bot", "ah-bot", loader, &[]).unwrap();
        assert_eq!(adapter.matches("Addmod_ah_bot_plusScripts();").count(), 2); // declared and called
        assert!(!adapter.contains("Addmod_ah_botScripts"));
        assert!(adapter.contains("COA_PLUGIN_DEFINE(\"ah-bot\""));
    }

    #[test]
    fn only_playerbot_characters_links_openssl() {
        let pbc = module_extras("mod-pbc").cmake("mod_mod_pbc");
        assert!(pbc.contains("PBC_COA_CORE") && pbc.contains("CoA::OpenSSL") && pbc.contains("OpenSSL::SSL"));
        for id in ["companions", "playerbots", "content-scaling", "ah-bot", "npc-enchanter", "time-is-time"] {
            assert!(module_extras(id).cmake("x").is_empty(), "{id}");
        }
    }

    #[test]
    fn test_detect_toolchain() {
        let Ok(realm_env) = std::env::var("COA_TEST_SPIKE_REALM") else { return };
        let realm = Path::new(&realm_env);
        if !realm.join("worldserver.exe").is_file() {
            return; // needs the local spike realm and its SDK (not on CI runners)
        }
        let tc = detect_toolchain_for(Some(realm));
        assert!(tc.msvc_available, "MSVC vcvars64.bat should be detected");
        assert!(tc.cmake_available, "CMake should be detected");
        assert!(tc.ninja_available, "Ninja should be detected");
        assert!(tc.sdk_available, "CoA Plugin SDK should be detected");
        assert!(tc.ready, "Complete toolchain should be ready");
    }

    #[test]
    fn realm_sdk_is_chosen_by_the_host_fingerprint() {
        let Ok(realm_env) = std::env::var("COA_TEST_SPIKE_REALM") else { return };
        let host_path = Path::new(&realm_env).join("worldserver.exe");
        let Some(host_fp) = crate::provenance::file_abi_fingerprint(&host_path) else { return };
        let tmp = tempfile::tempdir().unwrap();
        let realm = tmp.path().join("realm");
        fs::create_dir_all(realm.join("Core")).unwrap();
        fs::copy(&host_path, realm.join("Core/worldserver.exe")).unwrap();
        let fake_sdk = |name: &str, fp: &str| {
            let dir = tmp.path().join(name);
            fs::create_dir_all(dir.join("cmake")).unwrap();
            fs::write(dir.join("cmake/CoAPluginSDKConfig.cmake"), "# sdk").unwrap();
            fs::write(dir.join("sdk.json"), format!("{{\"abiFingerprint\":\"{}\"}}", fp)).unwrap();
            dir
        };
        assert!(realm_sdk_cmake_dir(&realm).is_none());

        // An SDK of another core is refused and changes nothing.
        let other = fake_sdk("other", &"0".repeat(64));
        let err = install_realm_sdk(&realm, &other).unwrap_err().to_string();
        assert!(err.contains("SDK_HOST_MISMATCH"), "{err}");
        assert!(realm_sdk_cmake_dir(&realm).is_none());

        // The SDK of this core is installed under its short fingerprint and found by the toolchain.
        let right = fake_sdk("right", &host_fp);
        let dest = install_realm_sdk(&realm, &right).unwrap();
        assert_eq!(dest, realm_sdk_dir(&realm, &host_fp));
        assert_eq!(realm_sdk_cmake_dir(&realm), Some(dest.join("cmake")));
        if std::env::var_os("COA_PLUGIN_SDK_DIR").is_none() {
            let tc = detect_toolchain_for(Some(&realm));
            assert_eq!(tc.sdk_abi_fingerprint.as_deref(), Some(host_fp.as_str()));
            assert!(detect_toolchain().sdk_dir.is_none(), "no SDK without a realm");
        }
    }

    #[test]
    fn bundled_sdk_zip_is_unpacked_only_for_its_own_host() {
        use std::io::Write;
        let Ok(realm_env) = std::env::var("COA_TEST_SPIKE_REALM") else { return };
        let host_path = Path::new(&realm_env).join("worldserver.exe");
        let Some(host_fp) = crate::provenance::file_abi_fingerprint(&host_path) else { return };
        let tmp = tempfile::tempdir().unwrap();
        let realm = tmp.path().join("realm");
        fs::create_dir_all(realm.join("Core")).unwrap();
        fs::copy(&host_path, realm.join("Core/worldserver.exe")).unwrap();
        let write_zip = |fp: &str| {
            let mut z = zip::ZipWriter::new(fs::File::create(realm.join("Core/plugin-sdk.zip")).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("sdk.json", opts).unwrap();
            z.write_all(format!("{{\"abiFingerprint\":\"{}\"}}", fp).as_bytes()).unwrap();
            // Windows PowerShell writes backslash-separated entry names.
            z.start_file("cmake\\CoAPluginSDKConfig.cmake", opts).unwrap();
            z.write_all(b"# sdk").unwrap();
            z.finish().unwrap();
        };

        write_zip(&"0".repeat(64));
        assert!(realm_sdk_cmake_dir(&realm).is_none(), "an SDK of another core must not be used");
        assert!(!realm_sdk_dir(&realm, &host_fp).exists());

        write_zip(&host_fp);
        let cmake = realm_sdk_cmake_dir(&realm).expect("the bundled SDK of this core is unpacked");
        assert_eq!(cmake, realm_sdk_dir(&realm, &host_fp).join("cmake"));
        assert!(cmake.join("CoAPluginSDKConfig.cmake").is_file());
    }

    /// The Win32 MAX_PATH limit ninja runs into; Linux paths have no such limit.
    #[cfg(windows)]
    #[test]
    fn on_demand_sdk_source_validation_checks_url_abi_sha_and_size() {
        let fp = "a".repeat(64);
        let sha = "b".repeat(64);
        let tmp = tempfile::tempdir().unwrap();
        let meta = tmp.path().join("sdk-source.json");

        fs::write(&meta, format!(r#"{{"schema":1,"url":"https://evil.example/plugin-sdk.zip","sha256":"{sha}","size":123,"abiFingerprint":"{fp}"}}"#)).unwrap();
        assert!(validated_sdk_source(&meta, &fp).unwrap_err().to_string().contains("Untrusted"));

        fs::write(&meta, format!(r#"{{"schema":1,"url":"{TRUSTED_SDK_URL_PREFIX}server-0.1.0/plugin-sdk.zip","sha256":"{sha}","size":123,"abiFingerprint":"{}"}}"#, "c".repeat(64))).unwrap();
        assert!(validated_sdk_source(&meta, &fp).unwrap_err().to_string().contains("ABI fingerprint"));

        fs::write(&meta, format!(r#"{{"schema":1,"url":"{TRUSTED_SDK_URL_PREFIX}server-0.1.0/plugin-sdk.zip","sha256":"bad","size":123,"abiFingerprint":"{fp}"}}"#)).unwrap();
        assert!(validated_sdk_source(&meta, &fp).unwrap_err().to_string().contains("sha256"));

        fs::write(&meta, format!(r#"{{"schema":1,"url":"{TRUSTED_SDK_URL_PREFIX}server-0.1.0/plugin-sdk.zip","sha256":"{sha}","size":1024,"abiFingerprint":"{fp}"}}"#)).unwrap();
        let ok = validated_sdk_source(&meta, &fp).unwrap();
        assert_eq!(ok.size, 1024);
    }

    #[test]
    fn realm_sdk_dir_absolutizes_relative_realm_roots() {
        let dir = realm_sdk_dir(Path::new("relative-realm"), "0123456789abcdef");
        assert!(dir.is_absolute(), "expected absolute SDK path, got {}", dir.display());
        assert!(dir.ends_with(Path::new("relative-realm/.manager/sdk/01234567")));
    }

    #[test]
    fn ninja_path_length_counts_the_walk_up_from_the_build_dir() {
        let build = Path::new("C:/Users/u/AppData/Local/Temp/st/build");
        let header = Path::new("C:/games/realm/.manager/sdk/0123456789abcdef/include/a.h");
        // "C:/Users/u/AppData/Local/Temp/st/build" + "/" + "../" * 7 + "games/realm/.manager/sdk/0123456789abcdef/include/a.h"
        let expected = build.as_os_str().len() + 1 + 7 * 3 + "games/realm/.manager/sdk/0123456789abcdef/include/a.h".len();
        assert_eq!(ninja_stat_path_len(build, header), expected);
        let tmp = tempfile::tempdir().unwrap();
        let sdk = tmp.path().join("sdk");
        fs::create_dir_all(sdk.join("cmake")).unwrap();
        let deep = sdk.join("include").join("x".repeat(120)).join("y".repeat(120));
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("z.h"), "").unwrap();
        let err = check_dependency_path_lengths(&tmp.path().join("b"), &sdk.join("cmake")).unwrap_err().to_string();
        assert!(err.contains("BUILD_PATH_TOO_LONG"), "{err}");
    }

    #[test]
    fn test_sanitize_module_name() {
        assert_eq!(sanitize_module_name("mod-congrats-on-level"), "mod_congrats_on_level");
        assert_eq!(sanitize_module_name("my_custom-plugin!"), "my_custom_plugin");
    }

    #[test]
    fn test_parse_msvc_errors() {
        let sample = vec![
            "C:\\src\\test.cpp(42): error C2065: 'undefined_var': undeclared identifier".into(),
            "mod_test.lib(loader.obj) : error LNK2019: unresolved external symbol".into(),
        ];
        let errors = parse_msvc_errors(&sample);
        assert_eq!(errors.len(), 2);
        assert_eq!(errors[0].error_code, "C2065");
        assert_eq!(errors[0].line, 42);
        assert_eq!(errors[1].error_code, "LNK2019");
    }

    #[ignore = "requires local legacy spike fixture under C:/games/coa-work/plugin-spike/server-v03"]
    #[test]
    fn test_controlled_build_cohort_t01_t04() {
        let _turn = real_build_turn();
        let (Ok(lab_env), Ok(realm_env)) = (
            std::env::var("COA_TEST_LAB_DIR"),
            std::env::var("COA_TEST_SPIKE_REALM"),
        ) else {
            return;
        };
        let lab_dir = Path::new(&lab_env);
        let realm_root = Path::new(&realm_env);

        if !lab_dir.exists() || !realm_root.join("worldserver.exe").is_file() {
            return;
        }

        let modules = [
            ("mod-congrats-on-level", "congrats-on-level"),
            ("mod-npc-buffer", "npc-buffer"),
            ("mod-npc-enchanter", "npc-enchanter"),
            ("mod-reward-played-time", "reward-played-time"),
        ];

        for (folder, expected_id) in modules {
            let mod_dir = lab_dir.join(folder);
            let staging = std::env::temp_dir().join(format!("test_staging_{}", expected_id));
            let res = build_module_from_source(&mod_dir, realm_root, Some(&staging), None)
                .unwrap_or_else(|e| panic!("Build failed for {}: {}", folder, e));

            assert!(res.success, "Build of {} must succeed", folder);
            assert_eq!(res.module_id, expected_id);
            assert!(res.dll_sha256.is_some());
            assert!(res.package_path.is_some());

            let dll_p = PathBuf::from(res.dll_path.unwrap());
            assert!(dll_p.is_file(), "DLL for {} must exist", folder);

            let dll_bytes = fs::read(&dll_p).unwrap();
            let (machine, is_dll, exports, _) = parse_pe_exports(&dll_bytes).unwrap();
            assert!(is_dll);
            assert_eq!(machine, "AMD64 (x86_64)");
            assert!(exports.iter().any(|e| e.decorated_name == "CoaPluginQuery"));

            let _ = fs::remove_dir_all(&staging);
        }
    }

    #[ignore = "requires local legacy spike fixture under C:/games/coa-work/plugin-spike/server-v03"]
    #[test]
    fn test_controlled_build_ah_bot() {
        let _turn = real_build_turn();
        let (Ok(lab_env), Ok(realm_env)) = (
            std::env::var("COA_TEST_LAB_DIR"),
            std::env::var("COA_TEST_SPIKE_REALM"),
        ) else {
            return;
        };
        let lab_dir = Path::new(&lab_env);
        let realm_root = Path::new(&realm_env);

        let mod_dir = lab_dir.join("mod-ah-bot");
        if !mod_dir.exists() || !realm_root.join("worldserver.exe").is_file() {
            return;
        }

        let staging = std::env::temp_dir().join("test_staging_ah_bot");
        let res = build_module_from_source(&mod_dir, realm_root, Some(&staging), None)
            .unwrap_or_else(|e| panic!("Build failed for mod-ah-bot: {}", e));

        assert!(res.success, "Build of mod-ah-bot must succeed without linker errors. Errors: {:?}", res.errors);
        assert_eq!(res.module_id, "ah-bot");
        assert_eq!(res.display_name, "Auction House Bot");
        assert!(res.dll_sha256.is_some());
        assert!(res.package_path.is_some());

        let dll_p = PathBuf::from(res.dll_path.unwrap());
        assert!(dll_p.is_file(), "DLL for ah-bot must exist");

        let dll_bytes = fs::read(&dll_p).unwrap();
        let (machine, is_dll, exports, _) = parse_pe_exports(&dll_bytes).unwrap();
        assert!(is_dll);
        assert_eq!(machine, "AMD64 (x86_64)");
        assert!(exports.iter().any(|e| e.decorated_name == "CoaPluginQuery"));

        let _ = fs::remove_dir_all(&staging);
    }

    #[ignore = "requires local legacy spike fixture under C:/games/coa-work/plugin-spike/server-v03"]
    #[test]
    fn test_controlled_build_companions() {
        let _turn = real_build_turn();
        let (Ok(repo_env), Ok(realm_env)) = (
            std::env::var("COA_TEST_SRC_COMPANIONS"),
            std::env::var("COA_TEST_SPIKE_REALM"),
        ) else {
            return;
        };
        let repo_dir = Path::new(&repo_env);
        let realm_root = Path::new(&realm_env);

        if !repo_dir.exists() || !realm_root.join("worldserver.exe").is_file() {
            return;
        }

        let staging = std::env::temp_dir().join("test_staging_companions");
        let res = build_module_from_source(repo_dir, realm_root, Some(&staging), None)
            .unwrap_or_else(|e| panic!("Build failed for mod-coa-playerbots: {}", e));

        assert!(res.success, "Build of companions must succeed: {:?}", res.errors);
        assert_eq!(res.module_id, "companions");
        assert!(res.dll_sha256.is_some());
        let dll_p = PathBuf::from(res.dll_path.unwrap());
        assert!(dll_p.is_file(), "mod-coa-playerbots DLL must exist");
        let _ = fs::remove_dir_all(&staging);
    }

    #[ignore = "requires local legacy spike fixture under C:/games/coa-work/plugin-spike/server-v03"]
    #[test]
    fn test_controlled_build_squid_playerbots() {
        let _turn = real_build_turn();
        let (Ok(repo_env), Ok(realm_env)) = (
            std::env::var("COA_TEST_SRC_SQUID"),
            std::env::var("COA_TEST_SPIKE_REALM"),
        ) else {
            return;
        };
        let repo_dir = Path::new(&repo_env);
        let realm_root = Path::new(&realm_env);

        if !repo_dir.exists() || !realm_root.join("worldserver.exe").is_file() {
            return;
        }

        let staging = std::env::temp_dir().join("test_staging_squid_playerbots");
        let res = build_module_from_source(repo_dir, realm_root, Some(&staging), None)
            .unwrap_or_else(|e| panic!("Build failed for mod-playerbots: {}", e));

        assert!(res.success, "Build of squid playerbots must succeed: {:?}", res.errors);
        assert_eq!(res.module_id, "playerbots");
        assert!(res.dll_sha256.is_some());
        let dll_p = PathBuf::from(res.dll_path.unwrap());
        assert!(dll_p.is_file(), "mod-playerbots DLL must exist");
        let _ = fs::remove_dir_all(&staging);
    }

    /// Dungeon Clear derives from SQUID's C++ classes, so it is bundled into the SQUID DLL. Its update
    /// must not rebuild SQUID: the second build after a one-file change has to be a small fraction of
    /// the first.
    #[ignore = "requires local legacy spike fixture under C:/games/coa-work/plugin-spike/server-v03"]
    #[test]
    fn test_controlled_build_squid_with_dungeon_clear_bundle_incremental() {
        let _turn = real_build_turn();
        let (Ok(squid_env), Ok(dc_env), Ok(realm_env)) = (
            std::env::var("COA_TEST_SRC_SQUID"),
            std::env::var("COA_TEST_SRC_DC"),
            std::env::var("COA_TEST_SPIKE_REALM"),
        ) else {
            return;
        };
        let squid = Path::new(&squid_env);
        let dc_lab = Path::new(&dc_env);
        let realm_root = Path::new(&realm_env);
        if !squid.exists() || !dc_lab.exists() || !realm_root.join("worldserver.exe").is_file() {
            return;
        }

        // A private copy of Dungeon Clear, so the test can change a file.
        let dc = std::env::temp_dir().join("test_dc_src");
        let _ = fs::remove_dir_all(&dc);
        copy_tree(dc_lab, &dc);
        let staging = std::env::temp_dir().join("tsdc");
        let _ = fs::remove_dir_all(&staging);

        let started = Instant::now();
        let first = build_module_with_bundle(squid, &[dc.clone()], realm_root, Some(&staging), None)
            .unwrap_or_else(|e| panic!("bundle build failed: {}", e));
        let full = started.elapsed();
        assert!(first.success, "bundle build must succeed: {:?}", first.errors);
        let adapter = fs::read_to_string(staging.join("src").join("adapter.cpp")).unwrap();
        assert!(adapter.contains("Addmod_playerbotsScripts();") && adapter.contains("Addmod_dungeon_clearScripts();"),
            "adapter must register both modules:\n{}", adapter);
        assert!(adapter.contains("ClearQueue()"), "SQUID's queue must be cleared in onDrainBeforeDbClose");

        let loader = dc.join("mod_dungeon_clear_loader.cpp");
        let mut text = fs::read_to_string(&loader).unwrap();
        text.push_str("\n// incremental build test\n");
        fs::write(&loader, text).unwrap();

        let started = Instant::now();
        let second = build_module_with_bundle(squid, &[dc.clone()], realm_root, Some(&staging), None)
            .unwrap_or_else(|e| panic!("incremental bundle build failed: {}", e));
        let incremental = started.elapsed();
        assert!(second.success, "incremental build must succeed: {:?}", second.errors);
        eprintln!("bundle build: full {:?}, after a one-file change {:?}", full, incremental);
        assert!(incremental * 5 < full, "one-file change rebuilt too much: full {:?}, incremental {:?}", full, incremental);

        let _ = fs::remove_dir_all(&staging);
        let _ = fs::remove_dir_all(&dc);
    }

    /// A core from CI (worldserver.exe + plugin-sdk.zip, nothing else, in COA_TEST_CI_REALM) and a PC
    /// with that core's MSVC: the manager unpacks the bundled SDK, picks the pinned toolset among the
    /// installed ones, and builds Companions, Content Scaling with its packs, and SQUID with Dungeon
    /// Clear into DLLs this worldserver.exe accepts. Sources: COA_TEST_SRC_{COMPANIONS,SCALING,SQUID,DC}.
    #[test]
    fn ci_core_builds_the_preview_modules_with_the_pinned_compiler() {
        let _turn = real_build_turn();
        let var = |k: &str| std::env::var(k).ok().map(PathBuf::from).filter(|p| p.exists());
        let Some(realm_root) = var("COA_TEST_CI_REALM") else { return };
        let tc = detect_toolchain_for(Some(&realm_root));
        eprintln!("toolchain: {:?}", tc);
        assert!(tc.ready, "{}", tc.diagnostic_message);
        assert_eq!(tc.msvc_cl_version, tc.required_cl_version, "the SDK's compiler must be chosen");
        let host_fp = crate::provenance::realm_host_fingerprint(&realm_root).unwrap();

        let mut jobs: Vec<(&str, PathBuf, Vec<PathBuf>)> = Vec::new();
        if let Some(c) = var("COA_TEST_SRC_COMPANIONS") { jobs.push(("companions", c, vec![])); }
        if let Some(s) = var("COA_TEST_SRC_SCALING") {
            let packs = ["mod-coa-tbc-content", "mod-coa-wotlk-content"].iter().map(|p| s.join("content-packs").join(p)).collect();
            jobs.push(("content-scaling", s, packs));
        }
        if let (Some(sq), Some(dc)) = (var("COA_TEST_SRC_SQUID"), var("COA_TEST_SRC_DC")) { jobs.push(("squid+dungeon-clear", sq, vec![dc])); }
        assert!(!jobs.is_empty(), "no module sources given");

        // COA_TEST_OUT: copy each built plugin there as <module id>.<ext>, for a load check by the host.
        let out = std::env::var("COA_TEST_OUT").ok().map(PathBuf::from);
        let mut failed = Vec::new();
        for (name, src, bundled) in &jobs {
            let staging = std::env::temp_dir().join(format!("tci-{}", &name[..3]));
            match build_module_with_bundle(src, bundled, &realm_root, Some(&staging), None) {
                Ok(r) if r.success && r.abi_fingerprint.as_deref() == Some(host_fp.as_str()) => {
                    let built = r.dll_path.clone().unwrap_or_default();
                    eprintln!("OK   {}: {} in {:.0} s", name, built, r.duration_seconds);
                    if let Some(out) = &out {
                        fs::create_dir_all(out).unwrap();
                        let file = crate::plugins::artifact_name(&r.module_id);
                        fs::copy(&built, out.join(&file)).unwrap();
                    }
                }
                Ok(r) => {
                    eprintln!("FAIL {}: {:?}", name, r.errors);
                    // The compiler's own words around each error, and the whole log next to the plugins.
                    for (i, line) in r.log_output.iter().enumerate() {
                        if line.contains("error:") || line.contains("undefined symbol") {
                            let from = i.saturating_sub(3);
                            eprintln!("  | {}", r.log_output[from..(i + 6).min(r.log_output.len())].join("\n  | "));
                        }
                    }
                    if let Some(out) = &out {
                        fs::create_dir_all(out).unwrap();
                        fs::write(out.join(format!("{}.log", &name[..3])), r.log_output.join("\n")).unwrap();
                    }
                    failed.push(*name);
                }
                Err(e) => { eprintln!("FAIL {}: {}", name, e); failed.push(*name); }
            }
        }
        eprintln!("host fingerprint {}", host_fp);
        assert!(failed.is_empty(), "failed: {:?}", failed);
    }

    #[test]
    fn cl_version_is_read_from_a_localised_banner() {
        let ru = "\u{41e}\u{43f}\u{442}\u{438}\u{43c}\u{438}\u{437}\u{438}\u{440}\u{443}\u{44e}\u{449}\u{438}\u{439} \u{43a}\u{43e}\u{43c}\u{43f}\u{438}\u{43b}\u{44f}\u{442}\u{43e}\u{440} Microsoft (R) C/C++ \u{432}\u{435}\u{440}\u{441}\u{438}\u{438} 19.44.35229 \u{434}\u{43b}\u{44f} x64";
        assert_eq!(parse_cl_version(ru).as_deref(), Some("19.44.35229"));
        assert_eq!(parse_cl_version("Microsoft (R) C/C++ Optimizing Compiler Version 19.51.36231.1 for x64").as_deref(), Some("19.51.36231"));
        assert_eq!(parse_cl_version("no version here"), None);
    }

    #[test]
    fn staged_include_dirs_include_inc_and_omit_source_tree() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("orig_src");
        let dest = tmp.path().join("staged_src");
        fs::create_dir_all(src.join("a")).unwrap();
        fs::create_dir_all(src.join("b/c")).unwrap();
        fs::write(src.join("top.h"), "").unwrap();
        fs::write(src.join("top2.hpp"), "").unwrap();
        fs::write(src.join("a/part.inc"), "").unwrap();
        fs::write(src.join("b/c/detail.inl"), "").unwrap();

        let headers = collect_header_files(&src);
        assert_eq!(headers.len(), 4, "all header extensions (.h, .hpp, .inc, .inl) must be collected");

        let mut include_dirs = Vec::new();
        push_staged_include_dirs(&src, &dest, &headers, &mut include_dirs);
        // Calling a second time on overlapping dirs must not duplicate entries
        push_staged_include_dirs(&src, &dest, &headers, &mut include_dirs);

        let src_prefix = clean_cmake_path(&src);
        let dest_prefix = clean_cmake_path(&dest);
        assert!(include_dirs.iter().all(|d| !d.starts_with(&src_prefix)), "original source dirs must not be included: {include_dirs:?}");
        assert!(include_dirs.iter().all(|d| d.starts_with(&dest_prefix)), "all include dirs must be under dest_root: {include_dirs:?}");
        let unique: std::collections::HashSet<&String> = include_dirs.iter().collect();
        assert_eq!(unique.len(), include_dirs.len(), "include dirs must be deduplicated: {include_dirs:?}");
        assert!(include_dirs.contains(&dest_prefix));
        assert!(include_dirs.contains(&format!("{dest_prefix}/a")));
        assert!(include_dirs.contains(&format!("{dest_prefix}/b/c")));
    }

    #[test]
    fn package_sql_tree_preserves_layout_strips_bom_skips_uninstall_and_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        let realm = dir.path().join("realm");
        let src = dir.path().join("mod-test");
        let store = realm.join(".manager/plugin-store/mod-test/1.0.0");
        fs::create_dir_all(src.join("data/sql/db-world/base")).unwrap();
        fs::create_dir_all(src.join("data/sql/db-world/updates")).unwrap();
        fs::create_dir_all(src.join("data/sql/archive")).unwrap();
        fs::create_dir_all(&store).unwrap();

        let base_body = b"CREATE TABLE test_tbl (id INT);\n";
        let mut base_with_bom = vec![0xEF, 0xBB, 0xBF];
        base_with_bom.extend_from_slice(base_body);
        fs::write(src.join("data/sql/db-world/base/01_init.sql"), &base_with_bom).unwrap();
        fs::write(
            src.join("data/sql/db-world/updates/02_seed.sql"),
            b"INSERT INTO test_tbl VALUES (1);\n",
        )
        .unwrap();
        fs::write(src.join("data/sql/db-world/uninstall.sql"), b"DROP TABLE test_tbl;\n").unwrap();
        fs::write(src.join("data/sql/archive/old.sql"), b"SELECT 1;\n").unwrap();

        let (paths, manifest) = package_sql_tree(&[src.as_path()], &store).unwrap();
        assert_eq!(
            paths,
            vec![
                "data/sql/db-world/base/01_init.sql",
                "data/sql/db-world/updates/02_seed.sql",
            ]
        );
        assert_eq!(manifest.len(), 2);
        let written_base = fs::read(store.join("sql/data/sql/db-world/base/01_init.sql")).unwrap();
        assert_eq!(written_base, base_body, "BOM must be stripped when packaging SQL");

        fs::write(
            store.join("plugin.json"),
            serde_json::to_string(&serde_json::json!({
                "id": "mod-test",
                "version": "1.0.0",
                "sql_files": paths,
                "sql_manifest": manifest,
            }))
            .unwrap(),
        )
        .unwrap();

        let plan = crate::plugin_sql::inspect_packaged_sql(&realm, "mod-test", "1.0.0").unwrap();
        assert_eq!(plan.files.len(), 2);
        assert_eq!(plan.target_schemas, vec!["world"]);
        assert!(plan.has_ddl);
        assert!(plan.ambiguous_files.is_empty());
        assert_eq!(plan.files[0].sha256, crate::fsx::sha256_bytes(base_body));
    }

    #[test]
    fn ninja_progress_and_family_toolset_matching_work() {
        assert_eq!(
            parse_ninja_progress("[12/48] Building CXX object mod_foo.cpp.obj"),
            Some((12, 48, Some("mod_foo.cpp.obj".to_string())))
        );
        assert_eq!(parse_ninja_progress("not ninja"), None);

        let toolsets = vec![
            MsvcToolset {
                toolset: "14.44.35207".into(),
                cl_version: "19.44.35229".into(),
                vcvars64: PathBuf::from("a"),
            },
            MsvcToolset {
                toolset: "14.44.35231".into(),
                cl_version: "19.44.35231".into(),
                vcvars64: PathBuf::from("b"),
            },
            MsvcToolset {
                toolset: "14.51.36200".into(),
                cl_version: "19.51.36231".into(),
                vcvars64: PathBuf::from("c"),
            },
        ];
        assert_eq!(
            select_matching_toolset(&toolsets, "19.44.35229").map(|t| t.cl_version.as_str()),
            Some("19.44.35229")
        );
        assert_eq!(
            select_matching_toolset(&toolsets, "19.44.35210").map(|t| t.cl_version.as_str()),
            Some("19.44.35231")
        );
        assert_eq!(
            select_matching_toolset(&toolsets, "19.44").map(|t| t.cl_version.as_str()),
            Some("19.44.35231")
        );
    }

    #[test]
    fn sql_only_module_packages_without_msvc_or_dll() {
        let tmp = tempfile::tempdir().unwrap();
        let realm = tmp.path().join("realm");
        let src = tmp.path().join("mod-sql-only");
        fs::create_dir_all(src.join("data/sql/db-world")).unwrap();
        fs::create_dir_all(src.join("conf")).unwrap();
        fs::write(src.join("data/sql/db-world/init.sql"), "CREATE TABLE custom_tbl (id INT);\n").unwrap();
        fs::write(src.join("conf/mod_sql_only.conf.dist"), "SqlOnly.Enable = 1\n").unwrap();

        let res = build_module_from_source(&src, &realm, None, None).unwrap();
        assert!(res.success);
        assert!(res.dll_path.is_none());
        let pkg = PathBuf::from(res.package_path.unwrap());
        assert!(pkg.join("sql/data/sql/db-world/init.sql").is_file());
        assert!(pkg.join("mod_sql_only.conf.dist").is_file());
        let pjson: serde_json::Value = serde_json::from_slice(&fs::read(pkg.join("plugin.json")).unwrap()).unwrap();
        assert_eq!(pjson["sql_only"], true);
        assert_eq!(pjson["sql_manifest"][0]["target_schema"], "world");
    }

    fn copy_tree(from: &Path, to: &Path) {
        fs::create_dir_all(to).unwrap();
        for entry in fs::read_dir(from).unwrap().flatten() {
            let target = to.join(entry.file_name());
            if entry.path().is_dir() {
                copy_tree(&entry.path(), &target);
            } else {
                fs::copy(entry.path(), &target).unwrap();
            }
        }
    }
}
