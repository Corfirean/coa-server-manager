//! Reads Linux plugin images (ELF64 little-endian, x86_64) from their bytes only: the `.coapl` section
//! with the ABI mark, the libraries a shared object needs and the symbols it leaves to the host.
//! The Linux counterpart of the PE reading in `provenance.rs`; the core's loader
//! (`worldserver/Plugins/PluginElf.h`) applies the same rules before `dlopen`.

const SHT_DYNSYM: u32 = 11;
const SHT_DYNAMIC: u32 = 6;
const SHT_NOBITS: u32 = 8;
const SHT_GNU_VERNEED: u32 = 0x6fff_fffe;
const SHT_GNU_VERSYM: u32 = 0x6fff_ffff;
const SHN_UNDEF: u16 = 0;
const STB_GLOBAL: u8 = 1;
const DT_NULL: i64 = 0;
const DT_NEEDED: i64 = 1;
const DT_RPATH: i64 = 15;
const DT_RUNPATH: i64 = 29;
const DT_TEXTREL: i64 = 22;
const DT_FLAGS: i64 = 30;
const DF_TEXTREL: u64 = 0x4;
const ET_DYN: u16 = 3;
const ET_EXEC: u16 = 2;
const EM_X86_64: u16 = 62;

/// True when the bytes start like an ELF image.
pub fn is_elf(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\x7fELF")
}

struct Image<'a> {
    bytes: &'a [u8],
    e_type: u16,
    sections: Vec<Section>,
    names: Option<usize>,
}

#[derive(Clone, Copy)]
struct Section {
    name: u32,
    kind: u32,
    offset: u64,
    size: u64,
    link: u32,
    entsize: u64,
}

fn u16_at(b: &[u8], o: usize) -> Option<u16> {
    b.get(o..o.checked_add(2)?).map(|s| u16::from_le_bytes([s[0], s[1]]))
}
fn u32_at(b: &[u8], o: usize) -> Option<u32> {
    b.get(o..o.checked_add(4)?).map(|s| u32::from_le_bytes(s.try_into().unwrap()))
}
fn u64_at(b: &[u8], o: usize) -> Option<u64> {
    b.get(o..o.checked_add(8)?).map(|s| u64::from_le_bytes(s.try_into().unwrap()))
}

impl<'a> Image<'a> {
    fn parse(bytes: &'a [u8]) -> Option<Self> {
        if !is_elf(bytes) || bytes.get(4) != Some(&2) || bytes.get(5) != Some(&1) {
            return None; // not ELF64 little-endian
        }
        let e_type = u16_at(bytes, 16)?;
        if u16_at(bytes, 18)? != EM_X86_64 {
            return None;
        }
        let shoff = u64_at(bytes, 0x28)? as usize;
        let shentsize = u16_at(bytes, 0x3A)? as usize;
        let shnum = u16_at(bytes, 0x3C)? as usize;
        let shstrndx = u16_at(bytes, 0x3E)? as usize;
        if shentsize != 64 {
            return None;
        }
        let mut sections = Vec::with_capacity(shnum.min(4096));
        for i in 0..shnum.min(4096) {
            let at = shoff.checked_add(i.checked_mul(64)?)?;
            sections.push(Section {
                name: u32_at(bytes, at)?,
                kind: u32_at(bytes, at + 4)?,
                offset: u64_at(bytes, at + 0x18)?,
                size: u64_at(bytes, at + 0x20)?,
                link: u32_at(bytes, at + 0x28)?,
                entsize: u64_at(bytes, at + 0x38)?,
            });
        }
        let names = (shstrndx < sections.len()).then_some(shstrndx);
        Some(Image { bytes, e_type, sections, names })
    }

    fn data(&self, s: &Section) -> Option<&'a [u8]> {
        if s.kind == SHT_NOBITS {
            return None;
        }
        let start = usize::try_from(s.offset).ok()?;
        self.bytes.get(start..start.checked_add(usize::try_from(s.size).ok()?)?)
    }

    fn string(table: &[u8], index: usize) -> Option<&str> {
        let tail = table.get(index..)?;
        let end = tail.iter().position(|&c| c == 0)?;
        std::str::from_utf8(&tail[..end]).ok()
    }

    fn section_named(&self, wanted: &str) -> Option<&Section> {
        let names = self.data(self.sections.get(self.names?)?)?;
        self.sections.iter().find(|s| Self::string(names, s.name as usize) == Some(wanted))
    }

    fn linked(&self, s: &Section) -> Option<&'a [u8]> {
        self.data(self.sections.get(s.link as usize)?)
    }
}

