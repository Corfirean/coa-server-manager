use crate::{fsx, Error, Result};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Default, Serialize, Deserialize)]
pub struct Graphics {
    pub dxvk_disabled: bool,
    pub enhancements_disabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DxvkStatus {
    pub vulkan_available: bool,
    pub vulkan_api_version: Option<String>,
    pub dxvk_present: bool,
    pub dxvk_disabled: bool,
    pub enhancements_present: bool,
    pub enhancements_disabled: bool,
}

#[cfg(windows)]
fn probe_vulkan() -> (bool, Option<String>) {
    use std::ffi::c_void;
    type HModule = *mut c_void;
    type FarProc = *const c_void;
    #[link(name = "kernel32")]
    extern "system" {
        fn LoadLibraryA(lp_lib_file_name: *const u8) -> HModule;
        fn GetProcAddress(h_module: HModule, lp_proc_name: *const u8) -> FarProc;
        fn FreeLibrary(h_lib_module: HModule) -> i32;
    }

    unsafe {
        let hmod = LoadLibraryA(b"vulkan-1.dll\0".as_ptr());
        if hmod.is_null() {
            return (false, None);
        }
        let enum_ver_ptr = GetProcAddress(hmod, b"vkEnumerateInstanceVersion\0".as_ptr());
        let create_inst_ptr = GetProcAddress(hmod, b"vkCreateInstance\0".as_ptr());
        let res = if !enum_ver_ptr.is_null() {
            let f: extern "system" fn(*mut u32) -> i32 = std::mem::transmute(enum_ver_ptr);
            let mut ver: u32 = 0;
            if f(&mut ver) == 0 && ver != 0 {
                let major = (ver >> 22) & 0x7f;
                let minor = (ver >> 12) & 0x3ff;
                let patch = ver & 0xfff;
                (true, Some(format!("{major}.{minor}.{patch}")))
            } else {
                (!create_inst_ptr.is_null(), create_inst_ptr.is_null().then_some(String::new()).and(None).or_else(|| (!create_inst_ptr.is_null()).then(|| "1.0".to_string())))
            }
        } else if !create_inst_ptr.is_null() {
            (true, Some("1.0".to_string()))
        } else {
            (false, None)
        };
        FreeLibrary(hmod);
        res
    }
}

#[cfg(not(windows))]
fn probe_vulkan() -> (bool, Option<String>) {
    (false, None)
}

pub fn dxvk_status(client: &Path) -> Result<DxvkStatus> {
    let state = status(client)?;
    let (vulkan_available, vulkan_api_version) = probe_vulkan();
    let dxvk_present =
        client.join("d3d9.dll").is_file() || client.join("d3d9.dll.DISABLED").is_file();
    let enhancements_present =
        client.join("dxgi.dll").is_file() || client.join("dxgi.dll.DISABLED").is_file();
    Ok(DxvkStatus {
        vulkan_available,
        vulkan_api_version,
        dxvk_present,
        dxvk_disabled: state.dxvk_disabled,
        enhancements_present,
        enhancements_disabled: state.enhancements_disabled,
    })
}

fn preferences(client: &Path) -> Result<Option<Graphics>> {
    match fs::read(client.join(".coa-manager/graphics.json")) {
        Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

pub fn status(client: &Path) -> Result<Graphics> {
    let saved = preferences(client)?.unwrap_or_default();
    let actual = |name: &str, remembered: bool| -> Result<bool> {
        let active = client.join(name).is_file();
        let inactive = client.join(format!("{name}.DISABLED")).is_file();
        if active && inactive {
            return Err(Error::Invalid(
                "Both enabled and disabled renderer files exist.".into(),
            ));
        }
        Ok(inactive || (!active && remembered))
    };
    Ok(Graphics {
        dxvk_disabled: actual("d3d9.dll", saved.dxvk_disabled)?,
        enhancements_disabled: actual("dxgi.dll", saved.enhancements_disabled)?,
    })
}

pub fn disabled(client: &Path, path: &str) -> Result<bool> {
    let name = path.to_ascii_lowercase();
    if !matches!(name.as_str(), "d3d9.dll" | "dxgi.dll") {
        return Ok(false);
    }
    let state = status(client)?;
    Ok(if name == "d3d9.dll" {
        state.dxvk_disabled
    } else {
        state.enhancements_disabled
    })
}

pub fn set(client: &Path, name: &str, disabled: bool) -> Result<Graphics> {
    if !matches!(name, "d3d9.dll" | "dxgi.dll") {
        return Err(Error::Invalid("Unknown graphics setting.".into()));
    }
    if crate::client::is_running(client) {
        return Err(Error::Invalid(
            "Close the game before changing graphics settings.".into(),
        ));
    }
    let active = fsx::safe_join(client, name)?;
    let inactive = fsx::safe_join(client, &format!("{name}.DISABLED"))?;
    if active.exists() && inactive.exists() {
        return Err(Error::Invalid("Both enabled and disabled renderer files exist. Resolve the conflict before changing graphics settings.".into()));
    }
    let mut state = status(client)?;
    if name == "d3d9.dll" {
        state.dxvk_disabled = disabled;
    } else {
        state.enhancements_disabled = disabled;
    }
    let (source, target) = if disabled {
        (&active, &inactive)
    } else {
        (&inactive, &active)
    };
    // The no-clobber link also preserves an existing destination if another app changes the setting.
    if source.is_file() {
        if let Err(error) = fs::hard_link(source, target) {
            if error.kind() == std::io::ErrorKind::AlreadyExists {
                return Err(error.into());
            }
            let mut output = fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(target)?;
            let copied = std::fs::File::open(source)
                .and_then(|mut input| std::io::copy(&mut input, &mut output))
                .and_then(|_| output.sync_all());
            drop(output);
            if let Err(error) = copied {
                let _ = fs::remove_file(target);
                return Err(error.into());
            }
        }
        if let Err(error) = fs::remove_file(source) {
            let _ = fs::remove_file(target);
            return Err(error.into());
        }
    }
    fsx::atomic_write_json(&client.join(".coa-manager/graphics.json"), &state)?;
    Ok(state)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn toggles_preserve_bytes_and_refuse_conflicts() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("d3d9.dll"), b"custom renderer").unwrap();
        assert!(set(root, "d3d9.dll", true).unwrap().dxvk_disabled);
        assert!(!root.join("d3d9.dll").exists());
        assert_eq!(
            fs::read(root.join("d3d9.dll.DISABLED")).unwrap(),
            b"custom renderer"
        );
        assert!(!set(root, "d3d9.dll", false).unwrap().dxvk_disabled);
        fs::write(root.join("d3d9.dll.DISABLED"), b"other").unwrap();
        assert!(set(root, "d3d9.dll", false).is_err());
        assert_eq!(fs::read(root.join("d3d9.dll")).unwrap(), b"custom renderer");
        assert_eq!(fs::read(root.join("d3d9.dll.DISABLED")).unwrap(), b"other");
    }

    #[test]
    fn remembers_missing_wrapper_and_imports_launcher_marker() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        assert!(set(root, "d3d9.dll", true).unwrap().dxvk_disabled);
        assert!(disabled(root, "d3d9.dll").unwrap());
        fs::write(root.join("dxgi.dll.DISABLED"), b"launcher disabled").unwrap();
        assert!(disabled(root, "dxgi.dll").unwrap());
        assert!(!disabled(root, "Data/d3d9.dll").unwrap());
    }

    #[test]
    fn dxvk_status_reports_presence_and_disabled_flags() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("d3d9.dll"), b"dxvk").unwrap();
        fs::write(root.join("dxgi.dll.DISABLED"), b"dxgi").unwrap();
        let st = dxvk_status(root).unwrap();
        assert!(st.dxvk_present);
        assert!(!st.dxvk_disabled);
        assert!(st.enhancements_present);
        assert!(st.enhancements_disabled);
    }
}
