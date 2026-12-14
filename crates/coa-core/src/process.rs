//! Process identity and observation. A process belongs to an installation only if its executable path and
//! creation time say so; a bare PID or an image name is never trusted.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::fsx;
use crate::layout::Ports;

/// Same shape as the repack's own `.state/<name>.json`, so records are interchangeable with its scripts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProcessIdentity {
    pub pid: u32,
    pub exe: String,
    /// When the process was created, in 100 ns ticks. Windows: FILETIME (since 1601). Linux: since boot (start time
    /// of `/proc/<pid>/stat`), so a record names the process only until the next reboot.
    pub created: u64,
}

impl ProcessIdentity {
    pub fn same_as(&self, other: &ProcessIdentity) -> bool {
        self.pid == other.pid && self.created == other.created && same_exe(&self.exe, &other.exe)
    }
}

/// Executable paths compare without case on Windows only; Linux paths are case-sensitive.
fn same_exe(a: &str, b: &str) -> bool {
    if cfg!(windows) {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// A path as the system reports process images: backslashes on Windows, unchanged elsewhere.
fn native_path(p: &Path) -> String {
    let s = p.to_string_lossy();
    if cfg!(windows) {
        s.replace('/', "\\")
    } else {
        s.into_owned()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceState {
    Stopped,
    Starting,
    Running,
    Stopping,
    Crashed,
    Updating,
    Unknown,
}

#[derive(Debug, Clone, Serialize)]
pub struct PortConflict {
    pub port: u16,
    pub pid: u32,
    pub exe: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ServiceStatus {
    pub name: &'static str,
    pub state: ServiceState,
    pub pid: Option<u32>,
    pub port: u16,
    /// Our process is the one listening on the port.
    pub port_ready: bool,
    /// Something else is listening on our port.
    pub conflict: Option<PortConflict>,
    /// Seconds since the process started.
    pub uptime_secs: Option<u64>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Observed {
    pub mysql: ServiceStatus,
    pub auth: ServiceStatus,
    pub world: ServiceStatus,
    pub secondary_world: Option<ServiceStatus>,
    /// The Warcraft Reborn world that starts together with Conquest of Azeroth.
    #[serde(default)]
    pub reborn_world: Option<ServiceStatus>,
}

impl Observed {
    /// The worlds that run next to the primary one.
    pub fn extra_worlds(&self) -> impl Iterator<Item = &ServiceStatus> {
        self.secondary_world.iter().chain(self.reborn_world.iter())
    }
}

pub fn read_state_record(root: &Path, name: &str) -> Option<ProcessIdentity> {
    fsx::read_json(&root.join(".state").join(format!("{name}.json"))).ok()
}

#[cfg(windows)]
mod sys {
    use super::ProcessIdentity;
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::NetworkManagement::IpHelper::GetExtendedTcpTable;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    fn ft(f: FILETIME) -> u64 {
        ((f.dwHighDateTime as u64) << 32) | f.dwLowDateTime as u64
    }

    pub fn identity(pid: u32) -> Option<ProcessIdentity> {
        unsafe {
            let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
            if h.is_null() {
                return None;
            }
            let mut buf = vec![0u16; 32768];
            let mut size = buf.len() as u32;
            let ok_name = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut size);
            let (mut c, mut e, mut k, mut u) = (
                std::mem::zeroed(),
                std::mem::zeroed(),
                std::mem::zeroed(),
                std::mem::zeroed(),
            );
            let ok_time = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u);
            CloseHandle(h);
            if ok_name == 0 || ok_time == 0 || ft(e) != 0 {
                return None;
            }
            Some(ProcessIdentity {
                pid,
                exe: String::from_utf16_lossy(&buf[..size as usize]),
                created: ft(c),
            })
        }
    }

    pub fn all_pids() -> Vec<u32> {
        let mut out = Vec::new();
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            let mut more = Process32FirstW(snap, &mut entry);
            while more != 0 {
                out.push(entry.th32ProcessID);
                more = Process32NextW(snap, &mut entry);
            }
            CloseHandle(snap);
        }
        out
    }

    pub fn now_filetime() -> u64 {
        unsafe {
            let mut f: FILETIME = std::mem::zeroed();
            GetSystemTimeAsFileTime(&mut f);
            ft(f)
        }
    }

    fn table(af: u32) -> Vec<u8> {
        const TCP_TABLE_OWNER_PID_LISTENER: i32 = 3;
        let mut size = 0u32;
        let mut buf: Vec<u8> = Vec::new();
        for _ in 0..4 {
            let code = unsafe {
                GetExtendedTcpTable(
                    if buf.is_empty() {
                        std::ptr::null_mut()
                    } else {
                        buf.as_mut_ptr().cast()
                    },
                    &mut size,
                    0,
                    af,
                    TCP_TABLE_OWNER_PID_LISTENER,
                    0,
                )
            };
            match code {
                0 => return buf,
                122 => buf = vec![0u8; size as usize + 1024],
                _ => return Vec::new(),
            }
        }
        Vec::new()
    }

    /// Every TCP listener with its bind address class, IPv4 and IPv6.
    pub fn listeners_detailed() -> Vec<super::Listener> {
        let mut out = Vec::new();
        let u32_at = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let v4 = table(2);
        if v4.len() >= 4 {
            for i in 0..u32_at(&v4, 0) as usize {
                let o = 4 + 24 * i;
                if o + 24 > v4.len() {
                    break;
                }
                let addr = u32_at(&v4, o + 4).to_le_bytes(); // network order bytes
                out.push(super::Listener {
                    port: u16::from_be((u32_at(&v4, o + 8) & 0xFFFF) as u16),
                    pid: u32_at(&v4, o + 20),
                    loopback_only: addr[0] == 127,
                });
            }
        }
        let v6 = table(23);
        if v6.len() >= 4 {
            for i in 0..u32_at(&v6, 0) as usize {
                let o = 4 + 56 * i;
                if o + 56 > v6.len() {
                    break;
                }
                let a = &v6[o..o + 16];
                let loopback = a[..15].iter().all(|b| *b == 0) && a[15] == 1;
                out.push(super::Listener {
                    port: u16::from_be((u32_at(&v6, o + 20) & 0xFFFF) as u16),
                    pid: u32_at(&v6, o + 52),
                    loopback_only: loopback,
                });
            }
        }
        out
    }

    /// (port, owning pid) for every TCP listener, IPv4 and IPv6.
    pub fn listeners() -> Vec<(u16, u32)> {
        let mut out = Vec::new();
        let u32_at = |b: &[u8], o: usize| u32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let v4 = table(2);
        if v4.len() >= 4 {
            let n = u32_at(&v4, 0) as usize;
            for i in 0..n {
                let o = 4 + 24 * i;
                if o + 24 > v4.len() {
                    break;
                }
                out.push((
                    u16::from_be((u32_at(&v4, o + 8) & 0xFFFF) as u16),
                    u32_at(&v4, o + 20),
                ));
            }
        }
        let v6 = table(23);
        if v6.len() >= 4 {
            let n = u32_at(&v6, 0) as usize;
            for i in 0..n {
                let o = 4 + 56 * i;
                if o + 56 > v6.len() {
                    break;
                }
                out.push((
                    u16::from_be((u32_at(&v6, o + 20) & 0xFFFF) as u16),
                    u32_at(&v6, o + 52),
                ));
            }
        }
        out
    }
}

/// Linux: everything is read from `/proc`. A process another user owns may be unreadable; it then has no identity,
/// exactly as on Windows when `OpenProcess` is refused.
#[cfg(not(windows))]
mod sys {
    use super::ProcessIdentity;
    use std::collections::HashMap;
    use std::fs;
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    /// 100 ns units, the unit of [`ProcessIdentity::created`] on every platform.
    const TICKS_PER_SEC: u64 = 10_000_000;

    fn clock_ticks_per_sec() -> u64 {
        let t = unsafe { libc::sysconf(libc::_SC_CLK_TCK) };
        if t > 0 {
            t as u64
        } else {
            100
        }
    }

    /// Field 22 of `/proc/<pid>/stat`: start time in clock ticks after boot. Field 2 (the command name) may hold
    /// spaces and parentheses, so the fields are counted after its last `)`.
    fn start_ticks(pid: u32) -> Option<u64> {
        let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
        let rest = &stat[stat.rfind(')')? + 1..];
        // `rest` starts with field 3 (state); field 22 is the 20th from there.
        rest.split_whitespace().nth(19)?.parse().ok()
    }

    pub fn identity(pid: u32) -> Option<ProcessIdentity> {
        if pid == 0 {
            return None;
        }
        // A zombie (exited, not yet reaped) has no readable exe link: no identity, like an exited Windows process.
        let exe = fs::read_link(format!("/proc/{pid}/exe")).ok()?;
        let ticks = start_ticks(pid)?;
        Some(ProcessIdentity {
            pid,
            exe: exe.to_string_lossy().into_owned(),
            created: ticks * TICKS_PER_SEC / clock_ticks_per_sec(),
        })
    }

    pub fn all_pids() -> Vec<u32> {
        let Ok(dir) = fs::read_dir("/proc") else { return Vec::new() };
        dir.filter_map(|e| e.ok()?.file_name().to_str()?.parse().ok())
            .collect()
    }

    /// Time since boot in 100 ns units, the clock `created` is measured on.
    pub fn now_filetime() -> u64 {
        fs::read_to_string("/proc/uptime")
            .ok()
            .and_then(|t| t.split_whitespace().next()?.parse::<f64>().ok())
            .map(|secs| (secs * TICKS_PER_SEC as f64) as u64)
            .unwrap_or(0)
    }

    /// One row of `/proc/net/tcp` or `/proc/net/tcp6`.
    pub struct NetRow {
        /// Kernel TCP state: 0x01 established, 0x0A listen.
        pub state: u8,
        pub local: IpAddr,
        pub local_port: u16,
        pub remote: IpAddr,
        pub remote_port: u16,
        /// Owning process, or 0 when no readable process holds the socket.
        pub pid: u32,
    }

    pub const TCP_ESTABLISHED: u8 = 0x01;
    pub const TCP_LISTEN: u8 = 0x0A;

    /// Socket inode -> owning pid, from the `socket:[inode]` links in `/proc/<pid>/fd`.
    fn socket_owners() -> HashMap<u64, u32> {
        let mut out = HashMap::new();
        for pid in all_pids() {
            let Ok(fds) = fs::read_dir(format!("/proc/{pid}/fd")) else { continue };
            for fd in fds.flatten() {
                let Ok(target) = fs::read_link(fd.path()) else { continue };
                let target = target.to_string_lossy();
                if let Some(inode) = target
                    .strip_prefix("socket:[")
                    .and_then(|t| t.strip_suffix(']'))
                    .and_then(|t| t.parse().ok())
                {
                    out.entry(inode).or_insert(pid);
                }
            }
        }
        out
    }

    /// `hex:port` as the kernel prints it: the address is a sequence of 32-bit words in host byte order.
    fn parse_endpoint(text: &str) -> Option<(IpAddr, u16)> {
        let (addr, port) = text.split_once(':')?;
        let port = u16::from_str_radix(port, 16).ok()?;
        let mut bytes = Vec::with_capacity(16);
        for i in (0..addr.len()).step_by(8) {
            let word = u32::from_str_radix(addr.get(i..i + 8)?, 16).ok()?;
            bytes.extend_from_slice(&word.to_ne_bytes());
        }
        let ip = match bytes.len() {
            4 => IpAddr::V4(Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3])),
            16 => IpAddr::V6(Ipv6Addr::from(<[u8; 16]>::try_from(bytes).ok()?)),
            _ => return None,
        };
        Some((ip, port))
    }

    fn parse_table(text: &str, owners: &HashMap<u64, u32>) -> Vec<NetRow> {
        text.lines()
            .skip(1)
            .filter_map(|line| {
                let f: Vec<&str> = line.split_whitespace().collect();
                let (local, local_port) = parse_endpoint(f.get(1)?)?;
                let (remote, remote_port) = parse_endpoint(f.get(2)?)?;
                let state = u8::from_str_radix(f.get(3)?, 16).ok()?;
                let inode: u64 = f.get(9)?.parse().ok()?;
                Some(NetRow {
                    state,
                    local,
                    local_port,
                    remote,
                    remote_port,
                    pid: owners.get(&inode).copied().unwrap_or(0),
                })
            })
            .collect()
    }

    /// Every TCP socket of `/proc/net/tcp` (`v6` false) or `/proc/net/tcp6` (`v6` true) with its owner.
    pub fn tcp_table(v6: bool) -> Vec<NetRow> {
        let path = if v6 { "/proc/net/tcp6" } else { "/proc/net/tcp" };
        let Ok(text) = fs::read_to_string(path) else { return Vec::new() };
        parse_table(&text, &socket_owners())
    }

    /// Every TCP listener with its bind address class, IPv4 and IPv6.
    pub fn listeners_detailed() -> Vec<super::Listener> {
        let owners = socket_owners();
        ["/proc/net/tcp", "/proc/net/tcp6"]
            .iter()
            .filter_map(|p| fs::read_to_string(p).ok())
            .flat_map(|text| parse_table(&text, &owners))
            .filter(|r| r.state == TCP_LISTEN)
            .map(|r| super::Listener {
                port: r.local_port,
                pid: r.pid,
                loopback_only: r.local.is_loopback(),
            })
            .collect()
    }

    /// (port, owning pid) for every TCP listener, IPv4 and IPv6.
    pub fn listeners() -> Vec<(u16, u32)> {
        listeners_detailed()
            .into_iter()
            .map(|l| (l.port, l.pid))
            .collect()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn proc_net_rows_are_decoded() {
            let v4 = "  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 0100007F:1F90 00000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 4242 1 0000000000000000 100 0 0 10 0\n";
            let owners = HashMap::from([(4242u64, 77u32)]);
            let rows = parse_table(v4, &owners);
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].local, IpAddr::V4(Ipv4Addr::LOCALHOST));
            assert_eq!((rows[0].local_port, rows[0].state, rows[0].pid), (8080, TCP_LISTEN, 77));
            let v6 = "  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode\n   0: 00000000000000000000000001000000:0050 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000  1000        0 9 1 0000000000000000 100 0 0 10 0\n";
            let rows = parse_table(v6, &HashMap::new());
            assert_eq!(rows[0].local, IpAddr::V6(Ipv6Addr::LOCALHOST));
            assert_eq!((rows[0].local_port, rows[0].pid), (80, 0));
        }

        #[test]
        fn identity_of_self_is_stable_and_alive() {
            let me = identity(std::process::id()).unwrap();
            assert!(me.exe.starts_with('/'), "{}", me.exe);
            assert_eq!(identity(std::process::id()), Some(me.clone()));
            assert!(super::super::is_alive(&me));
            let forged = ProcessIdentity { created: me.created + 1, ..me.clone() };
            assert!(!super::super::is_alive(&forged), "different start time = different process (PID reuse)");
            assert!(me.created <= now_filetime());
            assert!(identity(0xFFFF_FF00).is_none());
        }

        #[test]
        fn own_listeners_are_found_with_their_address_class() {
            let lo = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            let any = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
            let (p_lo, p_any) = (lo.local_addr().unwrap().port(), any.local_addr().unwrap().port());
            let me = std::process::id();
            let all = listeners_detailed();
            assert!(all.iter().any(|l| l.port == p_lo && l.pid == me && l.loopback_only));
            assert!(all.iter().any(|l| l.port == p_any && l.pid == me && !l.loopback_only));
            assert!(listeners().contains(&(p_lo, me)));
            let exe = identity(me).unwrap().exe;
            assert!(super::super::find_by_exe(std::path::Path::new(&exe)).iter().any(|p| p.pid == me));
        }
    }
}

