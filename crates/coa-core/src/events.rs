//! In-game events (holidays, Darkmoon Faire, recurring world activities) the server owner can switch.
//!
//! The server reads events from `game_event` of a realm's world database when it starts. The owner can leave an event
//! on its calendar, switch it off, or keep it on all the time. The choice lives in `Settings/events.json` of the
//! server's main folder together with the row as it was, so it survives server updates that write the rows again and
//! can be undone.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::db::{Account, Db};
use crate::error::{Error, Result};
use crate::fsx;
use crate::realms::Mode;

const FILE: &str = "Settings/events.json";
/// Start date that marks a row the Manager rewrote. No shipped event starts then.
const MARK: &str = "2000-01-02 00:00:00";
/// Occurrence and length (minutes) of an event that is always on: equal values leave no gap between two runs.
const ALWAYS_MINUTES: u64 = 2_592_000;
/// `disables.sourceType` of game events.
const DISABLE_GAME_EVENT: u32 = 9;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Choice {
    Calendar,
    Off,
    Always,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Holidays,
    Darkmoon,
    Battlegrounds,
    World,
    Coa,
}

/// The events an owner may switch. Everything else is driven by the server's own code (invasions, war efforts, arena
/// seasons, fortress phases, class trainers) and switching it by hand would break its stages.
#[derive(Debug, Clone, Copy)]
pub struct Known {
    pub id: u16,
    pub group: Group,
    /// Whether "always on" makes sense: alternatives of one slot and rotating stock must not all run at once.
    pub can_force: bool,
}

pub fn known(id: u16) -> Option<Known> {
    let (group, can_force) = match id {
        1 | 2 | 6..=12 | 24 | 26 | 50..=52 | 70 | 72 | 91 => (Group::Holidays, true),
        3..=5 | 23 | 71 | 77 => (Group::Darkmoon, true),
        18..=21 | 53 | 54 => (Group::Battlegrounds, true),
        // Edge of Madness: four bosses that take turns in one place.
        27..=30 => (Group::World, false),
        14..=16 | 25 | 33..=45 | 62..=64 | 73 | 74 | 78..=82 | 85..=90 => (Group::World, true),
        191..=193 => (Group::Coa, true),
        // Black market stock that rotates hourly.
        196 => (Group::Coa, false),
        _ => return None,
    };
    Some(Known {
        id,
        group,
        can_force,
    })
}

fn known_ids() -> Vec<u16> {
    (1..=255).filter(|id| known(*id).is_some()).collect()
}

/// The parts of a `game_event` row the Manager may rewrite.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Schedule {
    pub start: Option<String>,
    pub end: Option<String>,
    pub occurence: u64,
    pub length: u64,
    pub holiday_stage: u8,
}

impl Schedule {
    fn is_off(&self) -> bool {
        self.start.as_deref() == Some(MARK) && self.end.as_deref() == Some(MARK)
    }

    fn is_always(&self) -> bool {
        self.start.as_deref() == Some(MARK)
            && self.end.is_none()
            && self.occurence == ALWAYS_MINUTES
            && self.length == ALWAYS_MINUTES
            && self.holiday_stage == 0
    }

    fn is_rewritten(&self) -> bool {
        self.is_off() || self.is_always()
    }

