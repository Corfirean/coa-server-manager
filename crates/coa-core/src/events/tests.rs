use std::cell::RefCell;

use super::*;

const WORLD: &str = "acore_world";

fn shipped_holiday() -> Row {
    Row {
        id: 24,
        name: "Brewfest".into(),
        schedule: Schedule {
            start: None,
            end: None,
            occurence: 525_600,
            length: 21_600,
            holiday_stage: 2,
        },
        world_event: 0,
        disabled: false,
    }
}

/// The row after the SQL of a plan ran.
fn after(row: &Row, choice: Choice, original: &Schedule, disabled: bool) -> Row {
    Row {
        schedule: Schedule::wanted(choice, original),
        disabled,
        ..row.clone()
    }
}

#[test]
fn switching_a_holiday_off_ends_it_in_the_past_and_disables_it() {
    let row = shipped_holiday();
    let plan = plan(WORLD, &row, None, Choice::Off).unwrap();
    assert!(
        plan.sql.contains("end_time='2000-01-02 00:00:00'"),
        "{}",
        plan.sql
    );
    assert!(plan.sql.contains("REPLACE INTO acore_world.disables"));
    assert!(plan.sql.contains("VALUES (9,24,"));
    assert_eq!(plan.keep.unwrap().original.unwrap(), row.schedule);
}

#[test]
fn keeping_a_holiday_on_drops_the_calendar_stage_so_the_server_uses_these_dates() {
    let plan = plan(WORLD, &shipped_holiday(), None, Choice::Always).unwrap();
    assert!(
        plan.sql.contains(
            "start_time='2000-01-02 00:00:00',end_time=NULL,occurence=2592000,length=2592000,holidayStage=0 WHERE eventEntry=24;"
        ),
        "{}",
        plan.sql
    );
    assert!(!plan.sql.contains("disables"));
}

#[test]
fn going_back_to_the_calendar_restores_the_shipped_row_and_forgets_it() {
    let row = shipped_holiday();
    let stored = plan(WORLD, &row, None, Choice::Off).unwrap().keep.unwrap();
    let off = after(&row, Choice::Off, &row.schedule, true);
    let back = plan(WORLD, &off, Some(&stored), Choice::Calendar).unwrap();
    assert!(back.sql.contains(
        "start_time=NULL,end_time=NULL,occurence=525600,length=21600,holidayStage=2 WHERE eventEntry=24;"
    ));
    assert!(back
        .sql
        .contains("DELETE FROM acore_world.disables WHERE sourceType=9 AND entry=24;"));
    assert_eq!(back.keep, None);
}

#[test]
fn changing_from_off_to_always_keeps_the_first_original() {
    let row = shipped_holiday();
    let stored = plan(WORLD, &row, None, Choice::Off).unwrap().keep.unwrap();
    let off = after(&row, Choice::Off, &row.schedule, true);
    let always = plan(WORLD, &off, Some(&stored), Choice::Always).unwrap();
    assert!(always.sql.contains("DELETE FROM acore_world.disables"));
    assert_eq!(always.keep.unwrap().original.unwrap(), row.schedule);
}

#[test]
fn a_row_the_server_wrote_again_becomes_the_new_original() {
    let row = shipped_holiday();
    let stored = plan(WORLD, &row, None, Choice::Always)
        .unwrap()
        .keep
        .unwrap();
    let mut updated = row.clone();
    updated.schedule.length = 30_000;
    let again = plan(WORLD, &updated, Some(&stored), Choice::Always).unwrap();
    assert!(again.sql.contains("holidayStage=0"));
    assert_eq!(again.keep.unwrap().original.unwrap().length, 30_000);
}

#[test]
fn nothing_is_written_when_the_row_already_matches() {
    let row = shipped_holiday();
    let stored = plan(WORLD, &row, None, Choice::Off).unwrap().keep.unwrap();
    let off = after(&row, Choice::Off, &row.schedule, true);
    assert_eq!(
        plan(WORLD, &off, Some(&stored), Choice::Off).unwrap().sql,
        ""
    );
}

#[test]
fn a_rewritten_row_without_a_remembered_original_cannot_go_back() {
    let row = shipped_holiday();
    let forced = after(&row, Choice::Always, &row.schedule, false);
    let error = plan(WORLD, &forced, None, Choice::Calendar).unwrap_err();
    assert!(error.to_string().contains("original dates"), "{error}");
    let off = plan(WORLD, &forced, None, Choice::Off).unwrap();
    assert_eq!(off.keep.unwrap().original, None);
}

