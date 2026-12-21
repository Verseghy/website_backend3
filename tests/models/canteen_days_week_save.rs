//! The week save of the `canteen_days` model, `Model::save_week`, when it
//! meets other saves (parity NEW-11, CAN-02; ADR 0018 §4.4, ADR 0064 §6,
//! recipe 12 step 7 of the project skill): its request tests send one save
//! at a time, so only these show what its locks and its isolation level are
//! for.
//!
//! - A week save whose loaded day another save holds, a single-day edit or
//!   a move to the trash that has not ended, waits for it: once the other
//!   commits, the week save is refused as changed, writing nothing, and
//!   once it rolls back, the week save goes through.
//! - A row that was empty at load, whose date another save took in a row
//!   that is not committed, waits for it in the same way, at the
//!   one-live-day index.
//! - Of two week saves of one day at once, loaded or entered on an empty
//!   row, one saves and the other is refused as changed, never a deadlock
//!   and never an overwrite.
//! - A single-day edit that meets a week save waits until the week save has
//!   committed, and is then refused by its version: the week save holds its
//!   locks until it ends.
//! - Where the sessions start under `REPEATABLE READ`, a week save that
//!   waited is still refused as changed, never a serialization error: it
//!   sets `READ COMMITTED` itself.
//! - The week save holds the dishes of the rows that it writes against a
//!   move to the trash from before its first write until it ends.
//!
//! No test decides an order with a timer: each other save ends only once
//! the database shows the week save waiting for it
//! (`tests/support/concurrent.rs`). Every week is one of 2031, a year that
//! no other test of the canteen days writes, and every name is invented.

use backend3::{
    domain::{
        activity::Actor,
        canteen::{
            week::CanteenWeek,
            week_save::{CheckedWeek, LoadedDay, WeekChanged, WeekRow},
        },
    },
    models::{
        canteen_day_dishes,
        canteen_days::{
            ActiveModel, CanteenDayRow, Entity, Model, begin_trash_step, week_save::WeekRefusal,
        },
        revisions,
        stale_save::{BasedOn, lock_and_check, record_changed},
    },
};
use chrono::NaiveDate;
use sea_orm::{
    ActiveValue, ConnectionTrait, DatabaseConnection, DatabaseTransaction, IntoActiveModel,
    TransactionTrait,
};

use super::canteen_days_write::{FirstSave, create, input, lockable, three_dishes, totals};
use crate::support::{
    concurrent::{default_isolation_level, until_one_waits, until_waiting, with_second_pool},
    with_app,
};

/// The three slots of a row, `None` for an empty one.
type Slots = [Option<i64>; 3];

/// One row of a week save: the index of its weekday from Monday, the day
/// that the editor loaded on it, if any, and its slots.
type Row<'a> = (usize, Option<&'a Model>, Slots);

/// The answer of a week save.
type Saved = Result<Vec<CanteenDayRow>, WeekRefusal>;

/// Week `iso_week` of 2031.
fn week(iso_week: u32) -> CanteenWeek {
    CanteenWeek::new(2031, iso_week).expect("a week of the view")
}

/// The Monday of `week`.
fn monday(week: CanteenWeek) -> NaiveDate {
    week.weekdays()[0]
}

/// The dish ids of `slots` in their order, empty slots skipped.
fn ids(slots: Slots) -> Vec<i64> {
    slots.into_iter().flatten().collect()
}

/// The refusal of a week save whose day of `date` changed since it was
/// loaded.
fn changed(date: NaiveDate) -> Saved {
    Err(WeekRefusal::Changed(WeekChanged { date }))
}