/// The contents of section `name`, up to the first NUL.
pub fn section_text(bytes: &[u8], name: &str) -> Option<String> {
    let image = Image::parse(bytes)?;
    let data = image.data(image.section_named(name)?)?;
    let end = data.iter().position(|&c| c == 0).unwrap_or(data.len());
    std::str::from_utf8(&data[..end]).ok().map(str::to_owned)
}

/// What the dynamic section and the dynamic symbol table of a shared object say.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Dynamic {
    pub shared_object: bool,
    /// DT_NEEDED sonames, in file order.
    pub needed: Vec<String>,
    /// Undefined, non-weak global symbols (sorted, unique): what the object needs from the process.
    pub undefined: Vec<String>,
    /// Those of `undefined` bound by symbol version to an allowed runtime library (GLIBCXX_*, GLIBC_*,
    /// CXXABI_*, GCC_*): the loader takes them from that library, not from worldserver.
    pub runtime: Vec<String>,
    /// Defined global/weak symbols (sorted, unique): what it offers.
    pub defined: Vec<String>,
    /// Reasons the core's loader refuses such an image (RPATH, text relocations).
    pub refusals: Vec<String>,
}

pub fn dynamic(bytes: &[u8]) -> Option<Dynamic> {
    let image = Image::parse(bytes)?;
    let mut out = Dynamic { shared_object: image.e_type == ET_DYN, ..Default::default() };
    if image.e_type != ET_DYN && image.e_type != ET_EXEC {
        return None;
    }
    if let Some(dynsec) = image.sections.iter().find(|s| s.kind == SHT_DYNAMIC) {
        let (data, strings) = (image.data(dynsec)?, image.linked(dynsec)?);
        for entry in data.chunks_exact(16) {
            let tag = i64::from_le_bytes(entry[..8].try_into().unwrap());
            let value = u64::from_le_bytes(entry[8..].try_into().unwrap());
            match tag {
                DT_NULL => break,
                DT_NEEDED => out.needed.push(Image::string(strings, value as usize)?.to_owned()),
                DT_RPATH | DT_RUNPATH => out.refusals.push("carries an RPATH/RUNPATH".into()),
                DT_TEXTREL => out.refusals.push("has text relocations (not built with -fPIC)".into()),
                DT_FLAGS if value & DF_TEXTREL != 0 => out.refusals.push("has text relocations (not built with -fPIC)".into()),
                _ => {}
            }
        }
    }
    if let Some(symtab) = image.sections.iter().find(|s| s.kind == SHT_DYNSYM) {
        if symtab.entsize != 24 {
            return None;
        }
        let (data, strings) = (image.data(symtab)?, image.linked(symtab)?);
        let versions = runtime_versions(&image);
        let versym = image.sections.iter().find(|s| s.kind == SHT_GNU_VERSYM).and_then(|s| image.data(s));
        for (i, sym) in data.chunks_exact(24).enumerate().skip(1) {
            let name = Image::string(strings, u32::from_le_bytes(sym[..4].try_into().unwrap()) as usize)?;
            if name.is_empty() {
                continue;
            }
            let bind = sym[4] >> 4;
            let shndx = u16::from_le_bytes([sym[6], sym[7]]);
            if shndx == SHN_UNDEF {
                if bind == STB_GLOBAL {
                    out.undefined.push(name.to_owned());
                    let version = versym.and_then(|v| u16_at(v, i * 2)).map(|v| v & 0x7fff).unwrap_or(0);
                    if version >= 2 && versions.contains(&version) {
                        out.runtime.push(name.to_owned());
                    }
                }
            } else if bind == STB_GLOBAL || bind == 2 {
                out.defined.push(name.to_owned());
            }
        }
    }
    for list in [&mut out.undefined, &mut out.runtime, &mut out.defined] {
        list.sort_unstable();
        list.dedup();
    }
    Some(out)
}

/// Version indexes (as used in `.gnu.version`) that `.gnu.version_r` ties to an allowed runtime library.
fn runtime_versions(image: &Image) -> Vec<u16> {
    let mut out = Vec::new();
    let Some(sec) = image.sections.iter().find(|s| s.kind == SHT_GNU_VERNEED) else { return out };
    let (Some(data), Some(strings)) = (image.data(sec), image.linked(sec)) else { return out };
    let mut at = 0usize;
    for _ in 0..256 {
        let (Some(cnt), Some(file), Some(aux), Some(next)) =
            (u16_at(data, at + 2), u32_at(data, at + 4), u32_at(data, at + 8), u32_at(data, at + 12))
        else { break };
        let allowed = Image::string(strings, file as usize).is_some_and(allowed_needed);
        let mut a = at + aux as usize;
        for _ in 0..cnt.min(1024) {
            let (Some(other), Some(anext)) = (u16_at(data, a + 6), u32_at(data, a + 12)) else { break };
            if allowed {
                out.push(other & 0x7fff);
            }
            if anext == 0 {
                break;
            }
            a += anext as usize;
        }
        if next == 0 {
            break;
        }
        at += next as usize;
    }
    out
}

