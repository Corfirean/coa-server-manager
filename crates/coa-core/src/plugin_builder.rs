//! Linux side of the controlled build engine: modules are compiled inside the plugin builder image, the same
//! Docker image (pulled by digest) the core's plugin host and SDK were built in. It plays the part the pinned
//! MSVC toolset plays on Windows: a plugin built by another compiler, standard library or Boost gets another
//! ABI fingerprint, or loads and misbehaves.
//!
//! The image holds no sources. The staging folder, the SDK and every module source tree are mounted at their
//! own host paths, so the absolute paths CMake and Ninja record stay valid between builds (incremental
//! rebuilds keep working). The build runs as the folder owner, without network.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::build_engine::BuildErrorDiagnostic;
use crate::docker::{Call, Docker, Output};
use crate::error::{Error, Result};

/// Exit codes of the build script, the same meaning as the Windows runner's.
pub const EXIT_CONFIGURE: i32 = 102;
pub const EXIT_BUILD: i32 = 103;
/// `docker run` itself failed (image missing, mount refused, daemon gone).
pub const EXIT_DOCKER: i32 = 125;

const QUICK: Duration = Duration::from_secs(30);
const PULL: Duration = Duration::from_secs(3600);
/// SQUID with Dungeon Clear took 53 minutes on a slow PC with MSVC; leave room.
const BUILD: Duration = Duration::from_secs(4 * 3600);

/// Developer escape hatch: `COA_BUILDER=host` compiles with cmake/ninja/clang++ from PATH instead of the image.
/// The result is only loadable when the host toolchain is exactly the image's.
pub fn host_toolchain_requested() -> bool {
    std::env::var("COA_BUILDER").map(|v| v.eq_ignore_ascii_case("host")).unwrap_or(false)
}

fn sdk_json(sdk_cmake_dir: &Path) -> Option<serde_json::Value> {
    let path = [sdk_cmake_dir.join("sdk.json"), sdk_cmake_dir.join("..").join("sdk.json")].into_iter().find(|p| p.is_file())?;
    serde_json::from_slice(&fs::read(path).ok()?).ok()
}

/// The builder image the SDK was produced in (`name@sha256:...`), from its sdk.json.
pub fn builder_image(sdk_cmake_dir: &Path) -> Option<String> {
    sdk_json(sdk_cmake_dir)?.get("builderImage")?.as_str().filter(|s| !s.is_empty()).map(str::to_owned)
}

/// The compiler the SDK names (`Clang-21.1.8`), from its ABI inputs.
pub fn sdk_compiler(sdk_cmake_dir: &Path) -> Option<String> {
    sdk_json(sdk_cmake_dir)?
        .get("abiInputs")?
        .as_array()?
        .iter()
        .filter_map(|v| v.as_str())
        .find_map(|i| i.strip_prefix("compiler="))
        .map(str::to_owned)
}

/// Every symbol the host exports, from the SDK's lib/host-exports.txt (sorted). None for an SDK without the
/// list (Windows SDKs).
pub fn host_exports(sdk_cmake_dir: &Path) -> Option<Vec<String>> {
    let rel = sdk_json(sdk_cmake_dir)?.get("hostExports")?.as_str()?.to_owned();
    let root = sdk_cmake_dir.parent().unwrap_or(sdk_cmake_dir);
    let text = fs::read_to_string(root.join(rel)).ok()?;
    let mut names: Vec<String> = text.lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_owned).collect();
    names.sort_unstable();
    names.dedup();
    Some(names)
}

/// Whether the docker daemon answers, and whether the image is already on this computer.
pub fn image_status(d: &dyn Docker, image: &str) -> (bool, bool) {
    let daemon = d
        .run(&Call::new(&["version", "--format", "{{.Server.Version}}"], QUICK))
        .map(|o| o.ok())
        .unwrap_or(false);
    if !daemon {
        return (false, false);
    }
    let present = d.run(&Call::new(&["image", "inspect", image], QUICK)).map(|o| o.ok()).unwrap_or(false);
    (true, present)
}