pub use sys::{identity, listeners, listeners_detailed};
#[cfg(not(windows))]
pub(crate) use sys::{tcp_table, NetRow, TCP_ESTABLISHED, TCP_LISTEN};

#[derive(Debug, Clone)]
pub struct Listener {
    pub port: u16,
    pub pid: u32,
    /// Bound to the loopback address only (not reachable from other computers).
    pub loopback_only: bool,
}

/// True if the recorded identity still describes a live process (same exe and creation time).
pub fn is_alive(record: &ProcessIdentity) -> bool {
    identity(record.pid)
        .map(|cur| cur.same_as(record))
        .unwrap_or(false)
}

/// Every running process whose image file is named one of `names` (compared without case), wherever it lives. Only for
/// diagnostics: a process found this way is not trusted to belong to any installation.
pub fn find_by_file_names(names: &[&str]) -> Vec<ProcessIdentity> {
    sys::all_pids()
        .into_iter()
        .filter_map(identity)
        .filter(|p| {
            let file = p.exe.rsplit(['\\', '/']).next().unwrap_or("");
            names.iter().any(|n| same_exe(file, n))
        })
        .collect()
}

/// Every running process whose image is exactly `exe`.
pub fn find_by_exe(exe: &Path) -> Vec<ProcessIdentity> {
    let want = native_path(exe);
    sys::all_pids()
        .into_iter()
        .filter_map(identity)
        .filter(|p| same_exe(&p.exe, &want))
        .collect()
}

