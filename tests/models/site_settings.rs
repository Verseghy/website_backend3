//! The `site_settings` model (parity NEW-03; ADR 0011 §1-§7, ADR 0019 §5,
//! ADR 0064): the table is empty until the first save, which writes record 1
//! with its revision 1 and a `create` entry without a label, and the public
//! read's live-row finder reads what `find_record` reads; the save passes
//! every check of the safety-net helper (`tests/support/safety_net.rs`) for a
//! user and for the system, its failed first save included; a save compares
//! the version it is based on, the never-saved one before the first save,
//! and two first saves at once write one record, whatever the database's
//! default isolation level, because a save's transaction is `READ
//! COMMITTED` (`begin_save`); a revert before the first
//! save names no revision; stored phones that are no list are an error; the
//! history shows record 1 only; and `App::truncate` empties the table.
//! Every value is invented.

use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::Role,
        revision::{Reason, UnknownRevertOf},
        site_settings::{
            NEVER_SAVED_VERSION, PhoneDraft, RECORD_ID, SiteSettingsInput, SiteSettingsRevision,
        },
    },
    models::{
        activity_log,
        history::HistoryOwner,
        revisions,
        site_settings::{Entity, Model, UnreadablePhones, begin_save},
        stale_save::{self, BasedOn, RecordChanged},
    },
};
use chrono::{TimeDelta, Utc};
use loco_rs::{
    app::Hooks,
    model::{ModelError, ModelResult},
};
use sea_orm::{
    ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction, DbBackend, EntityTrait,
    PaginatorTrait, QueryFilter, QueryOrder, Statement, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    concurrent::{
        commit_once_one_waits, default_isolation_level, isolation_level, until_one_waits,
        with_second_pool,
    },
    safety_net::{
        SafetyNetEntity, assert_create, assert_failed_entry_rolls_back,
        assert_unknown_revert_is_refused, assert_update,
    },
    with_app,
};

/// A filled save: an address, two phones, one with a label, the contact
/// e-mail and the OM identifier with its leading zero.
fn filled() -> SiteSettingsInput {
    SiteSettingsInput::check(
        Some(" 6000 Kecskemét, Próba utca 1. "),
        &[
            PhoneDraft {
                number: "56/514-953",
                label: Some("Titkárság"),
            },
            PhoneDraft {
                number: "20/540-4896",
                label: None,
            },
        ],
        Some("iroda@example.test"),
        None,
        Some("035992"),
    )
    .expect("valid")
}

/// A save based on the never-saved version, as the first save of the empty
/// record sends it.
const FIRST: BasedOn = BasedOn::new(NEVER_SAVED_VERSION, false);

/// Saves `input` in a transaction of its own as `actor`, based on
/// `based_on`, and commits it when the save goes through. The transaction
/// begins as the controller's does ([`begin_save`]).
async fn save(
    db: &DatabaseConnection,
    actor: Actor,
    input: &SiteSettingsInput,
    based_on: BasedOn,
    revert_of: Option<i32>,
) -> ModelResult<Model> {
    let txn = begin_save(db).await.expect("begin");
    let saved = Model::save(&txn, actor, input, based_on, revert_of, None).await;
    match &saved {
        Ok(_) => txn.commit().await.expect("commit"),
        Err(_) => txn.rollback().await.expect("roll back"),
    }
    saved
}

/// A save based on the stored version of the record.
async fn stored_version(db: &DatabaseConnection) -> BasedOn {
    let record = Model::find_record(db)
        .await
        .expect("read")
        .expect("the record");
    BasedOn::new(record.updated_at.to_utc(), false)
}

/// The number of rows of `table`.
async fn count(db: &DatabaseConnection, table: &str) -> i64 {
    db.query_one_raw(Statement::from_string(
        DbBackend::Postgres,
        format!("SELECT count(*) FROM {table}"),
    ))
    .await
    .expect("count")
    .expect("one row")
    .try_get_by_index(0)
    .expect("a count")
}

/// The site settings under the safety-net helper: the create is the first
/// save, and each update appends to the address and moves the OM identifier
/// to the other of two values.
struct SettingsSaves;