/// Pulls the builder image when it is not on this computer yet (first build only, about 1.2 GB).
pub fn ensure_image(d: &dyn Docker, image: &str) -> Result<bool> {
    let (daemon, present) = image_status(d, image);
    if !daemon {
        return Err(Error::Invalid("[DOCKER_UNAVAILABLE] Docker is not running; modules are compiled in a Docker image.".into()));
    }
    if present {
        return Ok(false);
    }
    let o = d.run(&Call::new(&["pull", image], PULL))?;
    if !o.ok() {
        return Err(Error::Invalid(format!("[BUILDER_IMAGE_PULL] Could not download the module build image {image}: {}", o.text())));
    }
    Ok(true)
}

/// The `docker run` arguments of one build. `mounts` are read-only source folders; `staging` (sources, build
/// folder) is the only writable one.
pub fn run_args(image: &str, name: &str, owner: Option<&str>, staging: &Path, build_dir: &Path, sdk_cmake_dir: &Path, mounts: &[PathBuf], jobs: u32) -> Vec<String> {
    let p = |path: &Path| path.to_string_lossy().into_owned();
    let mut a: Vec<String> = ["run", "--rm", "--name", name, "--network", "none", "--env", "HOME=/tmp"].iter().map(|s| s.to_string()).collect();
    if let Some(o) = owner {
        a.extend(["--user".into(), o.into()]);
    }
    a.extend(["--volume".into(), format!("{}:{}", p(staging), p(staging))]);
    let sdk_root = sdk_cmake_dir.parent().unwrap_or(sdk_cmake_dir);
    let mut ro: BTreeSet<PathBuf> = mounts.iter().cloned().collect();
    ro.insert(sdk_root.to_path_buf());
    for m in ro.iter().filter(|m| !m.starts_with(staging)) {
        a.extend(["--volume".into(), format!("{}:{}:ro", p(m), p(m))]);
    }
    a.extend(["--workdir".into(), p(staging), image.to_string(), "sh".into(), "-c".into()]);
    a.push(format!(
        "cmake -G Ninja -S '{s}' -B '{b}' -DCMAKE_BUILD_TYPE=RelWithDebInfo -DCMAKE_CXX_COMPILER=clang++ -DCoAPluginSDK_DIR='{sdk}' || exit {EXIT_CONFIGURE}; \
         cmake --build '{b}' -- -j{jobs} || exit {EXIT_BUILD}",
        s = p(staging),
        b = p(build_dir),
        sdk = p(sdk_cmake_dir),
    ));
    a
}

/// Runs one build in the image. Returns the exit code (EXIT_* above, 0 on success) and the output.
pub fn run_build(d: &dyn Docker, args: &[String]) -> Result<(i32, Output)> {
    let call = Call { args: args.to_vec(), env: Vec::new(), stdin: None, timeout: BUILD };
    let o = d.run(&call)?;
    let code = o.code.unwrap_or(-1);
    Ok((code, o))
}

/// The same build without Docker (`COA_BUILDER=host`).
pub fn run_build_on_host(staging: &Path, build_dir: &Path, sdk_cmake_dir: &Path, jobs: u32) -> Result<(i32, String, String)> {
    use std::process::Command;
    let configure = Command::new("cmake")
        .args(["-G", "Ninja", "-S"]).arg(staging).arg("-B").arg(build_dir)
        .arg("-DCMAKE_BUILD_TYPE=RelWithDebInfo").arg("-DCMAKE_CXX_COMPILER=clang++")
        .arg(format!("-DCoAPluginSDK_DIR={}", sdk_cmake_dir.display()))
        .output()?;
    let mut out = String::from_utf8_lossy(&configure.stdout).into_owned();
    let mut err = String::from_utf8_lossy(&configure.stderr).into_owned();
    if !configure.status.success() {
        return Ok((EXIT_CONFIGURE, out, err));
    }
    let build = Command::new("cmake").arg("--build").arg(build_dir).args(["--", &format!("-j{jobs}")]).output()?;
    out.push_str(&String::from_utf8_lossy(&build.stdout));
    err.push_str(&String::from_utf8_lossy(&build.stderr));
    Ok((if build.status.success() { 0 } else { EXIT_BUILD }, out, err))
}