fn uptime_secs(p: &ProcessIdentity) -> Option<u64> {
    let now = sys::now_filetime();
    (now >= p.created).then(|| (now - p.created) / 10_000_000)
}

/// The world server of the `coa-bots` repack folder lives inside the server folder and is started by its own
/// launcher (`coa-bots\Core\worldserver.exe`). It serves the same realm, so it counts as this server's world.
fn world_alternatives(root: &Path) -> Vec<PathBuf> {
    vec![root.join("coa-bots").join("Core").join("worldserver.exe")]
}

fn service(
    root: &Path,
    name: &'static str,
    exe: PathBuf,
    port: u16,
    listen: &[(u16, u32)],
) -> ServiceStatus {
    service_with(root, name, exe, &[], port, listen)
}

fn service_with(
    root: &Path,
    name: &'static str,
    exe: PathBuf,
    alternatives: &[PathBuf],
    port: u16,
    listen: &[(u16, u32)],
) -> ServiceStatus {
    // Prefer the exact installed executable owning the port; otherwise use a valid record or path discovery.
    let expected: Vec<String> = std::iter::once(&exe)
        .chain(alternatives)
        .map(|p| native_path(p))
        .collect();
    let owner = listen.iter().find(|(p, _)| *p == port).map(|(_, pid)| *pid);
    // MySQL can launch a supervisor and a server with the same executable. The
    // listening process is authoritative when its exact installation path matches.
    let proc = owner
        .and_then(identity)
        .filter(|record| {
            expected
                .iter()
                .any(|exe| same_exe(&record.exe, exe))
        })
        .or_else(|| {
            read_state_record(root, name)
                .filter(is_alive)
                .filter(|r| expected.iter().any(|e| same_exe(&r.exe, e)))
        })
        .or_else(|| {
            std::iter::once(&exe)
                .chain(alternatives)
                .find_map(|p| find_by_exe(p).into_iter().next())
        });
    let (state, port_ready, conflict) = match (&proc, owner) {
        (Some(p), Some(o)) if p.pid == o => (ServiceState::Running, true, None),
        (Some(_), _) => (ServiceState::Starting, false, None),
        (None, Some(o)) => (
            ServiceState::Stopped,
            false,
            Some(PortConflict {
                port,
                pid: o,
                exe: identity(o).map(|i| i.exe),
            }),
        ),
        (None, None) => (ServiceState::Stopped, false, None),
    };
    ServiceStatus {
        name,
        state,
        pid: proc.as_ref().map(|p| p.pid),
        port,
        port_ready,
        conflict,
        uptime_secs: proc.as_ref().and_then(uptime_secs),
    }
}