impl SafetyNetEntity for SettingsSaves {
    type Snapshot = SiteSettingsRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        Model::save(
            txn,
            actor,
            &filled(),
            FIRST,
            None,
            Some("site-settings-safety-net".to_owned()),
        )
        .await
        .map(|record| record.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        assert_eq!(id, RECORD_ID);
        let current = Model::find_record(txn)
            .await?
            .ok_or(ModelError::EntityNotFound)?;
        let address = format!("{} +", current.address.as_deref().unwrap_or_default());
        let om = if current.om_identifier.as_deref() == Some("035992") {
            "000001"
        } else {
            "035992"
        };
        let phones: Vec<_> = current.phones()?;
        let drafts: Vec<_> = phones
            .iter()
            .map(|phone| PhoneDraft {
                number: &phone.number,
                label: phone.label.as_deref(),
            })
            .collect();
        let next = SiteSettingsInput::check(
            Some(&address),
            &drafts,
            current.contact_email.as_deref(),
            current.footer_email.as_deref(),
            Some(om),
        )
        .expect("valid");
        let based_on = BasedOn::new(current.updated_at.to_utc(), false);
        Model::save(txn, actor, &next, based_on, revert_of, None)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["address".to_owned(), "om_identifier".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> SiteSettingsRevision {
        Entity::find_by_id(id)
            .one(db)
            .await
            .expect("read the record")
            .expect("the record exists")
            .revision_snapshot()
            .expect("readable phones")
    }

    fn label(&self, _snapshot: &SiteSettingsRevision) -> Option<String> {
        // The record has no name: the log names it by its type (ADR 0011 §5).
        None
    }
}

/// Runs the safety-net checks one by one for `actor`: a refused first save
/// writes nothing, then the first save, two updates, the second a revert, a
/// revert to a revision the record lacks, and a refused update. The table
/// takes one record, so the failed create comes first, while it is empty.
async fn assert_settings_safety_net(db: &DatabaseConnection, actor: Actor) {
    assert_failed_entry_rolls_back(db, &SettingsSaves, actor, None).await;
    let id = assert_create(db, &SettingsSaves, actor).await;
    assert_eq!(id, RECORD_ID);
    assert_update(db, &SettingsSaves, actor, id, None).await;
    assert_update(db, &SettingsSaves, actor, id, Some(1)).await;
    assert_unknown_revert_is_refused(db, &SettingsSaves, actor, id).await;
    assert_failed_entry_rolls_back(db, &SettingsSaves, actor, Some(id)).await;
    let stored = revisions::Model::for_record(db, "site_settings", id)
        .await
        .expect("revisions");
    assert_eq!(
        stored
            .iter()
            .map(|revision| (revision.revision_no, revision.schema_version))
            .collect::<Vec<_>>(),
        [(1, 1), (2, 1), (3, 1)],
        "{actor:?}"
    );
}

#[tokio::test]
async fn the_save_meets_every_safety_net_check_for_a_user() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        assert_settings_safety_net(&ctx.db, Actor::User(editor.id)).await;
    })
    .await;
}

#[tokio::test]
async fn the_save_meets_every_safety_net_check_for_the_system() {
    with_app(|_router, ctx| async move {
        assert_settings_safety_net(&ctx.db, Actor::System).await;
    })
    .await;
}

#[tokio::test]
async fn the_table_is_empty_until_the_first_save_writes_record_one() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // No migration writes the row: the release-1 seed does, after the
        // cut-over import (the pre-import invariant).
        assert_eq!(Model::find_record(db).await.expect("read"), None);
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let record = save(db, Actor::User(editor.id), &filled(), FIRST, None)
            .await
            .expect("the first save");
        assert_eq!(record.id, RECORD_ID);
        assert_eq!(
            (
                record.address.as_deref(),
                record.contact_email.as_deref(),
                record.footer_email.as_deref(),
                record.om_identifier.as_deref(),
            ),
            (
                Some("6000 Kecskemét, Próba utca 1."),
                Some("iroda@example.test"),
                None,
                Some("035992"),
            )
        );
        assert_eq!(
            record.phones,
            json!([
                {"number": "56/514-953", "label": "Titkárság"},
                {"number": "20/540-4896", "label": null},
            ])
        );
        assert_eq!(
            (record.created_by, record.updated_by),
            (Some(editor.id), Some(editor.id))
        );
        assert_eq!(Model::find_record(db).await.expect("read"), Some(record));
        let entry = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("site_settings"))
            .one(db)
            .await
            .expect("read the entry")
            .expect("the create entry");
        assert_eq!(entry.action(), Ok(Action::Create));
        assert_eq!(entry.entity_id, Some(RECORD_ID));
        assert_eq!(entry.label, None);
        let revision = revisions::Model::for_record(db, "site_settings", RECORD_ID)
            .await
            .expect("revisions")
            .pop()
            .expect("revision 1");
        assert_eq!(revision.reason(), Ok(Reason::Create));
        assert_eq!(entry.revision_id, Some(revision.id));
    })
    .await;
}