/// The folder owner as `uid:gid`, so files the build writes belong to the user.
#[cfg(unix)]
pub fn owner_of(path: &Path) -> Option<String> {
    use std::os::unix::fs::MetadataExt;
    let m = fs::metadata(path).ok()?;
    Some(format!("{}:{}", m.uid(), m.gid()))
}

#[cfg(not(unix))]
pub fn owner_of(_path: &Path) -> Option<String> {
    None
}

/// clang/lld diagnostics: `file:line:col: error: message` and `ld.lld: error: undefined symbol: X`.
pub fn parse_clang_errors(logs: &[String]) -> Vec<BuildErrorDiagnostic> {
    let mut out = Vec::new();
    for raw in logs {
        let line = raw.strip_prefix("[STDERR] ").unwrap_or(raw);
        if let Some(rest) = line.strip_prefix("ld.lld: error: ").or_else(|| line.split_once("/ld: ").map(|(_, r)| r)) {
            out.push(BuildErrorDiagnostic {
                file: "linker".into(),
                line: 0,
                error_code: if rest.contains("undefined") { "UNDEFINED_SYMBOL".into() } else { "LINKER_ERROR".into() },
                message: rest.trim().to_string(),
                explanation: None,
                resolution: None,
            });
            continue;
        }
        let Some(idx) = line.find(": error: ").or_else(|| line.find(": fatal error: ")) else { continue };
        let (left, right) = line.split_at(idx);
        let message = right.trim_start_matches(": fatal error: ").trim_start_matches(": error: ").trim().to_string();
        let mut parts = left.rsplitn(3, ':');
        let (col, ln, file) = (parts.next(), parts.next(), parts.next());
        let (file, line_no) = match (file, ln.and_then(|l| l.parse::<u32>().ok()), col.and_then(|c| c.parse::<u32>().ok())) {
            (Some(f), Some(l), Some(_)) => (f.to_string(), l),
            _ => (left.to_string(), 0),
        };
        out.push(BuildErrorDiagnostic { file, line: line_no, error_code: "CLANG_ERROR".into(), message, explanation: None, resolution: None });
    }
    out
}