#[test]
fn events_the_server_runs_itself_are_refused() {
    let mut row = shipped_holiday();
    row.world_event = 5;
    assert!(plan(WORLD, &row, None, Choice::Off).is_err());
    for id in [13, 17, 22, 48, 55, 101, 194, 195, 197, 198] {
        let mut row = shipped_holiday();
        row.id = id;
        assert!(plan(WORLD, &row, None, Choice::Off).is_err(), "{id}");
    }
}

#[test]
fn rotating_events_cannot_be_kept_on_all_the_time() {
    for id in [27, 196] {
        let mut row = shipped_holiday();
        row.id = id;
        row.schedule.holiday_stage = 0;
        assert!(plan(WORLD, &row, None, Choice::Always).is_err(), "{id}");
        assert!(plan(WORLD, &row, None, Choice::Off).is_ok(), "{id}");
    }
}

#[test]
fn a_remembered_date_that_is_not_a_date_never_reaches_sql() {
    let row = shipped_holiday();
    let forced = after(&row, Choice::Always, &row.schedule, false);
    let mut original = row.schedule.clone();
    original.start = Some("2000'; DROP TABLE x;".into());
    let stored = Stored {
        choice: Choice::Always,
        original: Some(original),
    };
    assert!(plan(WORLD, &forced, Some(&stored), Choice::Calendar).is_err());
}

#[test]
fn rows_are_read_from_batch_output() {
    let rows = parse_rows(
        "1\tMidsummer\\tFestival\tNULL\tNULL\t525600\t20160\t1\t0\t0\n18\tCall to Arms\t2010-05-07 13:00:00\t2030-12-31 12:00:00\t60480\t6240\t1\t0\t1",
    )
    .unwrap();
    assert_eq!(rows[0].name, "Midsummer Festival");
    assert_eq!(rows[0].schedule.start, None);
    assert_eq!(rows[1].schedule.end.as_deref(), Some("2030-12-31 12:00:00"));
    assert!(rows[1].disabled && !rows[0].disabled);
    assert!(parse_rows("1\tshort").is_err());
}

/// A database that answers reads with `output` and records writes.
fn fake<'a>(
    output: &'a str,
    writes: &'a RefCell<Vec<String>>,
    fail_writes: bool,
) -> impl Fn(&str) -> Result<String> + 'a {
    move |sql: &str| {
        if sql.starts_with("SELECT") {
            return Ok(output.to_string());
        }
        writes.borrow_mut().push(sql.to_string());
        if fail_writes {
            return Err(Error::Invalid("database command failed".into()));
        }
        Ok(String::new())
    }
}

const SHIPPED_LINE: &str = "24\tBrewfest\tNULL\tNULL\t525600\t21600\t2\t0\t0";
const OFF_LINE: &str =
    "24\tBrewfest\t2000-01-02 00:00:00\t2000-01-02 00:00:00\t525600\t21600\t2\t0\t1";

#[test]
fn a_choice_is_remembered_even_when_the_database_write_fails_and_forgotten_on_calendar() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Settings")).unwrap();
    let writes = RefCell::new(Vec::new());
    assert!(set_with(
        &fake(SHIPPED_LINE, &writes, true),
        dir.path(),
        Mode::Coa,
        24,
        Choice::Off
    )
    .is_err());
    let stored = load(dir.path()).unwrap().realms["coa"][&24].clone();
    assert_eq!(stored.original.unwrap().occurence, 525_600);

    set_with(
        &fake(OFF_LINE, &writes, false),
        dir.path(),
        Mode::Coa,
        24,
        Choice::Calendar,
    )
    .unwrap();
    assert!(load(dir.path()).unwrap().realms["coa"].is_empty());
}

#[test]
fn a_failed_restore_keeps_the_original() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Settings")).unwrap();
    let writes = RefCell::new(Vec::new());
    set_with(
        &fake(SHIPPED_LINE, &writes, false),
        dir.path(),
        Mode::Coa,
        24,
        Choice::Off,
    )
    .unwrap();
    assert!(set_with(
        &fake(OFF_LINE, &writes, true),
        dir.path(),
        Mode::Coa,
        24,
        Choice::Calendar
    )
    .is_err());
    assert!(load(dir.path()).unwrap().realms["coa"][&24]
        .original
        .is_some());
}

