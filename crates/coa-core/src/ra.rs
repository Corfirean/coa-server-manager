//! Minimal Remote Access (RA) console client for the worldserver, local only.
//! Only a fixed set of typed operations is exposed; free-form commands are not accepted here.

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::Path;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::fsx;
use crate::layout::read_ports;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RaSettings {
    ra_username: String,
    ra_password: String,
}

#[derive(Debug)]
pub struct Ra {
    stream: TcpStream,
}

/// The ids of `event activelist`: one `<id> - <description> <state>` line per event, in the server's language.
pub(crate) fn parse_active_events(output: &str) -> Vec<u16> {
    output
        .lines()
        .filter_map(|line| line.trim().split_once(" - ")?.0.parse().ok())
        .collect()
}

fn read_until(stream: &mut TcpStream, marker: &[u8]) -> Result<String> {
    let mut data = Vec::new();
    let mut byte = [0u8; 1];
    while !data.ends_with(marker) {
        match stream.read(&mut byte) {
            Ok(0) => {
                return Err(Error::Invalid(
                    "The world console closed the connection.".into(),
                ))
            }
            Ok(_) => data.push(byte[0]),
            Err(e) => {
                return Err(Error::Invalid(format!(
                    "The world console did not answer: {e}"
                )))
            }
        }
        if data.len() > 256 * 1024 {
            return Err(Error::Invalid(
                "The world console sent too much data.".into(),
            ));
        }
    }
    Ok(String::from_utf8_lossy(&data).into_owned())
}

impl Ra {
    /// Connect to the loopback RA port of the server in `root`, using the credentials from its `repack.json`.
    pub fn connect(root: &Path) -> Result<Ra> {
        let cfg: RaSettings = fsx::read_json(&root.join("Settings/repack.json"))
            .map_err(|_| Error::Invalid("The server console settings could not be read.".into()))?;
        Self::connect_to(read_ports(root).ra, &cfg.ra_username, &cfg.ra_password)
    }

    /// Connect to the loopback RA port of the target realm world server.
    pub fn connect_target(main: &Path, realm: Option<crate::realms::Mode>) -> Result<Ra> {
        let mode = realm.unwrap_or_else(|| {
            crate::realms::view(main).map(|v| v.active).unwrap_or_default()
        });
        let target = crate::multiworld::resolve_bot_operation_target(main, mode)?;
        if !target.running {
            return Err(Error::Invalid(format!(
                "Realm {} worldserver is stopped; cannot execute online bot operation.",
                target.realm.label()
            )));
        }
        let cfg: RaSettings = fsx::read_json(&main.join("Settings/repack.json"))
            .map_err(|_| Error::Invalid("The server console settings could not be read.".into()))?;
        Self::connect_to(target.ra_port, &cfg.ra_username, &cfg.ra_password)
    }

    pub fn connect_to(port: u16, user: &str, password: &str) -> Result<Ra> {
        let addr: SocketAddr = ([127, 0, 0, 1], port).into();
        let mut stream =
            TcpStream::connect_timeout(&addr, Duration::from_secs(5)).map_err(|_| {
                Error::Invalid(
                    "The world server is not running (its console is not reachable).".into(),
                )
            })?;
        stream.set_read_timeout(Some(Duration::from_secs(15)))?;
        stream.set_write_timeout(Some(Duration::from_secs(5)))?;
        read_until(&mut stream, b"Username: ")?;
        stream.write_all(format!("{user}\r\n").as_bytes())?;
        read_until(&mut stream, b"Password: ")?;
        stream.write_all(format!("{password}\r\n").as_bytes())?;
        let banner = read_until(&mut stream, b"AC>")
            .map_err(|_| Error::Invalid("The world console rejected the login.".into()))?;
        if banner.to_lowercase().contains("authentication failed") {
            return Err(Error::Invalid(
                "The world console rejected the login.".into(),
            ));
        }
        Ok(Ra { stream })
    }