/// Checks a freshly linked plugin the way the core's loader will: a shared object that exports CoaPluginQuery,
/// needs only the C/C++ runtimes, has no RPATH or text relocations, and leaves no symbol unresolved that the
/// host does not export. Returns the problems found (empty = loadable).
pub fn qualify(bytes: &[u8], host_exports: Option<&[String]>) -> Vec<BuildErrorDiagnostic> {
    let diag = |code: &str, message: String| BuildErrorDiagnostic {
        file: "plugin".into(),
        line: 0,
        error_code: code.into(),
        message,
        explanation: None,
        resolution: None,
    };
    let Some(d) = crate::elf::dynamic(bytes) else {
        return vec![diag("NOT_ELF", "The build produced no x86_64 ELF shared object.".into())];
    };
    let mut problems = Vec::new();
    if !d.shared_object {
        problems.push(diag("NOT_SHARED_OBJECT", "The build produced an executable, not a shared object.".into()));
    }
    if !d.defined.iter().any(|s| s == "CoaPluginQuery") {
        problems.push(diag("NO_QUERY_EXPORT", "The plugin does not export CoaPluginQuery.".into()));
    }
    for r in &d.refusals {
        problems.push(diag("LOADER_REFUSES", format!("The core would refuse this plugin: it {r}.")));
    }
    for n in d.needed.iter().filter(|n| !crate::elf::allowed_needed(n)) {
        problems.push(diag("FOREIGN_LIBRARY", format!("The plugin needs {n}; only the C/C++ runtimes are allowed (everything else comes from worldserver).")));
    }
    if let Some(host) = host_exports {
        let missing = crate::elf::missing_host_symbols(&d, host);
        if let Some(first) = missing.first() {
            problems.push(BuildErrorDiagnostic {
                explanation: Some("The module calls core functions this worldserver build does not contain.".into()),
                resolution: Some("The core must export them (or the module must stop using them); a newer core may have them.".into()),
                ..diag("MISSING_HOST_SYMBOLS", format!("{} symbol(s) not exported by worldserver, first: {first}; all: {}",
                    missing.len(), missing.iter().take(40).copied().collect::<Vec<_>>().join(" ")))
            });
        }
    }
    problems
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_args_mount_every_tree_at_its_own_path() {
        let a = run_args(
            "ghcr.io/corfirean/coa-plugin-builder@sha256:abc",
            "coa-build-1-x",
            Some("1000:1000"),
            Path::new("/srv/realm/.manager/build-cache/x"),
            Path::new("/srv/realm/.manager/build-cache/x/build"),
            Path::new("/srv/realm/.manager/sdk/0123/cmake"),
            &[PathBuf::from("/home/u/.cache/csm/src/mod-x"), PathBuf::from("/srv/realm/.manager/build-cache/x/src")],
            8,
        );
        let joined = a.join(" ");
        assert!(joined.contains("--network none"));
        assert!(joined.contains("--user 1000:1000"));
        assert!(joined.contains("/srv/realm/.manager/build-cache/x:/srv/realm/.manager/build-cache/x "));
        assert!(joined.contains("/home/u/.cache/csm/src/mod-x:/home/u/.cache/csm/src/mod-x:ro"));
        assert!(joined.contains("/srv/realm/.manager/sdk/0123:/srv/realm/.manager/sdk/0123:ro"));
        // A folder inside the writable staging mount is not mounted again read-only.
        assert!(!joined.contains("build-cache/x/src:ro"));
        assert!(a.last().unwrap().contains("exit 102") && a.last().unwrap().contains("-j8"));
    }

    #[test]
    fn clang_and_linker_errors_are_parsed() {
        let logs = vec![
            "/s/src/Foo.cpp:12:5: error: use of undeclared identifier 'sFoo'".to_string(),
            "[STDERR] ld.lld: error: undefined symbol: World::Bar()".to_string(),
            "/usr/bin/ld: /s/b/x.o: in function `f': undefined reference to `g'".to_string(),
            "ninja: build stopped: subcommand failed.".to_string(),
        ];
        let d = parse_clang_errors(&logs);
        assert_eq!(d.len(), 3);
        assert_eq!((d[0].file.as_str(), d[0].line), ("/s/src/Foo.cpp", 12));
        assert_eq!(d[1].error_code, "UNDEFINED_SYMBOL");
    }

    #[test]
    fn qualify_reports_what_the_loader_would_refuse() {
        let fp = "a".repeat(64);
        let so = crate::elf::tests::tiny_so(&format!("COAPLUGIN1|m|{fp}"), &["libstdc++.so.6", "libfmt.so.10"], true);
        let codes: Vec<String> = qualify(&so, Some(&[])).into_iter().map(|d| d.error_code).collect();
        assert!(codes.contains(&"LOADER_REFUSES".to_string()));
        assert!(codes.contains(&"FOREIGN_LIBRARY".to_string()));
        assert!(codes.contains(&"MISSING_HOST_SYMBOLS".to_string()));
        assert!(!codes.contains(&"NO_QUERY_EXPORT".to_string()));
        let ok = crate::elf::tests::tiny_so(&format!("COAPLUGIN1|m|{fp}"), &["libstdc++.so.6"], false);
        assert!(qualify(&ok, Some(&["_ZN5World8InstanceEv".to_string()])).is_empty());
    }
}