#[tokio::test]
async fn the_live_row_finder_reads_what_find_record_reads() {
    // The finder of the public read, `GET /api/v1/settings`: the record has
    // no trash, so its one row is always live, and the finder reads it on
    // its own (the architecture check's rule for a table without a trash).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        assert_eq!(Model::find_live_record(db).await.expect("read"), None);
        let record = save(db, Actor::System, &filled(), FIRST, None)
            .await
            .expect("the first save");
        assert_eq!(
            Model::find_live_record(db).await.expect("read"),
            Some(record)
        );
        // On a transaction too, as the finder takes any connection.
        let txn = db.begin().await.expect("begin");
        assert_eq!(
            Model::find_live_record(&txn).await.expect("read"),
            Model::find_record(&txn).await.expect("read")
        );
        txn.rollback().await.expect("roll back");
    })
    .await;
}

#[tokio::test]
async fn a_save_compares_its_version_with_the_record_and_an_overwrite_goes_through() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        // Before the first save, only the never-saved version is current.
        let older = BasedOn::new(Utc::now() - TimeDelta::days(1), false);
        let refused = save(db, actor, &filled(), older, None)
            .await
            .expect_err("stale");
        assert_eq!(
            stale_save::record_changed(&refused),
            Some(RecordChanged {
                based_on: older.version(),
                stored: NEVER_SAVED_VERSION,
            })
        );
        assert_eq!(count(db, "site_settings").await, 0);
        save(db, actor, &filled(), FIRST, None)
            .await
            .expect("first");
        let stored = stored_version(db).await;
        // Once saved, the never-saved version is stale like any other.
        let refused = save(db, actor, &filled(), FIRST, None)
            .await
            .expect_err("stale");
        assert_eq!(
            stale_save::record_changed(&refused),
            Some(RecordChanged {
                based_on: NEVER_SAVED_VERSION,
                stored: stored.version(),
            })
        );
        assert_eq!(
            (
                count(db, "revisions").await,
                count(db, "activity_log").await
            ),
            (1, 1)
        );
        // The stored version goes through, and so does an overwrite of any.
        save(db, actor, &filled(), stored, None)
            .await
            .expect("current");
        let overwrite = BasedOn::new(NEVER_SAVED_VERSION, true);
        save(db, actor, &filled(), overwrite, None)
            .await
            .expect("overwrite");
        assert_eq!(count(db, "site_settings").await, 1);
        assert_eq!(count(db, "revisions").await, 3);
    })
    .await;
}

#[tokio::test]
async fn a_revert_before_the_first_save_names_no_revision() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for revert_of in [1, 0, -1] {
            let refused = save(db, Actor::System, &filled(), FIRST, Some(revert_of))
                .await
                .expect_err("no revision");
            assert_eq!(
                revisions::unknown_revert_of(&refused),
                Some(UnknownRevertOf { revert_of })
            );
        }
        // An overwrite is refused the same way.
        let overwrite = BasedOn::new(NEVER_SAVED_VERSION, true);
        let refused = save(db, Actor::System, &filled(), overwrite, Some(1))
            .await
            .expect_err("no revision");
        assert!(revisions::unknown_revert_of(&refused).is_some());
        assert_eq!(count(db, "site_settings").await, 0);
    })
    .await;
}

#[tokio::test]
async fn an_update_entry_lists_the_changed_fields_and_one_that_changes_nothing_still_counts() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let actor = Actor::System;
        save(db, actor, &filled(), FIRST, None)
            .await
            .expect("first");
        let empty = SiteSettingsInput::check(None, &[], None, None, None).expect("valid");
        let based_on = stored_version(db).await;
        save(db, actor, &empty, based_on, None)
            .await
            .expect("cleared");
        let based_on = stored_version(db).await;
        save(db, actor, &empty, based_on, None).await.expect("same");
        let entries = activity_log::Entity::find()
            .filter(activity_log::Column::EntityType.eq("site_settings"))
            .order_by_asc(activity_log::Column::Id)
            .all(db)
            .await
            .expect("read the entries");
        let changed: Vec<_> = entries
            .iter()
            .map(|entry| {
                entry
                    .details
                    .as_ref()
                    .and_then(|details| details.get(CHANGED_FIELDS_KEY).cloned())
            })
            .collect();
        assert_eq!(
            changed,
            [
                None,
                Some(json!([
                    "address",
                    "contact_email",
                    "om_identifier",
                    "phones"
                ])),
                Some(json!([])),
            ]
        );
        let cleared = Model::find_record(db).await.expect("read").expect("saved");
        assert_eq!(cleared.phones, json!([]));
        assert_eq!(cleared.phones().expect("readable"), []);
    })
    .await;
}