    /// Send one already-validated console command and return its output.
    pub fn run(&mut self, cmd: &str) -> Result<String> {
        let c = crate::console::check_command(cmd)?;
        self.command(c)
    }
    /// Send a command whose answer does not matter (`server shutdown`). The reply is still read (up to the next
    /// prompt, the end of the connection, or a few seconds): closing a socket that holds unread data resets the
    /// connection, and the server can then drop the command it has not processed yet.
    pub fn send_without_answer(mut self, cmd: &str) -> Result<()> {
        let c = crate::console::check_command(cmd)?;
        self.stream.write_all(format!("{c}\r\n").as_bytes())?;
        self.stream.flush()?;
        self.stream.set_read_timeout(Some(Duration::from_secs(10)))?;
        let mut seen = Vec::new();
        let mut buf = [0u8; 4096];
        while let Ok(n) = self.stream.read(&mut buf) {
            if n == 0 {
                break;
            }
            seen.extend_from_slice(&buf[..n]);
            if seen.ends_with(b"AC>") || seen.len() > 1 << 20 {
                break;
            }
        }
        let _ = self.stream.shutdown(std::net::Shutdown::Both);
        Ok(())
    }
    fn command(&mut self, cmd: &str) -> Result<String> {
        debug_assert!(!cmd.contains(['\r', '\n']));
        self.stream.write_all(format!("{cmd}\r\n").as_bytes())?;
        let out = read_until(&mut self.stream, b"AC>")?;
        Ok(out.trim_end_matches("AC>").trim().to_string())
    }

