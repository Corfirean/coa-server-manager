//! Per-server hooks: one command the owner sets for before/after start and before/after stop.
//!
//! Hooks run whatever the owner typed, with the Manager's rights, so they live only in the
//! Manager's own data folder (keyed by installation id). They are never read from the server
//! folder, a profile, a link or a download, and nothing but the owner's Settings screen writes them.
//! Empty hooks change nothing.

use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use crate::driver::{DriverOutcome, Verb};
use crate::error::{Error, ErrorCode, Result};
use crate::fsx;

pub const DEFAULT_TIMEOUT_SECS: u64 = 60;
pub const MAX_TIMEOUT_SECS: u64 = 3600;
const MAX_COMMAND_LEN: usize = 4096;
/// Only the end of a hook's output is kept; that is where a script says why it failed.
const MAX_OUTPUT_BYTES: usize = 16 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Hooks {
    pub before_start: String,
    pub after_start: String,
    pub before_stop: String,
    pub after_stop: String,
    pub timeout_secs: u64,
}

impl Default for Hooks {
    fn default() -> Self {
        Self {
            before_start: String::new(),
            after_start: String::new(),
            before_stop: String::new(),
            after_stop: String::new(),
            timeout_secs: DEFAULT_TIMEOUT_SECS,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Event {
    BeforeStart,
    AfterStart,
    BeforeStop,
    AfterStop,
}

impl Event {
    /// The value of `COA_HOOK_EVENT`.
    pub fn name(self) -> &'static str {
        match self {
            Event::BeforeStart => "before-start",
            Event::AfterStart => "after-start",
            Event::BeforeStop => "before-stop",
            Event::AfterStop => "after-stop",
        }
    }
}

impl Hooks {
    pub fn command(&self, event: Event) -> &str {
        match event {
            Event::BeforeStart => &self.before_start,
            Event::AfterStart => &self.after_start,
            Event::BeforeStop => &self.before_stop,
            Event::AfterStop => &self.after_stop,
        }
        .trim()
    }

    pub fn timeout(&self) -> Duration {
        Duration::from_secs(self.timeout_secs.clamp(1, MAX_TIMEOUT_SECS))
    }

    fn validated(mut self) -> Result<Self> {
        for command in [
            &mut self.before_start,
            &mut self.after_start,
            &mut self.before_stop,
            &mut self.after_stop,
        ] {
            *command = command.trim().to_string();
            if command.len() > MAX_COMMAND_LEN {
                return Err(Error::Invalid(format!(
                    "A hook command can be at most {MAX_COMMAND_LEN} characters."
                )));
            }
            if command.contains(['\n', '\r', '\0']) {
                return Err(Error::Invalid("A hook is one command on one line.".into()));
            }
        }
        if !(1..=MAX_TIMEOUT_SECS).contains(&self.timeout_secs) {
            return Err(Error::Invalid(format!(
                "The hook timeout must be between 1 and {MAX_TIMEOUT_SECS} seconds."
            )));
        }
        Ok(self)
    }
}

/// The hooks of every server, in one file in the Manager's data folder.
pub struct HookStore {
    file: PathBuf,
}

impl HookStore {
    pub fn at(file: impl Into<PathBuf>) -> Self {
        Self { file: file.into() }
    }

    fn load_all(&self) -> BTreeMap<String, Hooks> {
        fsx::read_json(&self.file).unwrap_or_default()
    }

    pub fn get(&self, install_id: &str) -> Hooks {
        self.load_all().remove(install_id).unwrap_or_default()
    }

    pub fn set(&self, install_id: &str, hooks: Hooks) -> Result<Hooks> {
        let hooks = hooks.validated()?;
        let mut all = self.load_all();
        if hooks == Hooks::default() {
            all.remove(install_id);
        } else {
            all.insert(install_id.to_string(), hooks.clone());
        }
        fsx::atomic_write_json(&self.file, &all)?;
        Ok(hooks)
    }

    /// A server the Manager forgets takes its hooks with it.
    pub fn remove(&self, install_id: &str) -> Result<()> {
        let mut all = self.load_all();
        if all.remove(install_id).is_some() {
            fsx::atomic_write_json(&self.file, &all)?;
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct HookRun {
    pub event: Event,
    pub ok: bool,
    pub exit_code: Option<i32>,
    pub timed_out: bool,
    pub output: String,
}

impl HookRun {
    /// What the owner reads when the hook failed: which hook, why, and its output.
    pub fn report(&self) -> String {
        let why = if self.timed_out {
            "did not finish in time and was stopped".to_string()
        } else {
            match self.exit_code {
                Some(code) => format!("exited with code {code}"),
                None => "could not run".to_string(),
            }
        };
        let mut text = format!("The {} hook {why}.", self.event.name());
        if !self.output.trim().is_empty() {
            text.push('\n');
            text.push_str(self.output.trim_end());
        }
        text
    }
}

/// Run the hook for `event`, if one is set. Blocking; call from a worker thread.
pub fn run(hooks: &Hooks, root: &Path, event: Event) -> Option<HookRun> {
    let command = hooks.command(event);
    if command.is_empty() {
        return None;
    }
    tracing::info!(event = event.name(), root = %root.display(), "hook: running");
    let result = run_command(command, root, event, hooks.timeout());
    match &result {
        Ok(run) => tracing::info!(event = event.name(), ok = run.ok, exit_code = ?run.exit_code, timed_out = run.timed_out, "hook: finished"),
        Err(error) => tracing::warn!(event = event.name(), %error, "hook: could not start"),
    }
    Some(result.unwrap_or_else(|error| HookRun {
        event,
        ok: false,
        exit_code: None,
        timed_out: false,
        output: error.to_string(),
    }))
}

fn shell(command: &str) -> Command {
    #[cfg(windows)]
    let shell = {
        use std::os::windows::process::CommandExt;
        let mut shell = Command::new("cmd");
        // raw_arg keeps the owner's quoting exactly as typed.
        shell.args(["/D", "/C"]).raw_arg(command);
        shell.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        shell
    };
    #[cfg(not(windows))]
    let shell = {
        let mut shell = Command::new("sh");
        shell.arg("-c").arg(command);
        shell
    };
    shell
}

fn run_command(command: &str, root: &Path, event: Event, timeout: Duration) -> Result<HookRun> {
    let mut child = shell(command)
        .current_dir(root)
        .env("COA_SERVER_PATH", root)
        .env("COA_HOOK_EVENT", event.name())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let readers = [
        child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
        child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>),
    ]
    .into_iter()
    .flatten()
    .map(|mut pipe| {
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            let _ = pipe.read_to_end(&mut bytes);
            bytes
        })
    })
    .collect::<Vec<_>>();
    let deadline = Instant::now() + timeout;
    let (status, timed_out) = loop {
        if let Some(status) = child.try_wait()? {
            break (Some(status), false);
        }
        if Instant::now() >= deadline {
            kill_tree(&mut child);
            break (child.wait().ok(), true);
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    let mut output = Vec::new();
    // A process that outlived the kill could hold a pipe open: after a timeout, wait for the
    // output only briefly.
    let grace = Instant::now() + Duration::from_secs(2);
    for reader in readers {
        while timed_out && !reader.is_finished() && Instant::now() < grace {
            std::thread::sleep(Duration::from_millis(50));
        }
        if timed_out && !reader.is_finished() {
            continue;
        }
        if let Ok(bytes) = reader.join() {
            output.extend_from_slice(&bytes);
        }
    }
    let exit_code = status.and_then(|s| s.code());
    Ok(HookRun {
        event,
        ok: !timed_out && status.is_some_and(|s| s.success()),
        exit_code: if timed_out { None } else { exit_code },
        timed_out,
        output: tail(&String::from_utf8_lossy(&output)),
    })
}

fn kill_tree(child: &mut std::process::Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill")
            .args(["/PID", &child.id().to_string(), "/T", "/F"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(0x0800_0000)
            .status();
    }
    let _ = child.kill();
}

fn tail(text: &str) -> String {
    if text.len() <= MAX_OUTPUT_BYTES {
        return text.to_string();
    }
    let mut start = text.len() - MAX_OUTPUT_BYTES;
    while !text.is_char_boundary(start) {
        start += 1;
    }
    format!("…{}", &text[start..])
}

/// A start or stop with its hooks around it.
#[derive(Debug, Clone, Serialize)]
pub struct HookedOutcome {
    #[serde(flatten)]
    pub outcome: DriverOutcome,
    /// An "after" hook that failed. The action itself worked; this is only reported.
    pub hook_warning: Option<String>,
}

fn events_for(verb: Verb) -> Option<(Event, Event)> {
    match verb {
        Verb::StartAll => Some((Event::BeforeStart, Event::AfterStart)),
        Verb::StopAll | Verb::StopWorld => Some((Event::BeforeStop, Event::AfterStop)),
        Verb::StartMysql | Verb::StartWorld => None,
    }
}

/// Run `action` (the start or stop itself) between the "before" and "after" hooks for `verb`.
/// A failing "before" hook cancels the action; a failing "after" hook is only reported.
/// The "after" hook runs only when the action succeeded.
pub fn around(
    hooks: &Hooks,
    root: &Path,
    verb: Verb,
    action: impl FnOnce() -> Result<DriverOutcome>,
) -> Result<HookedOutcome> {
    let Some((before, after)) = events_for(verb) else {
        return action().map(|outcome| HookedOutcome {
            outcome,
            hook_warning: None,
        });
    };
    if let Some(run) = run(hooks, root, before) {
        if !run.ok {
            return Ok(HookedOutcome {
                outcome: DriverOutcome {
                    ok: false,
                    exit_code: run.exit_code,
                    code: Some(ErrorCode::HookFailed),
                    human: Some(ErrorCode::HookFailed.human()),
                    output: run.report(),
                },
                hook_warning: None,
            });
        }
    }
    let outcome = action()?;
    let hook_warning = if outcome.ok {
        run(hooks, root, after).filter(|r| !r.ok).map(|r| r.report())
    } else {
        None
    };
    Ok(HookedOutcome {
        outcome,
        hook_warning,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::Cell;

    fn done(ok: bool) -> Result<DriverOutcome> {
        Ok(DriverOutcome {
            ok,
            exit_code: Some(if ok { 0 } else { 1 }),
            code: None,
            human: None,
            output: String::new(),
        })
    }

    fn hooks(f: impl FnOnce(&mut Hooks)) -> Hooks {
        let mut h = Hooks::default();
        f(&mut h);
        h
    }

    #[cfg(windows)]
    fn print_env() -> String {
        "echo %COA_HOOK_EVENT%^|%COA_SERVER_PATH%".into()
    }
    #[cfg(not(windows))]
    fn print_env() -> String {
        "echo \"$COA_HOOK_EVENT|$COA_SERVER_PATH\"".into()
    }

    #[cfg(windows)]
    const SLOW: &str = "ping -n 30 127.0.0.1 >NUL";
    #[cfg(not(windows))]
    const SLOW: &str = "sleep 30";

    #[test]
    fn empty_hooks_only_run_the_action() {
        let dir = tempfile::tempdir().unwrap();
        let ran = Cell::new(false);
        let out = around(&Hooks::default(), dir.path(), Verb::StopAll, || {
            ran.set(true);
            done(true)
        })
        .unwrap();
        assert!(ran.get());
        assert!(out.outcome.ok);
        assert!(out.hook_warning.is_none());
    }

    #[test]
    fn stopping_only_the_world_runs_the_stop_hooks() {
        assert_eq!(
            events_for(Verb::StopWorld),
            Some((Event::BeforeStop, Event::AfterStop))
        );
    }

    #[test]
    fn a_failing_before_hook_cancels_the_action_and_shows_its_output() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(|h| h.before_stop = "echo backup failed && exit 3".into());
        let ran = Cell::new(false);
        let out = around(&h, dir.path(), Verb::StopAll, || {
            ran.set(true);
            done(true)
        })
        .unwrap();
        assert!(!ran.get(), "the stop must not run");
        assert!(!out.outcome.ok);
        assert_eq!(out.outcome.code, Some(ErrorCode::HookFailed));
        assert_eq!(out.outcome.exit_code, Some(3));
        assert!(out.outcome.output.contains("before-stop"), "{}", out.outcome.output);
        assert!(out.outcome.output.contains("backup failed"), "{}", out.outcome.output);
    }

    #[test]
    fn a_failing_after_hook_is_only_reported() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(|h| h.after_start = "exit 1".into());
        let out = around(&h, dir.path(), Verb::StartAll, || done(true)).unwrap();
        assert!(out.outcome.ok);
        let warning = out.hook_warning.expect("the after hook failure is reported");
        assert!(warning.contains("after-start"), "{warning}");
    }

    #[test]
    fn the_after_hook_waits_for_a_successful_action() {
        let dir = tempfile::tempdir().unwrap();
        let marker = dir.path().join("after-ran");
        let h = hooks(|h| h.after_stop = "echo x> after-ran".into());
        let out = around(&h, dir.path(), Verb::StopAll, || done(false)).unwrap();
        assert!(!out.outcome.ok);
        assert!(!marker.exists());
        around(&h, dir.path(), Verb::StopAll, || done(true)).unwrap();
        assert!(marker.exists(), "the hook runs in the server folder");
    }

    #[test]
    fn hooks_get_the_event_and_server_path() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(|h| h.before_start = print_env());
        let run = run(&h, dir.path(), Event::BeforeStart).unwrap();
        assert!(run.ok, "{}", run.output);
        let line = run.output.trim();
        assert!(line.starts_with("before-start|"), "{line}");
        assert!(line.ends_with(&dir.path().display().to_string()), "{line}");
    }

    #[test]
    fn a_stuck_hook_is_stopped_at_the_timeout() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(|h| {
            h.before_start = SLOW.into();
            h.timeout_secs = 1;
        });
        let started = Instant::now();
        let ran = Cell::new(false);
        let out = around(&h, dir.path(), Verb::StartAll, || {
            ran.set(true);
            done(true)
        })
        .unwrap();
        assert!(started.elapsed() < Duration::from_secs(20));
        assert!(!ran.get());
        assert!(out.outcome.output.contains("did not finish in time"), "{}", out.outcome.output);
    }

    #[test]
    fn other_verbs_run_no_hooks() {
        let dir = tempfile::tempdir().unwrap();
        let h = hooks(|h| h.before_start = "exit 1".into());
        let out = around(&h, dir.path(), Verb::StartMysql, || done(true)).unwrap();
        assert!(out.outcome.ok);
    }

    #[test]
    fn the_store_keeps_hooks_per_server_and_drops_empty_ones() {
        let dir = tempfile::tempdir().unwrap();
        let store = HookStore::at(dir.path().join("hooks.json"));
        assert_eq!(store.get("a"), Hooks::default());
        let saved = store
            .set("a", hooks(|h| h.before_stop = "  backup.cmd  ".into()))
            .unwrap();
        assert_eq!(saved.before_stop, "backup.cmd");
        assert_eq!(store.get("a").before_stop, "backup.cmd");
        assert_eq!(store.get("b"), Hooks::default());
        store.set("a", Hooks::default()).unwrap();
        let file = std::fs::read_to_string(dir.path().join("hooks.json")).unwrap();
        assert!(!file.contains("\"a\""), "{file}");
    }

    #[test]
    fn the_store_rejects_bad_values() {
        let dir = tempfile::tempdir().unwrap();
        let store = HookStore::at(dir.path().join("hooks.json"));
        assert!(store.set("a", hooks(|h| h.after_start = "a\nb".into())).is_err());
        assert!(store.set("a", hooks(|h| h.timeout_secs = 0)).is_err());
        assert!(store
            .set("a", hooks(|h| h.timeout_secs = MAX_TIMEOUT_SECS + 1))
            .is_err());
        assert!(!dir.path().join("hooks.json").exists());
    }

    #[test]
    fn long_output_keeps_its_end() {
        let text = format!("{}END", "x".repeat(MAX_OUTPUT_BYTES * 2));
        let kept = tail(&text);
        assert!(kept.ends_with("END"));
        assert!(kept.len() <= MAX_OUTPUT_BYTES + "…".len());
    }
}