/// The checked save of `rows` in `week`, each loaded day at the version
/// that it had when the test read it; panics on a refusal.
fn checked(week: CanteenWeek, rows: &[Row<'_>]) -> CheckedWeek {
    let rows: Vec<WeekRow> = rows
        .iter()
        .map(|&(index, loaded, slots)| WeekRow {
            date: week.weekdays()[index],
            loaded: loaded.map(|day| LoadedDay {
                id: day.id,
                version: day.updated_at.to_utc(),
            }),
            dish_ids: slots.to_vec(),
        })
        .collect();
    CheckedWeek::check(week, &rows).unwrap_or_else(|error| panic!("{week}: {error}"))
}

/// Runs the week save `week` as the system on `pool`, and returns its
/// answer; panics on a database error, which a save that waited must never
/// give (a deadlock, a serialization failure, a day gone under its write).
async fn save(pool: &DatabaseConnection, week: &CheckedWeek) -> Saved {
    // Boxed, so that the joined futures stay below clippy's `large_futures`.
    Box::pin(Model::save_week(pool, Actor::System, week, None))
        .await
        .unwrap_or_else(|error| panic!("the week save of {} failed: {error}", week.week()))
}

/// Commits or rolls back `txn`, as `how` says.
async fn end(txn: DatabaseTransaction, how: FirstSave) {
    match how {
        FirstSave::Commits => txn.commit().await,
        FirstSave::RollsBack => txn.rollback().await,
    }
    .expect("end the other save");
}

/// The other save that holds a day which the week save loaded.
#[derive(Debug, Clone, Copy)]
enum OtherSave {
    /// The single-day form's edit, as its handler runs it: the version
    /// check under the row's lock, then the edit.
    SingleDayEdit,
    /// The canteen days' move to the trash, in its own transaction.
    Trash,
}

/// Runs `other` on `day` in a transaction of its own on `pool`, and returns
/// the transaction, not ended, so that it holds the day's row.
///
/// - `slots`: the dishes of the single-day edit; the trash ignores them.
async fn begin_other(
    pool: &DatabaseConnection,
    other: OtherSave,
    day: &Model,
    slots: Slots,
) -> DatabaseTransaction {
    match other {
        OtherSave::SingleDayEdit => {
            let txn = pool.begin().await.expect("begin the edit");
            lock_and_check::<Entity>(&txn, day.id, BasedOn::new(day.updated_at.to_utc(), false))
                .await
                .expect("the edit's version is the stored one");
            let date = day.day().expect("a midnight");
            Model::find_live_by_id(&txn, day.id)
                .await
                .expect("live")
                .into_active_model()
                .edit(&txn, Actor::System, &input(date, &slots), None, None)
                .await
                .expect("edited");
            txn
        }
        OtherSave::Trash => {
            let txn = begin_trash_step(pool).await.expect("begin the delete");
            ActiveModel {
                id: ActiveValue::Unchanged(day.id),
                ..Default::default()
            }
            .move_to_trash(&txn, Actor::System, None)
            .await
            .expect("trashed");
            txn
        }
    }
}

/// Creates the day of `date` with `slots` in a transaction of its own on
/// `pool`, and returns the transaction, not ended, so that the day's date
/// is taken by a row that is not committed.
async fn begin_create(
    pool: &DatabaseConnection,
    date: NaiveDate,
    slots: Slots,
) -> DatabaseTransaction {
    let txn = pool.begin().await.expect("begin the other create");
    Model::create(&txn, Actor::System, &input(date, &slots), None)
        .await
        .unwrap_or_else(|error| panic!("{date} is free: {error}"));
    txn
}

/// The ids of the dishes of the live day `id`, in slot order, or `None`
/// when no live day has the id.
async fn live_dishes(db: &DatabaseConnection, id: i64) -> Option<Vec<i64>> {
    Model::find_live_by_id(db, id).await.ok()?;
    Some(
        canteen_day_dishes::Model::dish_ids(db, id)
            .await
            .expect("read the links"),
    )
}

/// The dishes of each live day of `week`, by date.
async fn week_dishes(db: &DatabaseConnection, week: CanteenWeek) -> Vec<Vec<i64>> {
    Model::live_rows_between(db, week.monday(), week.sunday())
        .await
        .expect("read the week")
        .into_iter()
        .map(|row| row.dish_ids)
        .collect()
}

/// The number of revisions of day `id`.
async fn revision_count(db: &DatabaseConnection, id: i64) -> usize {
    revisions::Model::for_record(db, "canteen_days", id)
        .await
        .expect("read the revisions")
        .len()
}

/// Locks row `id` of `table` `FOR NO KEY UPDATE` in `txn`, as a save of it
/// would, so that the saves that need the row next wait for `txn`.
async fn hold_row(txn: &DatabaseTransaction, table: &str, id: i64) {
    let sql = format!("SELECT id FROM {table} WHERE id = {id} FOR NO KEY UPDATE");
    txn.execute_unprepared(&sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

#[tokio::test]
async fn a_week_save_that_meets_another_save_of_a_loaded_day_waits_for_its_outcome() {
    // ADR 0018 §4.4, ADR 0064 §6: the week save locks its loaded days and
    // reads them after the lock, so a save of one of them that has not ended
    // makes it wait. Once that save commits, the day has another version or
    // is in the trash, and the whole week save is refused, never written
    // over it; once it rolls back, the day is as loaded.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let cases = [
            (OtherSave::SingleDayEdit, FirstSave::Commits, week(10)),
            (OtherSave::SingleDayEdit, FirstSave::RollsBack, week(11)),
            (OtherSave::Trash, FirstSave::Commits, week(12)),
            (OtherSave::Trash, FirstSave::RollsBack, week(13)),
        ];
        let other_slots = [Some(soup), Some(dessert), None];
        let week_slots = [Some(main), Some(dessert), None];
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (other, first, week) in cases {
                let case = format!("{other:?}, the other save {first:?}");
                let date = monday(week);
                let day = create(db, Actor::System, date, &[Some(soup), Some(main)]).await;
                let saving = checked(week, &[(0, Some(&day), week_slots)]);
                let [days, links, revisions, entries] = totals(db).await;
                let txn = begin_other(&pool, other, &day, other_slots).await;
                let end_other = async {
                    until_one_waits(db).await;
                    end(txn, first).await;
                };
                let (outcome, ()) = tokio::join!(save(&pool, &saving), end_other);
                match first {
                    FirstSave::Commits => assert_eq!(outcome, changed(date), "{case}"),
                    FirstSave::RollsBack => {
                        let rows = outcome.unwrap_or_else(|refusal| panic!("{case}: {refusal}"));
                        let saved: Vec<(i64, Vec<i64>)> =
                            rows.into_iter().map(|row| (row.id, row.dish_ids)).collect();
                        assert_eq!(saved, [(day.id, ids(week_slots))], "{case}");
                    }
                }
                // Exactly one save wrote: the other one's edit its revision
                // and its entry, its delete its entry alone, or the week
                // save's edit its revision and its entry.
                let (written, stored) = match (other, first) {
                    (OtherSave::SingleDayEdit, FirstSave::Commits) => (1, Some(ids(other_slots))),
                    (OtherSave::Trash, FirstSave::Commits) => (0, None),
                    (_, FirstSave::RollsBack) => (1, Some(ids(week_slots))),
                };
                assert_eq!(
                    totals(db).await,
                    [days, links, revisions + written, entries + 1],
                    "{case}"
                );
                assert_eq!(live_dishes(db, day.id).await, stored, "{case}");
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_row_that_was_empty_at_load_waits_for_an_uncommitted_day_on_its_date() {
    // A day that another editor enters on a row that was empty at load is
    // the one-live-day index's refusal of the week save's create
    // (`canteen_days_live_date`), so the week save waits for the other's
    // row: once it commits, the whole save is refused as changed, and once
    // it rolls back, the week save enters the day.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let cases = [
            (FirstSave::Commits, week(20)),
            (FirstSave::RollsBack, week(21)),
        ];
        let other_slots = [Some(soup), Some(main), None];
        let week_slots = [Some(main), Some(dessert), None];
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (first, week) in cases {
                let date = monday(week);
                let saving = checked(week, &[(0, None, week_slots)]);
                let txn = begin_create(&pool, date, other_slots).await;
                let end_other = async {
                    until_one_waits(db).await;
                    end(txn, first).await;
                };
                let (outcome, ()) = tokio::join!(save(&pool, &saving), end_other);
                let stored = week_dishes(db, week).await;
                match first {
                    FirstSave::Commits => {
                        assert_eq!(outcome, changed(date), "{first:?}");
                        assert_eq!(stored, [ids(other_slots)], "the other's day");
                    }
                    FirstSave::RollsBack => {
                        let rows = outcome.expect("the date was free again");
                        assert_eq!(rows.len(), 1, "{rows:?}");
                        assert_eq!(stored, [ids(week_slots)], "the week save's day");
                    }
                }
            }
        })
        .await;
    })
    .await;
}