    pub fn create_account(&mut self, name: &str, password: &str) -> Result<()> {
        validate_account(name, password)?;
        let out = self.command(&format!("account create {name} {password}"))?;
        let l = out.to_lowercase();
        if l.contains("already exist") {
            return Err(Error::Invalid("That account name is already taken.".into()));
        }
        if l.contains("created") {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "The server did not create the account: {}",
                out.lines().last().unwrap_or("")
            )))
        }
    }

    /// `portable checkpoint <guid> <session> <sequence>`: the core saves this one character with a checkpoint marker. Only a
    /// number, a session id and a number are sent. The reply is a request status, **not** proof that anything was written.
    pub fn portable_checkpoint(
        &mut self,
        guid: u32,
        session: crate::portable::SessionId,
        sequence: u64,
    ) -> Result<crate::portable::session::bridge::CheckpointReply> {
        use crate::portable::session::bridge::CheckpointReply;
        let sequence = u32::try_from(sequence)
            .map_err(|_| Error::Invalid("The checkpoint sequence is out of range.".into()))?;
        let out = self.command(&format!("portable checkpoint {guid} {session} {sequence}"))?;
        let first = out
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("");
        Ok(match first.split_whitespace().next() {
            Some("QUEUED") => CheckpointReply::Queued,
            Some("BUSY") => CheckpointReply::Busy,
            Some("NOT_ONLINE") => CheckpointReply::NotOnline,
            Some("REFUSED") => {
                CheckpointReply::Refused(first.trim_start_matches("REFUSED").trim().to_string())
            }
            _ => CheckpointReply::Refused(format!("unexpected answer: {first}")),
        })
    }

    /// `portable import <job_id>`: the core imports the job file of that id from its fixed job directory. Only the id travels.
    pub fn portable_import(&mut self, job_id: crate::portable::ImportId) -> Result<String> {
        let out = self.command(&format!("portable import {job_id}"))?;
        let first = out
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_string();
        if first.starts_with("OK") {
            Ok(first)
        } else {
            Err(Error::Invalid(format!(
                "The server did not import the job: {first}"
            )))
        }
    }

    /// `portable project <job_id>`: the core decides what a projection of the job file's character at its level cap holds, and writes the
    /// decision to the job's result file. Only the id travels.
    pub fn portable_project(&mut self, job_id: crate::portable::ImportId) -> Result<String> {
        let out = self.command(&format!("portable project {job_id}"))?;
        let first = out
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .unwrap_or("")
            .to_string();
        if first.starts_with("OK") {
            Ok(first)
        } else {
            Err(Error::Invalid(format!(
                "The server did not answer the projection query: {first}"
            )))
        }
    }

    /// `portable capabilities`: the realm's core says what it is and what portable features it has. An older core does not know the command.
    pub fn portable_capabilities(&mut self) -> Result<crate::portable::capabilities::CoreReport> {
        let out = self.command("portable capabilities")?;
        crate::portable::capabilities::CoreReport::parse(&out)
            .map_err(|e| Error::Invalid(e.to_string()))
    }

    /// `portable release <session>`: lets a held portable character play. Sent only after its baseline was persisted.
    pub fn portable_release(&mut self, session: crate::portable::SessionId) -> Result<()> {
        let out = self.command(&format!("portable release {session}"))?;
        if out.lines().any(|l| l.trim().starts_with("OK")) {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "The server did not release the session: {}",
                out.lines().last().unwrap_or("")
            )))
        }
    }

    /// Reads the `disables` table again: a disabled event stops in the running world.
    pub fn reload_disables(&mut self) -> Result<()> {
        self.command("reload disables").map(|_| ())
    }

    pub fn active_events(&mut self) -> Result<Vec<u16>> {
        Ok(parse_active_events(&self.command("event activelist")?))
    }

    pub fn start_event(&mut self, id: u16) -> Result<()> {
        self.command(&format!("event start {id}")).map(|_| ())
    }

    pub fn stop_event(&mut self, id: u16) -> Result<()> {
        self.command(&format!("event stop {id}")).map(|_| ())
    }

    /// World update timing from the server's own `server info` report (mean/median/percentiles of the last 500 updates).
    pub fn performance(&mut self) -> Result<Option<Performance>> {
        let out = self.command("server info")?;
        Ok(parse_server_info(&out))
    }

    fn bot_command(&mut self, cmd: &str) -> Result<String> {
        let out = self.command(cmd)?;
        if is_unsupported_command(&out) {
            return Err(Error::CompanionCommandUnsupported);
        }
        Ok(out)
    }

    /// Drop every bot still waiting to be created. Returns how many were waiting.
    pub fn cancel_spawning(&mut self) -> Result<u32> {
        Ok(first_number(&self.bot_command("botcmd spawncancel")?))
    }

    /// Log every bot out without deleting anything. Returns how many were online.
    pub fn despawn_all(&mut self) -> Result<u32> {
        Ok(first_number(&self.bot_command("botcmd despawnall")?))
    }

    /// Log one bot out (the character stays saved). False when that bot was not online.
    pub fn despawn_bot(&mut self, guid: u64) -> Result<bool> {
        Ok(self
            .bot_command(&format!("botcmd despawn {guid}"))?
            .to_lowercase()
            .contains("despawned"))
    }

    /// Log every bot out and delete every bot character for good (the caller saves a recovery point first).
    pub fn purge_all(&mut self) -> Result<String> {
        let out = self.bot_command("botcmd purgeall")?;
        Ok(out.lines().last().unwrap_or("").to_string())
    }

    /// Delete the companion bots of custom races (RaceID above 11), every other bot stays. Returns how many.
    pub fn purge_custom_race_bots(&mut self) -> Result<u32> {
        Ok(first_number(&self.bot_command("botcmd purgecustomraces")?))
    }

    /// Ask the bot module to create `count` leveling bots (throttled by the module itself). Only a number is sent.
    pub fn spawn_bots(&mut self, count: u32) -> Result<String> {
        if !(1..=2000).contains(&count) {
            return Err(Error::Invalid(
                "Choose between 1 and 2000 companions.".into(),
            ));
        }
        let out = self.command(&format!("botcmd spawnleveled {count}"))?;
        if is_unsupported_command(&out) {
            return Err(Error::CompanionCommandUnsupported);
        }
        if out.to_lowercase().contains("no usable template characters") {
            return Err(Error::CompanionTemplatesMissing);
        }
        refused_spawn(&out)?;
        Ok(out.lines().last().unwrap_or("").to_string())
    }

    /// Ask the bot module to spawn a fleet of bots of specific race and level (.botcmd spawnfleet <race> <level>).
    pub fn spawn_fleet(&mut self, race: u8, level: u8) -> Result<String> {
        let out = self.bot_command(&format!("botcmd spawnfleet {race} {level}"))?;
        Ok(out.lines().last().unwrap_or("").to_string())
    }

    pub fn spawn_custom(
        &mut self,
        count: u32,
        level: u8,
        class_id: Option<u8>,
        spec_id: Option<u32>,
        archetype: Option<&str>,
    ) -> Result<String> {
        let c = class_id.unwrap_or(0);
        let s = spec_id.unwrap_or(0);
        let a = archetype.unwrap_or("").trim();
        let mut cmd = format!("botcmd spawncustom {count} {level}");
        if !a.is_empty() {
            cmd.push_str(&format!(" {c} {s} {a}"));
        } else if s > 0 {
            cmd.push_str(&format!(" {c} {s}"));
        } else if c > 0 {
            cmd.push_str(&format!(" {c}"));
        }
        let out = self.bot_command(&cmd)?;
        refused_spawn(&out)?;
        Ok(out.lines().last().unwrap_or("").to_string())
    }

    /// Bring all offline bots online gradually (.botcmd loginall).
    pub fn login_all(&mut self) -> Result<String> {
        let out = self.bot_command("botcmd loginall")?;
        Ok(out.lines().last().unwrap_or("").to_string())
    }

    /// Log in up to `count` existing offline bots without creating new characters. Returns how many the server queued.
    /// A bots module that takes no count answers with its usage text: that is reported as unsupported.
    pub fn login_offline_bots(&mut self, count: u32) -> Result<u32> {
        if !(1..=5000).contains(&count) {
            return Err(Error::Invalid(
                "Choose between 1 and 5000 companions.".into(),
            ));
        }
        let out = self.bot_command(&format!("botcmd loginall {count}"))?;
        if !out.contains("queued") {
            return Err(Error::CompanionCommandUnsupported);
        }
        Ok(first_number(&out).min(count))
    }

    /// Set a new password for an existing account.
    pub fn set_account_password(&mut self, name: &str, password: &str) -> Result<()> {
        validate_account(name, password)?;
        let out = self.command(&format!(
            "account set password {name} {password} {password}"
        ))?;
        account_reply(&out, "The password was not changed")
    }

    /// Access level of an account on all realms: 0 player, 1 moderator, 2 game master, 3 administrator.
    pub fn set_account_access(&mut self, name: &str, level: u8) -> Result<()> {
        validate_account(name, "placeholder")?;
        if level > 3 {
            return Err(Error::Invalid("The access level must be 0 to 3.".into()));
        }
        let out = self.command(&format!("account set gmlevel {name} {level} -1"))?;
        account_reply(&out, "The access level was not changed")
    }

    /// Delete an account together with its characters (the console's `account delete`).
    pub fn delete_account(&mut self, name: &str) -> Result<()> {
        validate_account(name, "placeholder")?;
        let out = self.command(&format!("account delete {name}"))?;
        account_reply(&out, "The account was not deleted")
    }

    /// Give `name` administrator rights on all realms (GM level 3).
    pub fn make_administrator(&mut self, name: &str) -> Result<()> {
        validate_account(name, "placeholder")?;
        let out = self.command(&format!("account set gmlevel {name} 3 -1"))?;
        if out.to_lowercase().contains("gm level")
            || out.to_lowercase().contains("security")
            || out.is_empty()
        {
            Ok(())
        } else {
            Err(Error::Invalid(format!(
                "Could not set administrator rights: {out}"
            )))
        }
    }
}