#[test]
fn before_a_start_only_rows_that_drifted_are_written_to_the_realms_own_database() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Settings")).unwrap();
    let writes = RefCell::new(Vec::new());
    set_with(
        &fake(SHIPPED_LINE, &writes, false),
        dir.path(),
        Mode::Wildcard,
        24,
        Choice::Off,
    )
    .unwrap();
    assert!(writes.borrow()[0].contains("acore_world_wildcard.game_event"));

    // The extra world of that realm reads the main folder's choices.
    let extra = dir.path().join(".realms").join("wildcard");
    std::fs::create_dir_all(&extra).unwrap();
    writes.borrow_mut().clear();
    assert_eq!(
        reapply_for_start(&fake(OFF_LINE, &writes, false), &extra, 2).unwrap(),
        0
    );
    assert!(writes.borrow().is_empty());
    assert_eq!(
        reapply_for_start(&fake(SHIPPED_LINE, &writes, false), &extra, 2).unwrap(),
        1
    );
    assert!(writes.borrow()[0].contains("REPLACE INTO acore_world_wildcard.disables"));
    // Another realm has no choices of its own.
    assert_eq!(
        reapply_for_start(&fake(SHIPPED_LINE, &writes, false), dir.path(), 1).unwrap(),
        0
    );
}

#[test]
fn an_unreadable_choice_file_is_an_error_instead_of_an_empty_list() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Settings")).unwrap();
    std::fs::write(dir.path().join(FILE), b"{ not json").unwrap();
    let writes = RefCell::new(Vec::new());
    assert!(set_with(
        &fake(SHIPPED_LINE, &writes, false),
        dir.path(),
        Mode::Coa,
        24,
        Choice::Off
    )
    .is_err());
    assert!(writes.borrow().is_empty());
}

/// The whole cycle against a real MySQL server holding a copy of the game's event tables:
/// `COA_EVENTS_MYSQL=<mysql.exe> COA_EVENTS_PORT=<port> cargo test -p coa-core events -- --ignored`
#[test]
#[ignore = "needs a throwaway MySQL server"]
fn live_cycle_on_a_real_database() {
    let exe = std::env::var("COA_EVENTS_MYSQL").expect("path to mysql.exe");
    let port = std::env::var("COA_EVENTS_PORT").expect("port of the throwaway server");
    let sql = move |q: &str| -> Result<String> {
        let out = std::process::Command::new(&exe)
            .args([
                "--no-defaults",
                "--protocol=tcp",
                "-h127.0.0.1",
                "-uroot",
                "--batch",
                "--skip-column-names",
            ])
            .arg(format!("-P{port}"))
            .args(["-e", q])
            .output()?;
        if !out.status.success() {
            return Err(Error::Invalid(
                String::from_utf8_lossy(&out.stderr).into_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    };
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("Settings")).unwrap();
    let dump = || {
        sql("SELECT * FROM acore_world.game_event ORDER BY eventEntry; SELECT * FROM acore_world.disables WHERE sourceType=9;")
            .unwrap()
    };
    let before = dump();

    let listed = list_with(&sql, dir.path(), Mode::Coa).unwrap();
    assert_eq!(
        listed.len(),
        known_ids().len(),
        "every event of the catalogue is in the shipped database"
    );
    assert!(listed
        .iter()
        .all(|e| e.choice == Choice::Calendar && e.can_restore));

    for event in &listed {
        set_with(&sql, dir.path(), Mode::Coa, event.id, Choice::Off).unwrap();
        if event.can_force {
            set_with(&sql, dir.path(), Mode::Coa, event.id, Choice::Always).unwrap();
        }
    }
    let forced = list_with(&sql, dir.path(), Mode::Coa).unwrap();
    assert!(forced.iter().all(|e| e.choice
        == if e.can_force {
            Choice::Always
        } else {
            Choice::Off
        }));
    assert_eq!(reapply_with(&sql, dir.path(), Mode::Coa).unwrap(), 0);

    for event in &listed {
        set_with(&sql, dir.path(), Mode::Coa, event.id, Choice::Calendar).unwrap();
    }
    assert_eq!(dump(), before, "going back restores every row exactly");
    assert!(load(dir.path()).unwrap().realms["coa"].is_empty());
}

#[test]
fn active_events_are_read_from_the_console_whatever_its_language() {
    let out =
        "1 - Midsummer Fire Festival active\r\n24 - Brewfest - Building 激活\r\nNo event found!";
    assert_eq!(crate::ra::parse_active_events(out), vec![1, 24]);
}