/// Runs two week saves on `pool` at once, while `blocker` holds a row that
/// both need first, and ends `blocker` only once both wait for it, so that
/// they meet; returns their answers in the order of `saves`.
///
/// - `db`: a connection outside `pool`, for the poll.
async fn two_saves_at_once(
    db: &DatabaseConnection,
    pool: &DatabaseConnection,
    blocker: DatabaseTransaction,
    saves: &[CheckedWeek; 2],
) -> [Saved; 2] {
    let release = async {
        until_waiting(db, 2).await;
        blocker.rollback().await.expect("release the row");
    };
    let (first, second, ()) = tokio::join!(save(pool, &saves[0]), save(pool, &saves[1]), release);
    [first, second]
}

/// The index of the one save of `outcomes` that went through, once the
/// other was refused as changed on `date`; panics otherwise.
fn winner(outcomes: &[Saved; 2], date: NaiveDate) -> usize {
    let refused = changed(date);
    match outcomes {
        [Ok(_), other] if *other == refused => 0,
        [other, Ok(_)] if *other == refused => 1,
        _ => panic!("one save goes through and the other is refused: {outcomes:?}"),
    }
}

#[tokio::test]
async fn of_two_week_saves_of_one_day_at_once_one_saves_and_the_other_is_refused() {
    // Two editors save the same week. Each holds what it read only by its
    // locks: a save that took its loaded day's lock in a weaker mode would
    // deadlock with the other at its write, and one that took none would
    // write over the other's day. A row entered on both, empty at load,
    // meets the one-live-day index. A third transaction holds the row that
    // both need first until both wait for it, so the two really meet.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        // Both differ from the loaded day's dishes, so both would write.
        let slots = [
            [Some(main), Some(dessert), None],
            [Some(soup), Some(dessert), None],
        ];
        let loaded_week = week(30);
        let day = create(
            db,
            Actor::System,
            monday(loaded_week),
            &[Some(soup), Some(main)],
        )
        .await;
        let empty_week = week(31);
        let [days, links, revisions, entries] = totals(db).await;
        with_second_pool(ctx.config.database.uri.as_str(), 3, |pool| async move {
            // A loaded day: both wait for its row's lock.
            let saves = slots.map(|row| checked(loaded_week, &[(0, Some(&day), row)]));
            let blocker = pool.begin().await.expect("begin the blocker");
            hold_row(&blocker, "canteen_days", day.id).await;
            let outcomes = two_saves_at_once(db, &pool, blocker, &saves).await;
            let won = winner(&outcomes, monday(loaded_week));
            assert_eq!(live_dishes(db, day.id).await, Some(ids(slots[won])));
            assert_eq!(
                revision_count(db, day.id).await,
                2,
                "the create and one edit"
            );

            // An empty row: both wait for the lock of a dish that both name.
            let saves = slots.map(|row| checked(empty_week, &[(0, None, row)]));
            let blocker = pool.begin().await.expect("begin the blocker");
            hold_row(&blocker, "dishes", dessert).await;
            let outcomes = two_saves_at_once(db, &pool, blocker, &saves).await;
            let won = winner(&outcomes, monday(empty_week));
            assert_eq!(week_dishes(db, empty_week).await, [ids(slots[won])]);
        })
        .await;
        // The winners wrote an edit and a new day, with their revisions and
        // entries; the refused saves wrote nothing.
        assert_eq!(
            totals(db).await,
            [days + 1, links + 2, revisions + 2, entries + 2]
        );
    })
    .await;
}