/// Snapshot the three services of an installation without touching anything.
pub fn observe(root: &Path, ports: &Ports) -> Observed {
    if crate::docker::is_docker(root) {
        return crate::docker::observe(root, ports);
    }
    let listen = listeners();
    let (world, auth, mysql) = crate::layout::executables(root);
    use crate::multiworld::Tree;
    let realm_state = crate::realms::state(root).ok();
    let extra_world = |tree: Tree, name: &'static str, enabled: bool| {
        let folder = crate::multiworld::tree_root(root, tree);
        (enabled || crate::multiworld::tree_running(root, tree)).then(|| {
            service(
                &folder,
                name,
                folder.join("Core/worldserver.exe"),
                crate::layout::read_ports(&folder).world,
                &listen,
            )
        })
    };
    let secondary_world = extra_world(
        Tree::Second,
        "world-secondary",
        realm_state.as_ref().is_some_and(|s| s.simultaneous),
    );
    let reborn_world = extra_world(
        Tree::Reborn,
        "world-reborn",
        realm_state.as_ref().is_some_and(|s| s.with_reborn),
    );
    Observed {
        mysql: service(root, "mysql", mysql, ports.mysql, &listen),
        auth: service(root, "auth", auth, ports.auth, &listen),
        world: service_with(
            root,
            "world",
            world,
            &world_alternatives(root),
            ports.world,
            &listen,
        ),
        secondary_world,
        reborn_world,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn identity_of_self_is_stable_and_alive() {
        let me = identity(std::process::id()).unwrap();
        assert!(me.exe.to_lowercase().ends_with(".exe"));
        assert!(is_alive(&me));
        let mut forged = me.clone();
        forged.created += 1;
        assert!(
            !is_alive(&forged),
            "different creation time = different process (PID reuse)"
        );
        let mut wrong_exe = me.clone();
        wrong_exe.exe = "C:\\other.exe".into();
        assert!(!is_alive(&wrong_exe));
        assert!(identity(0xFFFF_FF00).is_none());
    }

    #[test]
    fn detailed_listeners_tell_loopback_from_all_interfaces() {
        let lo = TcpListener::bind("127.0.0.1:0").unwrap();
        let any = TcpListener::bind("0.0.0.0:0").unwrap();
        let (p_lo, p_any) = (
            lo.local_addr().unwrap().port(),
            any.local_addr().unwrap().port(),
        );
        let all = listeners_detailed();
        assert!(all
            .iter()
            .any(|l| l.port == p_lo && l.pid == std::process::id() && l.loopback_only));
        assert!(all.iter().any(|l| l.port == p_any && !l.loopback_only));
    }

    #[test]
    fn finds_own_listener_and_exe() {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let me = std::process::id();
        assert!(listeners().contains(&(port, me)));
        let exe = identity(me).unwrap().exe;
        assert!(find_by_exe(Path::new(&exe)).iter().any(|p| p.pid == me));
    }

    #[test]
    fn observe_reports_foreign_listener_as_conflict_not_as_our_server() {
        let dir = tempfile::tempdir().unwrap();
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let ports = Ports {
            mysql: port,
            auth: 1,
            world: 2,
            ra: 3,
        };
        let o = observe(dir.path(), &ports);
        assert_eq!(o.mysql.state, ServiceState::Stopped);
        assert!(!o.mysql.port_ready);
        assert_eq!(o.mysql.conflict.as_ref().unwrap().pid, std::process::id());
    }

    #[test]
    fn stale_state_record_is_not_trusted() {
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join(".state");
        std::fs::create_dir_all(&state).unwrap();
        let me = identity(std::process::id()).unwrap();
        // Right PID, wrong creation time => stale record after PID reuse.
        let stale = ProcessIdentity {
            created: me.created + 12345,
            ..me
        };
        std::fs::write(
            state.join("world.json"),
            serde_json::to_vec(&stale).unwrap(),
        )
        .unwrap();
        let o = observe(dir.path(), &Ports::default());
        assert_eq!(o.world.state, ServiceState::Stopped);
        assert!(o.world.pid.is_none());
    }
}