/// The console reports a failed account command in words; anything else (including silence) counts as done.
fn account_reply(out: &str, what: &str) -> Result<()> {
    let l = out.to_lowercase();
    let failed = [
        "does not exist",
        "not exist",
        "not found",
        "do not match",
        "don't match",
        "usage",
        "unknown",
        "incorrect",
        "error",
    ];
    if failed.iter().any(|m| l.contains(m)) {
        return Err(Error::Invalid(format!(
            "{what}: {}",
            out.lines().last().unwrap_or("").trim()
        )));
    }
    Ok(())
}

/// The console answers an unknown sub-command with the list of the ones it knows.
fn is_unsupported_command(out: &str) -> bool {
    let l = out.to_lowercase();
    l.contains("possible subcommands")
        || l.contains("### usage")
        || l.contains("no such command")
        || l.contains("unknown command")
}

/// The bot module answers a request it cannot carry out with an ordinary line of text, not with an error, so the
/// caller must read it: otherwise the page shows "creating bots" for ever. Returns the module's own words.
fn refused_spawn(out: &str) -> Result<()> {
    let l = out.to_lowercase();
    let refused = l.contains("switched off")
        || l.contains("rejected")
        || l.contains("nothing to do")
        || l.contains("aborting")
        || l.contains("created and spawned 0 of")
        || l.contains("giving up");
    if refused {
        let line = out
            .lines()
            .rev()
            .find(|x| !x.trim().is_empty())
            .unwrap_or(out)
            .trim();
        return Err(Error::Invalid(format!("The bot module did not create the bots: {line}")));
    }
    Ok(())
}