#[tokio::test]
async fn a_single_day_edit_that_meets_a_week_save_waits_and_is_refused_by_its_version() {
    // The week save holds its loaded days until it ends. Here it waits for
    // another editor's uncommitted day on its Tuesday after it has edited
    // its Monday, and a single-day edit of that Monday, based on the version
    // that both loaded, comes meanwhile: it waits for the week save, and
    // once that commits, its version check finds the week save's version
    // and refuses it.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let week = week(40);
        let day = create(db, Actor::System, monday(week), &[Some(soup), Some(main)]).await;
        let week_slots = [Some(main), Some(dessert), None];
        let saving = checked(week, &[(0, Some(&day), week_slots), (1, None, week_slots)]);
        // The version that the week save and the single-day edit loaded.
        let based_on = BasedOn::new(day.updated_at.to_utc(), false);
        let id = day.id;
        with_second_pool(ctx.config.database.uri.as_str(), 3, |pool| async move {
            let tuesday = week.weekdays()[1];
            let blocker = begin_create(&pool, tuesday, [Some(soup), Some(dessert), None]).await;
            let single_day_edit = async {
                // The week save waits for Tuesday, holding its Monday.
                until_one_waits(db).await;
                let txn = pool.begin().await.expect("begin the edit");
                let checked = lock_and_check::<Entity>(&txn, id, based_on).await;
                txn.rollback().await.expect("roll the edit back");
                checked
            };
            let release = async {
                until_waiting(db, 2).await;
                blocker
                    .rollback()
                    .await
                    .expect("roll the other create back");
            };
            let (saved, edited, ()) = tokio::join!(save(&pool, &saving), single_day_edit, release);
            let rows = saved.expect("Tuesday was free again");
            assert_eq!(rows.len(), 2, "{rows:?}");
            let error = edited.expect_err("the week save changed the version");
            assert!(record_changed(&error).is_some(), "{error}");
        })
        .await;
        assert_eq!(live_dishes(db, id).await, Some(ids(week_slots)));
        assert_eq!(
            revision_count(db, id).await,
            2,
            "the create and the week's edit"
        );
    })
    .await;
}