    /// The row `choice` asks for. `original` is the row as the server shipped it.
    fn wanted(choice: Choice, original: &Schedule) -> Schedule {
        match choice {
            Choice::Calendar => original.clone(),
            Choice::Off => Schedule {
                start: Some(MARK.into()),
                end: Some(MARK.into()),
                ..original.clone()
            },
            Choice::Always => Schedule {
                start: Some(MARK.into()),
                end: None,
                occurence: ALWAYS_MINUTES,
                length: ALWAYS_MINUTES,
                holiday_stage: 0,
            },
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub id: u16,
    pub name: String,
    pub schedule: Schedule,
    /// 0 for a calendar event; anything else is run by the server itself.
    pub world_event: u8,
    pub disabled: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Stored {
    pub choice: Choice,
    /// Missing when the row was already rewritten before anything was remembered.
    #[serde(default)]
    pub original: Option<Schedule>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct Choices {
    #[serde(default)]
    realms: BTreeMap<String, BTreeMap<u16, Stored>>,
}

/// What has to happen to make a row match a choice.
#[derive(Debug, PartialEq, Eq)]
pub struct Plan {
    /// SQL against the realm's world database; empty when it already matches.
    pub sql: String,
    /// What to remember; `None` forgets the event.
    pub keep: Option<Stored>,
}

fn timestamp_ok(value: &str) -> bool {
    value.len() == 19
        && value.bytes().zip(b"0000-00-00 00:00:00").all(|(c, p)| {
            if *p == b'0' {
                c.is_ascii_digit()
            } else {
                c == *p
            }
        })
}

fn sql_time(value: &Option<String>) -> Result<String> {
    match value {
        None => Ok("NULL".into()),
        Some(t) if timestamp_ok(t) => Ok(format!("'{t}'")),
        Some(_) => Err(Error::Invalid(format!(
            "{FILE} holds a date that cannot be read."
        ))),
    }
}

pub fn plan(world: &str, row: &Row, stored: Option<&Stored>, choice: Choice) -> Result<Plan> {
    let known = known(row.id)
        .filter(|_| row.world_event == 0)
        .ok_or_else(|| Error::Invalid("This event is run by the server itself.".into()))?;
    if choice == Choice::Always && !known.can_force {
        return Err(Error::Invalid(
            "This event cannot be kept on all the time.".into(),
        ));
    }
    // A row that is not rewritten is the server's own, possibly newer than what was remembered.
    let original = if row.schedule.is_rewritten() {
        stored.and_then(|s| s.original.clone())
    } else {
        Some(row.schedule.clone())
    };
    let wanted = match (&original, choice) {
        (Some(original), _) => Schedule::wanted(choice, original),
        (None, Choice::Calendar) => {
            return Err(Error::Invalid(
                "The original dates of this event are not known any more. A server update brings them back.".into(),
            ))
        }
        (None, _) => Schedule::wanted(choice, &row.schedule),
    };

    let id = row.id;
    let mut sql = String::new();
    if wanted != row.schedule {
        sql.push_str(&format!(
            "UPDATE {world}.game_event SET start_time={},end_time={},occurence={},length={},holidayStage={} WHERE eventEntry={id};",
            sql_time(&wanted.start)?,
            sql_time(&wanted.end)?,
            wanted.occurence,
            wanted.length,
            wanted.holiday_stage,
        ));
    }
    if choice == Choice::Off && !row.disabled {
        sql.push_str(&format!(
            "REPLACE INTO {world}.disables (sourceType,entry,flags,params_0,params_1,comment) VALUES ({DISABLE_GAME_EVENT},{id},0,'','','CoA Manager');"
        ));
    } else if choice != Choice::Off && row.disabled {
        sql.push_str(&format!(
            "DELETE FROM {world}.disables WHERE sourceType={DISABLE_GAME_EVENT} AND entry={id};"
        ));
    }
    let keep = (choice != Choice::Calendar).then_some(Stored { choice, original });
    Ok(Plan { sql, keep })
}

fn query_rows_sql(world: &str, ids: &[u16]) -> String {
    let ids = ids.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    format!(
        "SELECT e.eventEntry,IFNULL(e.description,''),e.start_time,e.end_time,e.occurence,e.length,e.holidayStage,e.world_event,\
         EXISTS(SELECT 1 FROM {world}.disables d WHERE d.sourceType={DISABLE_GAME_EVENT} AND d.entry=e.eventEntry) \
         FROM {world}.game_event e WHERE e.eventEntry IN ({ids}) ORDER BY e.eventEntry;"
    )
}

/// Rows of `--batch --skip-column-names` output.
pub fn parse_rows(output: &str) -> Result<Vec<Row>> {
    let bad = || Error::Invalid("The event list of the world database could not be read.".into());
    let time = |v: &str| (v != "NULL").then(|| v.to_string());
    output
        .lines()
        .filter(|line| !line.trim().is_empty())
        .map(|line| {
            let f: Vec<&str> = line.trim_end_matches('\r').split('\t').collect();
            let [id, name, start, end, occurence, length, stage, world_event, disabled] = f[..]
            else {
                return Err(bad());
            };
            Ok(Row {
                id: id.parse().map_err(|_| bad())?,
                name: name
                    .replace("\\t", " ")
                    .replace("\\n", " ")
                    .replace("\\\\", "\\"),
                schedule: Schedule {
                    start: time(start),
                    end: time(end),
                    occurence: occurence.parse().map_err(|_| bad())?,
                    length: length.parse().map_err(|_| bad())?,
                    holiday_stage: stage.parse().map_err(|_| bad())?,
                },
                world_event: world_event.parse().map_err(|_| bad())?,
                disabled: disabled == "1",
            })
        })
        .collect()
}

/// The folder that owns the choices: an extra world (`<server>/.realms/<name>`) belongs to `<server>`.
fn main_folder(root: &Path) -> PathBuf {
    if crate::launcher::settings::is_extra_world(root) {
        if let Some(main) = root.parent().and_then(Path::parent) {
            return main.to_path_buf();
        }
    }
    root.to_path_buf()
}

fn load(root: &Path) -> Result<Choices> {
    let path = main_folder(root).join(FILE);
    if !path.is_file() {
        return Ok(Choices::default());
    }
    // Not replaced by an empty list on error: that would forget how to undo the rewritten events.
    fsx::read_json(&path).map_err(|_| Error::Invalid(format!("{FILE} could not be read.")))
}

fn remember(root: &Path, realm: Mode, id: u16, keep: Option<Stored>) -> Result<()> {
    let mut choices = load(root)?;
    let events = choices.realms.entry(realm.name().into()).or_default();
    match keep {
        Some(stored) => events.insert(id, stored),
        None => events.remove(&id),
    };
    let path = main_folder(root).join(FILE);
    let text = serde_json::to_vec_pretty(&choices).map_err(|e| Error::Invalid(e.to_string()))?;
    fsx::atomic_write(&path, &text)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    pub id: u16,
    pub name: String,
    pub group: Group,
    pub choice: Choice,
    pub can_force: bool,
    /// False when the original dates are lost, so "calendar" cannot be offered.
    pub can_restore: bool,
}

fn view_of(row: &Row, stored: Option<&Stored>) -> Option<Event> {
    let known = known(row.id).filter(|_| row.world_event == 0)?;
    let choice = match stored {
        Some(s) => s.choice,
        None if row.disabled || row.schedule.is_off() => Choice::Off,
        None if row.schedule.is_always() => Choice::Always,
        None => Choice::Calendar,
    };
    Some(Event {
        id: row.id,
        name: row.name.clone(),
        group: known.group,
        choice,
        can_force: known.can_force,
        can_restore: !row.schedule.is_rewritten() || stored.is_some_and(|s| s.original.is_some()),
    })
}

/// Runs SQL and returns the batch output.
pub type Sql<'a> = dyn Fn(&str) -> Result<String> + 'a;

fn rows(sql: &Sql, world: &str, ids: &[u16]) -> Result<Vec<Row>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    parse_rows(&sql(&query_rows_sql(world, ids))?)
}

pub fn list_with(sql: &Sql, root: &Path, realm: Mode) -> Result<Vec<Event>> {
    let world = realm.schema("world")?;
    let mut choices = load(root)?;
    let stored = choices.realms.remove(realm.name()).unwrap_or_default();
    Ok(rows(sql, world, &known_ids())?
        .iter()
        .filter_map(|row| view_of(row, stored.get(&row.id)))
        .collect())
}

pub fn set_with(sql: &Sql, root: &Path, realm: Mode, id: u16, choice: Choice) -> Result<()> {
    let world = realm.schema("world")?;
    let row = rows(sql, world, &[id])?
        .pop()
        .ok_or_else(|| Error::Invalid("This realm does not have that event.".into()))?;
    let stored = load(root)?
        .realms
        .remove(realm.name())
        .and_then(|mut m| m.remove(&id));
    let plan = plan(world, &row, stored.as_ref(), choice)?;
    // Remember before rewriting, forget after restoring: the original row is never lost in between.
    if plan.keep.is_some() {
        remember(root, realm, id, plan.keep.clone())?;
    }
    if !plan.sql.is_empty() {
        sql(&plan.sql)?;
    }
    if plan.keep.is_none() {
        remember(root, realm, id, None)?;
    }
    Ok(())
}

/// Puts the owner's choices back where a server update or a database restore wrote other values. Returns how many
/// events were changed.
pub fn reapply_with(sql: &Sql, root: &Path, realm: Mode) -> Result<u32> {
    let stored = load(root)?.realms.remove(realm.name()).unwrap_or_default();
    if stored.is_empty() {
        return Ok(0);
    }
    let world = realm.schema("world")?;
    let ids: Vec<u16> = stored.keys().copied().collect();
    let mut changed = 0;
    for row in rows(sql, world, &ids)? {
        let Some(old) = stored.get(&row.id) else {
            continue;
        };
        let Ok(plan) = plan(world, &row, Some(old), old.choice) else {
            continue;
        };
        if plan.keep.as_ref() != Some(old) {
            remember(root, realm, row.id, plan.keep.clone())?;
        }
        if !plan.sql.is_empty() {
            sql(&plan.sql)?;
            changed += 1;
        }
    }
    Ok(changed)
}

fn database(root: &Path) -> Result<Db> {
    // The world schema is named explicitly, so the client must not reroute names to the active realm.
    Ok(Db::from_repack(root, Account::Admin)?.for_realm(Mode::Coa))
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct View {
    pub events: Vec<Event>,
    pub world_running: bool,
    /// Events the running world reports as active right now.
    pub active: Vec<u16>,
}

fn running(root: &Path, realm: Mode) -> bool {
    crate::multiworld::resolve_bot_operation_target(root, realm).is_ok_and(|t| t.running)
}

fn console(root: &Path, realm: Mode) -> Result<crate::ra::Ra> {
    crate::ra::Ra::connect_target(root, Some(realm))
}

pub fn view(root: &Path, realm: Mode) -> Result<View> {
    let db = database(root)?;
    let events = list_with(&|q| db.query(q), root, realm)?;
    let world_running = running(root, realm);
    let active = if world_running {
        // The world may still be starting; the list is only extra information.
        console(root, realm)
            .and_then(|mut ra| ra.active_events())
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    Ok(View {
        events,
        world_running,
        active,
    })
}

/// What a saved choice still needs.
#[derive(Debug, Serialize, PartialEq, Eq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
pub enum Effect {
    /// The world is stopped; it reads the change when it starts.
    NextStart,
    /// The running world already behaves as chosen.
    Now,
    /// The running world needs a restart to behave as chosen.
    Restart,
}

pub fn set(root: &Path, realm: Mode, id: u16, choice: Choice) -> Result<Effect> {
    let db = database(root)?;
    set_with(&|q| db.query(q), root, realm, id, choice)?;
    if !running(root, realm) {
        return Ok(Effect::NextStart);
    }
    // The choice is saved; a console that does not answer only means a restart is needed.
    let told = console(root, realm).and_then(|mut ra| {
        ra.reload_disables()?;
        if choice == Choice::Always && !ra.active_events()?.contains(&id) {
            ra.start_event(id)?;
        }
        Ok(())
    });
    Ok(match (told, choice) {
        // Switching off stops the event in the running world. The other two change dates, read at start only.
        (Ok(()), Choice::Off) => Effect::Now,
        _ => Effect::Restart,
    })
}

/// Start or stop an event in the running world, until its next restart. Returns whether it is active now.
pub fn run_now(root: &Path, realm: Mode, id: u16, start: bool) -> Result<bool> {
    known(id).ok_or_else(|| Error::Invalid("This event is run by the server itself.".into()))?;
    let mut ra = console(root, realm)?;
    if start {
        ra.start_event(id)?;
    } else {
        ra.stop_event(id)?;
    }
    let active = ra.active_events()?.contains(&id);
    if active != start {
        return Err(Error::Invalid(if start {
            "The server did not start the event.".into()
        } else {
            "The server did not stop the event.".into()
        }));
    }
    Ok(active)
}

/// Before a world starts: put the owner's choices for its realm back into its world database.
pub fn reapply_for_start(sql: &Sql, root: &Path, realm_id: u32) -> Result<u32> {
    match [Mode::Coa, Mode::Wildcard, Mode::Reborn]
        .into_iter()
        .find(|m| m.realm_id() == realm_id)
    {
        Some(realm) => reapply_with(sql, root, realm),
        None => Ok(0),
    }
}

/// The same through the Manager's database access, for servers the launcher does not start (Docker).
pub fn reapply_all(root: &Path) -> Result<u32> {
    let choices = load(root)?;
    if choices.realms.values().all(BTreeMap::is_empty) {
        return Ok(0);
    }
    let db = database(root)?;
    let mut changed = 0;
    for realm in crate::realms::state(root)?.modes() {
        changed += reapply_with(&|q| db.query(q), root, realm)?;
    }
    Ok(changed)
}

#[cfg(test)]
mod tests;