fn first_number(text: &str) -> u32 {
    text.split(|c: char| !c.is_ascii_digit())
        .find(|t| !t.is_empty())
        .and_then(|t| t.parse().ok())
        .unwrap_or(0)
}

/// How fast the world loop is running, read from `server info`.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Performance {
    pub mean_ms: u32,
    pub median_ms: u32,
    pub p95_ms: u32,
    pub p99_ms: u32,
    pub max_ms: u32,
    /// World updates per second implied by the mean update time.
    pub ticks_per_sec: f32,
}

fn ms(text: &str) -> Option<u32> {
    text.trim().trim_end_matches("ms").trim().parse().ok()
}

pub fn parse_server_info(text: &str) -> Option<Performance> {
    let (mut mean, mut median, mut pct) = (None, None, None);
    for line in text.lines() {
        let line = line
            .trim()
            .trim_start_matches('|')
            .trim_start_matches('-')
            .trim();
        if let Some(v) = line.strip_prefix("Mean:") {
            mean = ms(v);
        } else if let Some(v) = line.strip_prefix("Median:") {
            median = ms(v);
        } else if let Some(v) = line.strip_prefix("Percentiles (95, 99, max):") {
            let p: Vec<Option<u32>> = v.split(',').map(ms).collect();
            if p.len() == 3 {
                pct = Some((p[0]?, p[1]?, p[2]?));
            }
        }
    }
    let (mean_ms, median_ms, (p95_ms, p99_ms, max_ms)) = (mean?, median?, pct?);
    Some(Performance {
        mean_ms,
        median_ms,
        p95_ms,
        p99_ms,
        max_ms,
        ticks_per_sec: 1000.0 / mean_ms.max(1) as f32,
    })
}