#[tokio::test]
async fn a_week_save_that_waited_is_refused_as_changed_under_repeatable_read_too() {
    // The sessions start under `REPEATABLE READ`, as a setting of the
    // server, the database or the role may make them. A locking read of a
    // row that another transaction changed and committed after the read's
    // snapshot then fails with a serialization error, a `500`. The week save
    // begins its own transaction under `READ COMMITTED`, so it reads the
    // day as the other save left it and answers `409`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        default_isolation_level(db, "repeatable read").await;
        let cases = [
            (OtherSave::SingleDayEdit, week(45)),
            (OtherSave::Trash, week(46)),
        ];
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (other, week) in cases {
                let date = monday(week);
                let day = create(db, Actor::System, date, &[Some(soup), Some(main)]).await;
                let saving = checked(week, &[(0, Some(&day), [Some(main), Some(dessert), None])]);
                let txn = begin_other(&pool, other, &day, [Some(soup), Some(dessert), None]).await;
                let end_other = async {
                    until_one_waits(db).await;
                    end(txn, FirstSave::Commits).await;
                };
                let (outcome, ()) = tokio::join!(save(&pool, &saving), end_other);
                assert_eq!(outcome, changed(date), "{other:?}");
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn the_dishes_of_a_week_save_stay_locked_against_the_trash_until_it_ends() {
    // The week save locks every dish of every row that it writes `FOR
    // SHARE` before its first write, as a single-day save does (a row that
    // keeps its stored dishes writes nothing and locks none: research:
    // DECISIONS R73 (D343)), so none can go to the trash
    // (whose lock is `FOR NO KEY UPDATE`) until it ends, while another save
    // may still use them. Here the save waits at its Monday's create for
    // another editor's uncommitted day, and Friday's dishes, which only that
    // first lock has taken by then, are held all the same.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let [soup, main, dessert] = three_dishes(db).await;
        let [other_soup, other_main, _] = three_dishes(db).await;
        let week = week(50);
        let saving = checked(
            week,
            &[
                (0, None, [Some(main), Some(dessert), None]),
                (4, None, [Some(other_soup), Some(other_main), None]),
            ],
        );
        let fridays = [other_soup, other_main];
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let blocker = begin_create(&pool, monday(week), [Some(soup), Some(main), None]).await;
            let probe = async {
                until_one_waits(db).await;
                let mut held = Vec::new();
                for dish in fridays {
                    held.push((
                        lockable(db, dish, "FOR NO KEY UPDATE").await,
                        lockable(db, dish, "FOR SHARE").await,
                    ));
                }
                blocker
                    .rollback()
                    .await
                    .expect("roll the other create back");
                held
            };
            let (outcome, held) = tokio::join!(save(&pool, &saving), probe);
            assert_eq!(
                held,
                [(0, 1), (0, 1)],
                "Friday's dishes while the save waits"
            );
            let rows = outcome.expect("Monday was free again");
            assert_eq!(rows.len(), 2, "{rows:?}");
        })
        .await;
        for dish in fridays {
            assert_eq!(
                lockable(db, dish, "FOR NO KEY UPDATE").await,
                1,
                "dish {dish} after the save"
            );
        }
    })
    .await;
}
