//! Installs the C++ compiler that plugins must be built with.
//!
//! A plugin loads only into a core built by the same MSVC, to the build number (it is part of the ABI
//! fingerprint). The core is built with the MSVC 14.44 toolset of the stable Visual Studio channel, so
//! the Manager installs exactly that: Microsoft's own Build Tools bootstrapper, downloaded from Microsoft
//! and checked to be signed by Microsoft, with the components preselected. The person accepts Microsoft's
//! terms in Microsoft's installer window; nothing is bundled or installed silently.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Serialize;

use crate::build_engine::{detect_toolchain_for, ToolchainStatus};
use crate::error::{Error, Result};

/// The stable-channel Build Tools bootstrapper (Visual Studio 18). Its MSVC 14.44 side-by-side toolset has
/// the same compiler build as the CI image the core is built on.
pub const BOOTSTRAPPER_URL: &str = "https://aka.ms/vs/18/stable/vs_buildtools.exe";

/// The toolset alone has no environment script; the core build tools and the Windows SDK complete it.
pub const COMPONENTS: [&str; 4] = [
    "Microsoft.VisualStudio.Component.VC.14.44.17.14.x86.x64",
    "Microsoft.VisualStudio.Component.VC.CoreBuildTools",
    "Microsoft.VisualStudio.Component.Windows11SDK.26100",
    "Microsoft.VisualStudio.Component.VC.CMake.Project",
];

#[derive(Debug, Clone, Serialize)]
pub struct MsvcSetupOutcome {
    /// The installer finished and the toolchain now matches the core.
    pub ready: bool,
    pub restart_required: bool,
    pub message: String,
    pub toolchain: ToolchainStatus,
}