/// Two first saves at once: the second insert waits for the first one's
/// uncommitted row. Once that commits (`commits`), the second save compares
/// with the committed version and is refused; once it rolls back, the second
/// save is the first. One record and one revision either way.
///
/// The sessions start under `REPEATABLE READ`, as a database default may
/// set it: there the second insert would fail as a serialization failure
/// once the first commits, but the saves' own `READ COMMITTED`
/// ([`begin_save`]) lets the second one see the first one's row.
async fn assert_two_first_saves(commits: bool) {
    with_app(|_router, ctx| async move {
        let ctx = &ctx;
        default_isolation_level(&ctx.db, "repeatable read").await;
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            let first = begin_save(&pool).await.expect("begin the first save");
            Model::save(&first, Actor::System, &filled(), FIRST, None, None)
                .await
                .expect("the first save");
            let second = async {
                let txn = begin_save(&pool).await.expect("begin the second save");
                let outcome = Model::save(&txn, Actor::System, &filled(), FIRST, None, None).await;
                match outcome {
                    Ok(_) => txn.commit().await.expect("commit the second save"),
                    Err(_) => txn.rollback().await.expect("roll the second save back"),
                }
                outcome
            };
            let end_first = async {
                if commits {
                    commit_once_one_waits(&ctx.db, first).await;
                } else {
                    until_one_waits(&ctx.db).await;
                    first.rollback().await.expect("roll the first save back");
                }
            };
            let (outcome, ()) = tokio::join!(second, end_first);
            let stored = stored_version(&ctx.db).await.version();
            if commits {
                let error = outcome.expect_err("the second save is stale");
                assert_eq!(
                    stale_save::record_changed(&error),
                    Some(RecordChanged {
                        based_on: NEVER_SAVED_VERSION,
                        stored,
                    }),
                    "{error:?}"
                );
            } else {
                let record = outcome.expect("the second save is the first");
                assert_eq!(record.updated_at.to_utc(), stored);
            }
            assert_eq!(count(&ctx.db, "site_settings").await, 1);
            assert_eq!(count(&ctx.db, "revisions").await, 1);
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn a_first_save_that_waited_for_another_committed_one_is_refused_as_stale() {
    assert_two_first_saves(true).await;
}

#[tokio::test]
async fn a_first_save_that_waited_for_another_rolled_back_one_is_the_first() {
    assert_two_first_saves(false).await;
}

#[tokio::test]
async fn a_save_s_transaction_is_read_committed_whatever_the_database_default() {
    // A first save that met another one must read that one's row, so the
    // save's transaction sets `READ COMMITTED` itself; a database, role or
    // server default may be stricter.
    with_app(|_router, ctx| async move {
        for level in ["repeatable read", "serializable"] {
            default_isolation_level(&ctx.db, level).await;
            with_second_pool(ctx.config.database.uri.as_str(), 1, |pool| async move {
                // The control: an ordinary transaction gets the default.
                let ordinary = pool.begin().await.expect("begin");
                assert_eq!(isolation_level(&ordinary).await, level);
                ordinary.rollback().await.expect("roll back");
                let save = begin_save(&pool).await.expect("begin a save");
                assert_eq!(isolation_level(&save).await, "read committed", "{level}");
                save.rollback().await.expect("roll back");
            })
            .await;
        }
    })
    .await;
}

#[tokio::test]
async fn stored_phones_that_are_no_list_of_phones_are_an_error_never_a_guess() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO site_settings (id, phones) VALUES (1, '[{\"label\": \"Titkárság\"}]')",
        )
        .await
        .expect("a defective row");
        let record = Model::find_record(db)
            .await
            .expect("read")
            .expect("record 1");
        let error = record.phones().expect_err("no number");
        let ModelError::Any(source) = &error else {
            panic!("{error}");
        };
        assert!(
            source.downcast_ref::<UnreadablePhones>().is_some(),
            "{error}"
        );
        assert!(record.revision_snapshot().is_err());
    })
    .await;
}

#[tokio::test]
async fn the_history_shows_record_one_only_and_truncate_empties_the_table() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Before the first save too: the record is always there to edit.
        for (id, shown) in [(1, true), (0, false), (2, false), (-1, false)] {
            assert_eq!(
                Entity::shows_history(db, id).await.expect("answer"),
                shown,
                "{id}"
            );
        }
        save(db, Actor::System, &filled(), FIRST, None)
            .await
            .expect("first");
        assert_eq!(Entity::find().count(db).await.expect("count"), 1);
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(db).await.expect("count"), 0);
    })
    .await;
}