/// Libraries a plugin may need besides the process: the C/C++ runtimes worldserver itself loads.
/// Same list as the core's `Elf::IsAllowedNeeded`.
pub fn allowed_needed(soname: &str) -> bool {
    matches!(
        soname,
        "libstdc++.so.6"
            | "libm.so.6"
            | "libgcc_s.so.1"
            | "libc.so.6"
            | "ld-linux-x86-64.so.2"
            | "libpthread.so.0"
            | "libdl.so.2"
            | "librt.so.1"
            // The OpenSSL worldserver itself runs with (Playerbot Characters talks HTTPS).
            | "libssl.so.3"
            | "libcrypto.so.3"
    )
}

/// Undefined symbols of a plugin that neither the host exports nor a runtime library provides by
/// name convention (libc/libstdc++ symbols carry a version and are left to the loader). `host` is the
/// SDK's sorted `lib/host-exports.txt`.
pub fn missing_host_symbols<'a>(plugin: &'a Dynamic, host: &[String]) -> Vec<&'a str> {
    plugin
        .undefined
        .iter()
        .filter(|s| host.binary_search(s).is_err())
        .filter(|s| plugin.runtime.binary_search(s).is_err())
        .filter(|s| !is_runtime_symbol(s))
        .map(String::as_str)
        .collect()
}