/// Account names are letters/digits (3-17); passwords are 6-16 printable characters without spaces or quotes.
pub fn validate_account(name: &str, password: &str) -> Result<()> {
    let bad = |m: &str| Err(Error::Invalid(m.into()));
    // an underscore inside a name is allowed: the Manager gives joining players names like `DMITRY_7K4M`
    if !(3..=17).contains(&name.len())
        || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        || name.starts_with('_')
        || name.ends_with('_')
    {
        return bad("The username must be 3–17 letters or digits.");
    }
    if !(6..=16).contains(&password.len())
        || !password
            .chars()
            .all(|c| c.is_ascii_graphic() && c != '"' && c != '\'')
    {
        return bad("The password must be 6–16 characters (no spaces or quotes).");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader};
    use std::net::TcpListener;

    /// These tests share the loopback interface; on some machines (security software hooking TCP) several
    /// concurrent short-lived loopback connections are occasionally reset, so they run one at a time.
    static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        SERIAL.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn fake_ra(reply: &'static str) -> (u16, std::thread::JoinHandle<Vec<String>>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let h = std::thread::spawn(move || {
            let (mut s, _) = l.accept().unwrap();
            let mut r = BufReader::new(s.try_clone().unwrap());
            let mut got = Vec::new();
            s.write_all(b"Username: ").unwrap();
            let mut line = String::new();
            r.read_line(&mut line).unwrap();
            got.push(line.trim().to_string());
            s.write_all(b"Password: ").unwrap();
            line.clear();
            r.read_line(&mut line).unwrap();
            got.push(line.trim().to_string());
            s.write_all(b"Authentication Succeeded\r\nAC>").unwrap();
            line.clear();
            if r.read_line(&mut line).unwrap_or(0) > 0 {
                got.push(line.trim().to_string());
                s.write_all(format!("{reply}\r\nAC>").as_bytes()).unwrap();
            }
            // Close gracefully: dropping a socket with unread data would send RST and could discard the reply.
            let _ = s.shutdown(std::net::Shutdown::Write);
            let _ = s.set_read_timeout(Some(Duration::from_secs(10)));
            let mut sink = [0u8; 64];
            while matches!(s.read(&mut sink), Ok(n) if n > 0) {}
            got
        });
        (port, h)
    }

    #[test]
    fn an_unknown_bot_subcommand_is_recognised_and_numbers_are_read_from_replies() {
        assert!(is_unsupported_command(
            "### USAGE: .botcmd ...
Possible subcommands:
|- botcmd despawn"
        ));
        assert!(!is_unsupported_command(
            "BotMgr: cancelled 35 queued bot spawn(s)."
        ));
        assert_eq!(
            first_number("BotMgr: cancelled 35 queued bot spawn(s)."),
            35
        );
        assert_eq!(first_number("nothing"), 0);
    }

    #[test]
    fn server_info_timing_is_parsed_and_unrelated_text_is_ignored() {
        let text = "AzerothCore rev. x
Connected players: 0. Characters in world: 0.
Update time diff: 1ms. Last 500 diffs summary:
|- Mean: 14ms
|- Median: 15ms
|- Percentiles (95, 99, max): 24ms, 30ms, 61ms
AC>";
        let p = parse_server_info(text).unwrap();
        assert_eq!(
            (p.mean_ms, p.median_ms, p.p95_ms, p.p99_ms, p.max_ms),
            (14, 15, 24, 30, 61)
        );
        assert!((p.ticks_per_sec - 71.4).abs() < 0.2);
        assert!(parse_server_info("Connected players: 0.").is_none());
    }

    #[test]
    fn creates_an_account_over_ra_with_the_expected_commands() {
        let _lock = serial();
        let (port, h) = fake_ra("Account created: PLAYER1");
        let mut ra = Ra::connect_to(port, "local", "secretra").unwrap();
        ra.create_account("Player1", "hunter22").unwrap();
        drop(ra);
        assert_eq!(
            h.join().unwrap(),
            ["local", "secretra", "account create Player1 hunter22"]
        );
    }

    #[test]
    fn changes_a_password_with_the_expected_command() {
        let _lock = serial();
        let (port, h) = fake_ra("The password was changed");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        ra.set_account_password("Player1", "newpass9").unwrap();
        drop(ra);
        assert_eq!(
            h.join().unwrap()[2],
            "account set password Player1 newpass9 newpass9"
        );
    }

    #[test]
    fn changes_an_access_level_with_the_expected_command() {
        let _lock = serial();
        let (port, h) = fake_ra("You have changed security level of Player1 to 2.");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        ra.set_account_access("Player1", 2).unwrap();
        assert!(ra.set_account_access("Player1", 4).is_err(), "only 0 to 3");
        drop(ra);
        assert_eq!(h.join().unwrap()[2], "account set gmlevel Player1 2 -1");
    }

    #[test]
    fn a_failed_account_command_is_reported_and_bad_names_never_reach_the_console() {
        let _lock = serial();
        let (port, h) = fake_ra("Account not found.");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert!(
            ra.set_account_password("x", "newpass9").is_err(),
            "the name is validated before anything is sent"
        );
        let error = ra
            .set_account_password("Nobody", "newpass9")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("not found"),
            "Unexpected console error: {error}"
        );
        drop(ra);
        let _ = h.join();
    }

    #[test]
    fn spawn_bots_sends_only_a_bounded_number() {
        let _lock = serial();
        let (port, h) = fake_ra("Queued 50 bots");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert_eq!(ra.spawn_bots(50).unwrap(), "Queued 50 bots");
        assert!(ra.spawn_bots(0).is_err() && ra.spawn_bots(5000).is_err());
        drop(ra);
        assert_eq!(h.join().unwrap()[2], "botcmd spawnleveled 50");
    }

    #[test]
    fn a_refusal_of_the_bot_module_is_an_error_not_a_started_job() {
        let _lock = serial();
        for reply in [
            "BotMgr: companions are switched off (CoaBots.Enable = 0).",
            "BotMgr: spawncustom rejected: level 60 is above this realm's cap.",
            "BotMgr: spawncustom created and spawned 0 of 50 bots (level 60, class 0, spec 0).",
        ] {
            let (port, h) = fake_ra(reply);
            let mut ra = Ra::connect_to(port, "u", "p").unwrap();
            let err = ra.spawn_custom(50, 60, None, None, None).unwrap_err().to_string();
            assert!(err.contains("did not create"), "{reply}: {err}");
            drop(ra);
            h.join().unwrap();
        }
        let (port, h) = fake_ra("BotMgr: spawncustom created and spawned 50 of 50 bots (level 60, class 0, spec 0).");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert!(ra.spawn_custom(50, 60, None, None, None).unwrap().contains("50 of 50"));
        drop(ra);
        h.join().unwrap();
    }

    #[test]
    fn login_offline_bots_sends_count() {
        let _lock = serial();
        let (port, h) = fake_ra("BotMgr: queued 500 offline bot(s) for login.");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert_eq!(ra.login_offline_bots(500).unwrap(), 500);
        assert!(ra.login_offline_bots(0).is_err() && ra.login_offline_bots(6000).is_err());
        drop(ra);
        assert_eq!(h.join().unwrap()[2], "botcmd loginall 500");
    }

    #[test]
    fn login_offline_bots_reports_a_module_without_a_count_as_unsupported() {
        let _lock = serial();
        let (port, h) = fake_ra("### USAGE: .botcmd loginall");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert!(matches!(
            ra.login_offline_bots(5),
            Err(Error::CompanionCommandUnsupported)
        ));
        drop(ra);
        h.join().unwrap();
    }

    #[test]
    fn duplicate_account_and_input_validation() {
        let _lock = serial();
        let (port, h) = fake_ra("Account already exist.");
        let mut ra = Ra::connect_to(port, "u", "p").unwrap();
        assert!(ra
            .create_account("Player1", "hunter22")
            .unwrap_err()
            .to_string()
            .contains("already taken"));
        drop(ra);
        let _ = h.join();
        for (n, p) in [
            ("ab", "hunter22"),
            ("bad name", "hunter22"),
            ("Player1", "short"),
            ("Player1", "has space1"),
            ("Player1", "quote\"pw1"),
            ("Pl\r\nayer", "hunter22"),
            ("x".repeat(18).as_str(), "hunter22"),
        ] {
            assert!(validate_account(n, p).is_err(), "{n:?} {p:?}");
        }
        validate_account("Player1", "hunter22").unwrap();
    }

    #[test]
    fn unreachable_console_gives_a_friendly_error() {
        let _lock = serial();
        // Port 1 is never used by a game server; probing a freed ephemeral port would race with the other tests.
        assert!(Ra::connect_to(1, "u", "p")
            .unwrap_err()
            .to_string()
            .contains("not running"));
    }
}