/// An installed Visual Studio 18 Build Tools instance, which the installer modifies instead of adding a
/// second one.
fn existing_build_tools() -> Option<PathBuf> {
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    let vswhere = Path::new(&pf86).join("Microsoft Visual Studio").join("Installer").join("vswhere.exe");
    let mut cmd = Command::new(vswhere);
    cmd.args(["-products", "Microsoft.VisualStudio.Product.BuildTools", "-version", "[18.0,19.0)",
        "-property", "installationPath", "-utf8"]);
    hide_window(&mut cmd);
    let out = cmd.output().ok()?;
    String::from_utf8_lossy(&out.stdout).lines().map(str::trim).find(|l| !l.is_empty()).map(PathBuf::from)
        .filter(|p| p.is_dir())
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

const SCRIPT: &str = r#"param([string]$Dir, [string]$Url, [string]$InstallPath, [string]$Components, [switch]$NewInstance)
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
New-Item -ItemType Directory -Force -Path $Dir | Out-Null
$bt = Join-Path $Dir 'vs_buildtools.exe'
try { Invoke-WebRequest -UseBasicParsing -Uri $Url -OutFile $bt } catch { "RESULT=download-failed $($_.Exception.Message)"; exit 0 }
$sig = Get-AuthenticodeSignature -FilePath $bt
if ($sig.Status -ne 'Valid' -or $sig.SignerCertificate.Subject -notmatch 'O=Microsoft Corporation') {
  Remove-Item $bt -Force
  "RESULT=bad-signature $($sig.Status)"; exit 0
}
$a = @()
if ($InstallPath) { $InstallPath = $InstallPath.TrimEnd('\') }
if ($InstallPath -and $NewInstance) { $a += @('--installPath', ('"' + $InstallPath + '"')) }
elseif ($InstallPath) { $a += @('modify', '--installPath', ('"' + $InstallPath + '"')) }
$a += @('--wait', '--nocache')
foreach ($c in $Components.Split(',')) { $a += @('--add', $c) }
try { $p = Start-Process -FilePath $bt -ArgumentList $a -Wait -PassThru } catch { "RESULT=not-started $($_.Exception.Message)"; exit 0 }
"RESULT=exit $($p.ExitCode)"
"#;

/// Where the second, separate Build Tools instance goes when the existing one cannot supply the compiler.
fn separate_instance_dir() -> PathBuf {
    let pf86 = std::env::var("ProgramFiles(x86)").unwrap_or_else(|_| "C:\\Program Files (x86)".into());
    Path::new(&pf86).join("Microsoft Visual Studio").join("18").join("BuildTools-CoA")
}

/// Whether the installer finished but the compiler this core's SDK names is still missing. `modify --add` keeps
/// the toolset an existing instance already has, so an older instance stays on an older compiler build.
fn needs_separate_instance(modified_existing: bool, installed: bool, toolchain: &ToolchainStatus) -> bool {
    modified_existing && installed && !toolchain.ready && toolchain.required_cl_version.is_some()
}

fn build_powershell_args(
    script: &Path,
    bootstrapper_dir: &Path,
    install_path: &str,
    new_instance: bool,
) -> Vec<std::ffi::OsString> {
    use std::ffi::OsString;
    let mut args: Vec<OsString> = vec![
        "-NoProfile".into(),
        "-NonInteractive".into(),
        "-ExecutionPolicy".into(),
        "Bypass".into(),
        "-File".into(),
        script.as_os_str().to_os_string(),
        "-Dir".into(),
        bootstrapper_dir.as_os_str().to_os_string(),
        "-Url".into(),
        BOOTSTRAPPER_URL.into(),
        "-Components".into(),
        COMPONENTS.join(",").into(),
    ];
    let trimmed = install_path.trim();
    if !trimmed.is_empty() {
        args.push("-InstallPath".into());
        args.push(trimmed.into());
    }
    if new_instance {
        args.push("-NewInstance".into());
    }
    args
}

/// One run of Microsoft's installer: `(result line, stderr)`. With `new_instance` the instance is installed at
/// `install_path` as a separate one next to the existing Build Tools; otherwise `install_path` is modified.
fn run_installer(install_path: &str, new_instance: bool) -> Result<(String, String)> {
    let dir = std::env::temp_dir().join("coa-msvc-setup");
    std::fs::create_dir_all(&dir)?;
    let script = dir.join("install-build-tools.ps1");
    std::fs::write(&script, SCRIPT)?;
    let mut cmd = Command::new("powershell.exe");
    cmd.args(build_powershell_args(&script, &dir.join("bootstrapper"), install_path, new_instance));
    hide_window(&mut cmd);
    let out = cmd.output()?;
    let text = String::from_utf8_lossy(&out.stdout);
    let result = text.lines().find_map(|l| l.trim().strip_prefix("RESULT=")).unwrap_or("").to_string();
    Ok((result, String::from_utf8_lossy(&out.stderr).into_owned()))
}

/// Runs Microsoft's installer and reports whether plugins can now be built for `realm_root`'s core.
/// Blocks until the installer window is closed.
pub fn install_build_tools(realm_root: Option<&Path>) -> Result<MsvcSetupOutcome> {
    if !cfg!(windows) {
        return Err(Error::Invalid("The C++ Build Tools installer is only available on Windows.".into()));
    }
    let existing = existing_build_tools().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let (result, stderr) = run_installer(&existing, false)?;
    let (mut installed, mut restart, mut message) = interpret(&result, &stderr);
    let mut toolchain = detect_toolchain_for(realm_root);
    if needs_separate_instance(!existing.is_empty(), installed, &toolchain) {
        let target = separate_instance_dir().to_string_lossy().into_owned();
        let (result, stderr) = run_installer(&target, true)?;
        let second = interpret(&result, &stderr);
        installed = second.0;
        restart = restart || second.1;
        message = second.2;
        toolchain = detect_toolchain_for(realm_root);
    }
    let ready = installed && toolchain.ready;
    let message = if installed && !toolchain.ready {
        format!("The installer finished, but the compiler still does not match this core: {}", toolchain.diagnostic_message)
    } else {
        message
    };
    Ok(MsvcSetupOutcome { ready, restart_required: restart, message, toolchain })
}

/// (installed, restart required, message) for the script's result line.
fn interpret(result: &str, stderr: &str) -> (bool, bool, String) {
    let (kind, detail) = result.split_once(' ').unwrap_or((result, ""));
    match (kind, detail.trim()) {
        ("exit", "0") => (true, false, "Visual Studio Build Tools with MSVC 14.44 are installed.".into()),
        ("exit", "3010") => (true, true, "Visual Studio Build Tools are installed; Windows needs a restart before modules can be built.".into()),
        ("exit", "1602") | ("exit", "1223") => (false, false, "The installation was cancelled.".into()),
        ("exit", "8006") => (false, false, "Close Visual Studio and its installer, then try again.".into()),
        ("exit", "87") => (false, false, "The Visual Studio installer rejected its parameters (code 87). Check %TEMP%\\dd_bootstrapper_*.log for details.".into()),
        ("exit", code) => (false, false, format!("The Visual Studio installer stopped with code {code}.")),
        ("bad-signature", s) => (false, false, format!("The downloaded installer is not signed by Microsoft ({s}); it was deleted and not run.")),
        ("download-failed", why) => (false, false, format!("The Visual Studio installer could not be downloaded: {why}")),
        ("not-started", why) => (false, false, format!("The Visual Studio installer could not be started: {why}")),
        _ => (false, false, format!("The installer script failed: {}", stderr.lines().next().unwrap_or("no output"))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installer_results_are_explained() {
        assert!(interpret("exit 0", "").0);
        assert_eq!(interpret("exit 3010", "").1, true);
        assert!(!interpret("exit 1602", "").0);
        assert!(interpret("bad-signature NotSigned", "").2.contains("not signed by Microsoft"));
        assert!(interpret("", "boom").2.contains("boom"));
    }

    fn status(ready: bool, required: Option<&str>) -> ToolchainStatus {
        let mut t = detect_toolchain_for(None);
        t.ready = ready;
        t.required_cl_version = required.map(String::from);
        t
    }

    #[test]
    fn a_separate_instance_is_installed_only_when_the_existing_one_lacks_the_named_compiler() {
        assert!(needs_separate_instance(true, true, &status(false, Some("19.44.35230"))));
        assert!(!needs_separate_instance(true, true, &status(true, Some("19.44.35230"))));
        assert!(!needs_separate_instance(false, true, &status(false, Some("19.44.35230"))));
        assert!(!needs_separate_instance(true, false, &status(false, Some("19.44.35230"))));
        assert!(!needs_separate_instance(true, true, &status(false, None)));
    }

    #[test]
    fn the_components_name_the_pinned_toolset() {
        assert!(COMPONENTS.iter().any(|c| c.contains("VC.14.44")));
        assert!(BOOTSTRAPPER_URL.starts_with("https://aka.ms/vs/18/stable/"));
    }

    #[test]
    fn interactive_script_omits_norestart_and_trims_trailing_slash() {
        assert!(!SCRIPT.contains("--norestart"), "interactive UI mode rejects --norestart with exit code 87");
        assert!(SCRIPT.contains("TrimEnd('\\')"));
    }

    #[test]
    fn powershell_args_omit_empty_install_path() {
        let args = build_powershell_args(Path::new("s.ps1"), Path::new("bs"), "", false);
        assert!(!args.iter().any(|a| a == "-InstallPath"));
        assert!(!args.iter().any(|a| a == "-NewInstance"));

        let args = build_powershell_args(Path::new("s.ps1"), Path::new("bs"), "C:\\BT", true);
        assert!(args.windows(2).any(|w| w[0] == "-InstallPath" && w[1] == "C:\\BT"));
        assert!(args.iter().any(|a| a == "-NewInstance"));
    }

    #[test]
    fn exit_87_reports_parameter_error_and_log_hint() {
        let (installed, restart, msg) = interpret("exit 87", "");
        assert!(!installed);
        assert!(!restart);
        assert!(msg.contains("87") && msg.contains("dd_bootstrapper"));
    }
}