/// Symbols the C and C++ runtimes provide: plain C names and the std/ABI namespaces. A plugin's
/// references to the core are C++ names in other namespaces (or extern "C" names of the plugin API,
/// which the host exports and are therefore in `host`).
fn is_runtime_symbol(name: &str) -> bool {
    !name.starts_with("_Z")
        || name.starts_with("_ZNSt")
        || name.starts_with("_ZSt")
        || name.starts_with("_ZNKSt")
        || name.starts_with("_ZNKRSt")
        || name.starts_with("_ZNKOSt")
        || name.starts_with("_ZNRSt")
        || name.starts_with("_ZNOSt")
        || name.starts_with("_ZTISt")
        || name.starts_with("_ZTVSt")
        || name.starts_with("_ZTSSt")
        || name.starts_with("_ZN9__gnu_cxx")
        || name.starts_with("_ZN10__cxxabiv1")
        || name.starts_with("_ZTVN10__cxxabiv1")
        || name.starts_with("_Znw")
        || name.starts_with("_Zna")
        || name.starts_with("_Zdl")
        || name.starts_with("_Zda")
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A minimal ELF64 shared object: section names, a `.coapl` section, a dynamic string table, a
    /// dynamic symbol table (one undefined, one defined symbol) and a dynamic section.
    pub(crate) fn tiny_so(coapl: &str, needed: &[&str], rpath: bool) -> Vec<u8> {
        let name_off = |n: &str| -> u32 {
            let hay = b"\0.shstrtab\0.coapl\0.dynstr\0.dynsym\0.dynamic\0";
            let needle = format!("{n}\0");
            hay.windows(needle.len()).position(|w| w == needle.as_bytes()).unwrap() as u32
        };
        let mut dynstr = vec![0u8];
        let mut add = |s: &str| -> u32 {
            let at = dynstr.len() as u32;
            dynstr.extend_from_slice(s.as_bytes());
            dynstr.push(0);
            at
        };
        let needed_off: Vec<u32> = needed.iter().map(|n| add(n)).collect();
        let undef = add("_ZN5World8InstanceEv");
        let def = add("CoaPluginQuery");
        let mut dynsym = vec![0u8; 24];
        let mut sym = |name: u32, shndx: u16| {
            let mut e = vec![0u8; 24];
            e[..4].copy_from_slice(&name.to_le_bytes());
            e[4] = (STB_GLOBAL << 4) | 2;
            e[6..8].copy_from_slice(&shndx.to_le_bytes());
            dynsym.extend(e);
        };
        sym(undef, SHN_UNDEF);
        sym(def, 5);
        let mut dynamic = Vec::new();
        for off in &needed_off {
            dynamic.extend(DT_NEEDED.to_le_bytes());
            dynamic.extend((*off as u64).to_le_bytes());
        }
        if rpath {
            dynamic.extend(DT_RUNPATH.to_le_bytes());
            dynamic.extend(0u64.to_le_bytes());
        }
        dynamic.extend([0u8; 16]);
        let mut coapl_data = coapl.as_bytes().to_vec();
        coapl_data.push(0);

        let mut file = vec![0u8; 64];
        let blobs: Vec<(&str, u32, Vec<u8>, u32, u64)> = vec![
            (".shstrtab", 3, b"\0.shstrtab\0.coapl\0.dynstr\0.dynsym\0.dynamic\0".to_vec(), 0, 0),
            (".coapl", 1, coapl_data, 0, 0),
            (".dynstr", 3, dynstr, 0, 0),
            (".dynsym", SHT_DYNSYM, dynsym, 3, 24),
            (".dynamic", SHT_DYNAMIC, dynamic, 3, 16),
        ];
        let mut headers = vec![[0u8; 64]];
        for (name, kind, data, link, entsize) in blobs {
            let offset = file.len() as u64;
            file.extend(&data);
            let mut h = [0u8; 64];
            h[..4].copy_from_slice(&name_off(name).to_le_bytes());
            h[4..8].copy_from_slice(&kind.to_le_bytes());
            h[0x18..0x20].copy_from_slice(&offset.to_le_bytes());
            h[0x20..0x28].copy_from_slice(&(data.len() as u64).to_le_bytes());
            h[0x28..0x2C].copy_from_slice(&link.to_le_bytes());
            h[0x38..0x40].copy_from_slice(&entsize.to_le_bytes());
            headers.push(h);
        }
        let shoff = file.len() as u64;
        for h in &headers {
            file.extend(h);
        }
        file[..4].copy_from_slice(b"\x7fELF");
        file[4] = 2;
        file[5] = 1;
        file[6] = 1;
        file[16..18].copy_from_slice(&ET_DYN.to_le_bytes());
        file[18..20].copy_from_slice(&EM_X86_64.to_le_bytes());
        file[0x28..0x30].copy_from_slice(&shoff.to_le_bytes());
        file[0x3A..0x3C].copy_from_slice(&64u16.to_le_bytes());
        file[0x3C..0x3E].copy_from_slice(&(headers.len() as u16).to_le_bytes());
        file[0x3E..0x40].copy_from_slice(&1u16.to_le_bytes());
        file
    }

    #[test]
    fn reads_the_mark_needed_libraries_and_symbols() {
        let fp = "a".repeat(64);
        let so = tiny_so(&format!("COAPLUGIN1|companions|{fp}"), &["libstdc++.so.6", "libc.so.6"], false);
        assert_eq!(section_text(&so, ".coapl").as_deref(), Some(format!("COAPLUGIN1|companions|{fp}").as_str()));
        let d = dynamic(&so).unwrap();
        assert!(d.shared_object);
        assert_eq!(d.needed, vec!["libstdc++.so.6", "libc.so.6"]);
        assert_eq!(d.undefined, vec!["_ZN5World8InstanceEv"]);
        assert_eq!(d.defined, vec!["CoaPluginQuery"]);
        assert!(d.refusals.is_empty());
        assert!(d.needed.iter().all(|n| allowed_needed(n)));
        assert_eq!(missing_host_symbols(&d, &[]), vec!["_ZN5World8InstanceEv"]);
        assert!(missing_host_symbols(&d, &["_ZN5World8InstanceEv".to_owned()]).is_empty());
    }

    #[test]
    fn refuses_rpath_and_garbage_without_panicking() {
        let so = tiny_so("COAPLUGIN1|x|y", &["libboost_thread.so.1.90.0"], true);
        let d = dynamic(&so).unwrap();
        assert_eq!(d.refusals, vec!["carries an RPATH/RUNPATH"]);
        assert!(!allowed_needed(&d.needed[0]));
        assert!(dynamic(b"not elf").is_none());
        for cut in 0..so.len() {
            let _ = dynamic(&so[..cut]);
            let _ = section_text(&so[..cut], ".coapl");
        }
    }

    #[test]
    fn runtime_symbols_are_not_reported_missing() {
        for s in ["memcpy", "_ZNSt6thread6detachEv", "_Znwm", "_ZdlPv", "__cxa_throw", "_ZTVN10__cxxabiv117__class_type_infoE"] {
            assert!(is_runtime_symbol(s), "{s}");
        }
        assert!(!is_runtime_symbol("_ZN5World8InstanceEv"));
        // Ref-qualified std members (`str() const&`), as libstdc++ 16 / clang emit them.
        assert!(is_runtime_symbol("_ZNKRSt7__cxx1115basic_stringbufIcSt11char_traitsIcESaIcEE3strEv"));
    }

    #[test]
    fn a_symbol_versioned_by_a_runtime_library_is_not_reported_missing() {
        let plugin = Dynamic {
            undefined: vec!["_ZN5World8InstanceEv".into(), "_ZN9__odd_rt3fooEv".into()],
            runtime: vec!["_ZN9__odd_rt3fooEv".into()],
            ..Default::default()
        };
        assert_eq!(missing_host_symbols(&plugin, &[]), vec!["_ZN5World8InstanceEv"]);
    }
}
