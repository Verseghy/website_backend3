//! The user editor's writes of the `users` model (parity RBAC-02, SHR-10;
//! ADR 0006 §7, ADR 0011 §2-§7): `Model::create` and `ActiveModel::edit` pass
//! every check of the safety-net helper (`tests/support/safety_net.rs`) for a
//! user and for the system, with activity entries that have no label, because
//! an account is a person; a new account is pending, and one that
//! `Model::create_with_grants` makes holds its grants from its revision 1,
//! with only its `create` entry (parity AUTH-09); an address that another
//! account has, in the trash too, is `EntityAlreadyExists`, also when the
//! other save is not committed yet; an edit changes the name, the address, the
//! roles and the grants only, of a live account only; a change of the state is
//! saved once, with its `update` entry and the action's entry beside it about
//! the same revision (research: DECISIONS R49 (D210)), and a refused action
//! entry fails the change; and only an active, live holder of the `admin` role
//! counts for the last admin's guard. Every account is invented.

use backend3::{
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{AccountGrants, Permission, Role},
        revision::Reason,
        users::{UserInput, UserRevision},
    },
    models::{
        activity_log::{self, RequestContext},
        revisions,
        users::{ActiveModel, EditUserError, Entity, Model},
    },
};
use loco_rs::model::{ModelError, ModelResult};
use sea_orm::{
    ActiveValue, ColumnTrait, ConnectionTrait, DatabaseConnection, DatabaseTransaction,
    EntityTrait, IntoActiveModel, PaginatorTrait, QueryFilter, QueryOrder, TransactionTrait,
};
use serde_json::json;

use crate::support::{
    admin_probe::account_with,
    concurrent::{until_one_waits, with_second_pool},
    safety_net::{SafetyNetEntity, assert_safety_net},
    with_app,
};

/// The checked input of a new account's `name` and `email`; panics on a
/// refusal.
fn input(name: &str, email: &str) -> UserInput {
    UserInput::check(name, email).unwrap_or_else(|error| panic!("{name} {email}: {error}"))
}

/// Creates and commits an account as the system, and returns the stored row.
pub(super) async fn create(db: &DatabaseConnection, email: &str) -> Model {
    let txn = db.begin().await.expect("begin");
    let user = Model::create(&txn, Actor::System, &input("Próba Anna", email), None)
        .await
        .unwrap_or_else(|error| panic!("create {email}: {error}"));
    txn.commit().await.expect("commit");
    user
}

/// Saves `next` over the account `id`, which then holds nothing, as the system
/// on a transaction of its own, committed only when the save succeeds.
async fn edit(db: &DatabaseConnection, id: i64, next: &UserInput) -> ModelResult<Model> {
    let txn = db.begin().await?;
    let account = ActiveModel {
        id: ActiveValue::Unchanged(id),
        ..Default::default()
    };
    let (none, request) = (AccountGrants::default(), RequestContext::default());
    match account
        .edit(&txn, Actor::System, next, &none, None, request)
        .await
    {
        Ok(user) => {
            txn.commit().await?;
            Ok(user)
        }
        Err(error) => {
            txn.rollback().await?;
            Err(error)
        }
    }
}

/// The stored account `id`.
pub(super) async fn stored(db: &DatabaseConnection, id: i64) -> Model {
    let user = Entity::find_by_id(id).one(db).await;
    user.expect("read the account").expect("the account exists")
}

/// The number of accounts, revisions and activity entries.
async fn totals(db: &DatabaseConnection) -> [u64; 3] {
    [
        Entity::find().count(db).await.expect("accounts"),
        revisions::Entity::find()
            .count(db)
            .await
            .expect("revisions"),
        activity_log::Entity::find().count(db).await.expect("log"),
    ]
}

/// The accounts under the safety-net helper: each update a longer name and
/// address.
pub(super) struct UserSaves;

impl SafetyNetEntity for UserSaves {
    type Snapshot = UserRevision;

    async fn create(&self, txn: &DatabaseTransaction, actor: Actor) -> ModelResult<i64> {
        // A new address each time: the helper creates more than one account.
        let email = format!("{}@example.test", Entity::find().count(txn).await?);
        let request_id = Some("users-safety-net".to_owned());
        Model::create(txn, actor, &input("Próba Anna", &email), request_id)
            .await
            .map(|user| user.id)
    }

    async fn update(
        &self,
        txn: &DatabaseTransaction,
        actor: Actor,
        id: i64,
        revert_of: Option<i32>,
    ) -> ModelResult<()> {
        let current = Model::lock_live_by_id(txn, id).await?;
        let email = current.email.as_deref().expect("a live account has one");
        let next = input(&format!("{} +", current.name), &format!("a{email}"));
        // The roles and the grants go back as they are: a change of them adds
        // entries of its own (`tests/requests/admin_users_grants.rs`).
        let grants = current.grants(txn).await?;
        let request = RequestContext::default();
        current
            .into_active_model()
            .edit(txn, actor, &next, &grants, revert_of, request)
            .await
            .map(|_| ())
    }

    fn changed_fields(&self) -> Vec<String> {
        vec!["email".to_owned(), "name".to_owned()]
    }

    async fn snapshot(&self, db: &DatabaseConnection, id: i64) -> UserRevision {
        let user = stored(db, id).await;
        let grants = user.grants(db).await.expect("the grants");
        user.revision_snapshot(&grants)
    }

    fn label(&self, _snapshot: &UserRevision) -> Option<String> {
        // An account is a person: the log keeps only the id (ADR 0011 §5).
        None
    }
}

#[tokio::test]
async fn the_account_writes_meet_every_safety_net_check_for_a_user_and_for_the_system() {
    with_app(|_router, ctx| async move {
        let editor = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        for actor in [Actor::User(editor.id), Actor::System] {
            assert_safety_net(&ctx.db, &UserSaves, actor).await;
        }
    })
    .await;
}

#[tokio::test]
async fn a_new_account_is_pending_and_holds_nothing() {
    // ADR 0006 §7: active, with no password until a credential is issued.
    with_app(|_router, ctx| async move {
        let user = create(&ctx.db, "Uj@example.test").await;
        assert_eq!(user, stored(&ctx.db, user.id).await);
        assert_eq!(
            (user.name.as_str(), user.email.as_deref(), user.active),
            ("Próba Anna", Some("Uj@example.test"), true)
        );
        assert_eq!(user.password_hash, None);
        assert!(!user.must_change_password);
        assert_eq!(user.temp_password_expires_at, None);
        assert_eq!((user.last_login_at, user.token_version), (None, 0));
        assert_eq!((user.deleted_at, user.anonymised_at), (None, None));
        let grants = user.grants(&ctx.db).await.expect("the grants");
        assert_eq!(grants, AccountGrants::default());
        assert!(!user.verify_password(""));
        let other = create(&ctx.db, "masik@example.test").await;
        assert_ne!(user.pid, other.pid);
    })
    .await;
}

#[tokio::test]
async fn a_new_account_with_grants_holds_them_from_its_revision_1_with_one_entry() {
    // The account-creation task's create (parity AUTH-09): the roles and the
    // grants are part of the create, so its revision 1 holds them and it
    // writes no `roles_changed` or `grants_changed` beside `create`.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let grants = AccountGrants {
            roles: [Role::Writer, Role::Supervisor].into(),
            extra: [Permission::ViewLogs].into(),
        };
        let txn = db.begin().await.expect("begin");
        let next = input("Próba Béla", "bela@example.test");
        let request_id = Some("create-with-grants".to_owned());
        let user = Model::create_with_grants(&txn, Actor::System, &next, &grants, request_id)
            .await
            .expect("create");
        txn.commit().await.expect("commit");
        assert_eq!(user, stored(db, user.id).await);
        assert_eq!(user.grants(db).await.expect("the grants"), grants);
        // Still pending, as every new account (ADR 0006 §7).
        assert_eq!((user.password_hash.as_deref(), user.active), (None, true));
        assert_eq!((user.created_by, user.updated_by), (None, None));

        let saves = revisions::Entity::find()
            .filter(revisions::Column::EntityType.eq("users"))
            .filter(revisions::Column::EntityId.eq(user.id))
            .all(db)
            .await
            .expect("the revisions");
        let [first] = &saves[..] else {
            panic!("one revision expected: {saves:?}");
        };
        assert_eq!((first.revision_no, first.reason.as_str()), (1, "create"));
        assert_eq!(
            first.read_snapshot::<UserRevision>(),
            Ok(user.revision_snapshot(&grants))
        );
        let entries = activity_log::Entity::find().all(db).await.expect("the log");
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| (entry.action().expect("known"), entry.revision_id))
            .collect();
        assert_eq!(shown, [(Action::Create, Some(first.id))]);

        // The same address again is refused like the editor's create, and
        // leaves no role behind.
        let before = totals(db).await;
        let txn = db.begin().await.expect("begin");
        let again = input("Más Béla", "BELA@example.test");
        let refused = Model::create_with_grants(&txn, Actor::System, &again, &grants, None).await;
        assert!(matches!(refused, Err(ModelError::EntityAlreadyExists)));
        txn.rollback().await.expect("rollback");
        assert_eq!(totals(db).await, before);
    })
    .await;
}

#[tokio::test]
async fn an_edit_changes_the_editor_s_four_fields_and_nothing_else() {
    with_app(|_router, ctx| async move {
        let user = account_with(
            &ctx,
            "regi@example.test",
            &[Role::Writer],
            &[Permission::ViewLogs],
            |row| {
                row.password_hash = ActiveValue::Set(Some("invented-hash".to_owned()));
                row.token_version = ActiveValue::Set(7);
                row.active = ActiveValue::Set(false);
            },
        )
        .await;
        // Set on the active model, and never written (SHR-10).
        let mut changed = user.clone().into_active_model();
        changed.active = ActiveValue::Set(true);
        changed.token_version = ActiveValue::Set(99);
        changed.password_hash = ActiveValue::Set(None);
        let next = input("Új Név", "uj@example.test");
        let txn = ctx.db.begin().await.expect("begin");
        let grants = AccountGrants {
            roles: [Role::Writer, Role::Supervisor].into(),
            extra: [Permission::EditMenu].into(),
        };
        let request = RequestContext::default();
        let saved = changed
            .edit(&txn, Actor::System, &next, &grants, None, request)
            .await
            .expect("save");
        txn.commit().await.expect("commit");
        assert_eq!(
            saved,
            Model {
                name: "Új Név".to_owned(),
                email: Some("uj@example.test".to_owned()),
                updated_at: saved.updated_at,
                ..user.clone()
            }
        );
        assert!(saved.updated_at > user.updated_at);
        assert_eq!(saved, stored(&ctx.db, user.id).await);
        assert_eq!(grants, user.grants(&ctx.db).await.expect("the grants"));
    })
    .await;
}

#[tokio::test]
async fn a_change_of_the_state_is_saved_once_with_its_action_beside_the_update() {
    // What the routes make of it is `tests/requests/admin_users_state.rs`.
    // Research: DECISIONS R49 (D210), "Yes, two entries".
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = create(db, "anna@example.test").await;
        let request = RequestContext {
            request_id: Some("users-state".to_owned()),
            ip: "203.0.113.9".parse().ok(),
        };
        let before = totals(db).await;
        for (active, changes) in [(false, 1), (false, 1), (true, 2)] {
            let txn = db.begin().await.expect("begin");
            let locked = Model::lock_live_by_id(&txn, user.id).await.expect("live");
            let changed = locked
                .set_active(&txn, Actor::System, active, request.clone())
                .await
                .expect("set the state");
            txn.commit().await.expect("commit");
            assert_eq!(changed, stored(db, user.id).await);
            // One revocation, by the deactivation.
            assert_eq!((changed.active, changed.token_version), (active, 1));
            assert_eq!(changed.updated_by, None);
            // A revision and two entries for each change, none for the
            // repeated one.
            let [accounts, revisions, entries] = before;
            let expected = [accounts, revisions + changes, entries + 2 * changes];
            assert_eq!(totals(db).await, expected, "{active}");
        }

        let entries = activity_log::Entity::find()
            .filter(activity_log::Column::RequestId.eq("users-state"))
            .order_by_asc(activity_log::Column::Id)
            .all(db)
            .await
            .expect("the entries");
        let shown: Vec<_> = entries.iter().map(activity_log::Model::action).collect();
        assert_eq!(
            shown,
            [
                Ok(Action::Update),
                Ok(Action::UserDeactivated),
                Ok(Action::Update),
                Ok(Action::UserActivated),
            ]
        );
        let saves = revisions::Entity::find()
            .filter(revisions::Column::EntityType.eq("users"))
            .filter(revisions::Column::EntityId.eq(user.id))
            .order_by_asc(revisions::Column::RevisionNo)
            .all(db)
            .await
            .expect("the revisions");
        // The create's, then one for each change.
        assert_eq!(saves.len(), 3);
        for (pair, revision) in entries.chunks(2).zip(&saves[1..]) {
            let [update, action] = pair else {
                panic!("two entries a change: {pair:?}");
            };
            assert_eq!(revision.reason, Reason::Update.as_str());
            assert_eq!(revision.request_id.as_deref(), Some("users-state"));
            for entry in [update, action] {
                assert_eq!(entry.revision_id, Some(revision.id));
                assert_eq!(entry.actor_kind, "system");
                assert_eq!(entry.entity_type.as_deref(), Some("users"));
                assert_eq!(entry.entity_id, Some(user.id));
                assert_eq!(entry.label, None);
                // Written in the save's transaction, so at its instant.
                assert_eq!(entry.occurred_at, revision.created_at);
            }
            // The save's entry is a content entry: what changed, and no
            // client address; the action's is an account entry.
            let changed = json!({ CHANGED_FIELDS_KEY: ["active"] });
            assert_eq!(update.details, Some(changed));
            assert_eq!(update.client_address(), None);
            assert_eq!(action.details, None);
            assert_eq!(action.client_address(), request.ip);
        }
    })
    .await;
}

#[tokio::test]
async fn a_refused_action_entry_rolls_the_whole_change_back() {
    // ADR 0011 §5, §7: the action's entry is part of the save. A trigger that
    // refuses only the action's entry stands in for any failure of its
    // insert, after the row, the revision and the `update` entry are written.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let user = create(db, "anna@example.test").await;
        let before = totals(db).await;
        let txn = db.begin().await.expect("begin");
        // Created in the change's own transaction, so the rollback below
        // removes it again.
        txn.execute_unprepared(
            "CREATE FUNCTION refuse_state_entry() RETURNS trigger LANGUAGE plpgsql AS \
             $$ BEGIN RAISE EXCEPTION 'an invented failure'; END $$; \
             CREATE TRIGGER refuse_state_entry BEFORE INSERT ON activity_log FOR EACH ROW \
             WHEN (NEW.action = 'user_deactivated') EXECUTE FUNCTION refuse_state_entry()",
        )
        .await
        .expect("the refusing trigger");
        let locked = Model::lock_live_by_id(&txn, user.id).await.expect("live");
        let request = RequestContext::default();
        let refused = locked.set_active(&txn, Actor::System, false, request).await;
        let Err(ModelError::DbErr(error)) = refused else {
            panic!("the trigger's refusal: {refused:?}");
        };
        assert!(error.to_string().contains("an invented failure"), "{error}");
        // The caller rolls back on an error, which also drops the trigger.
        txn.rollback().await.expect("roll back");
        assert_eq!(totals(db).await, before);
        assert_eq!(stored(db, user.id).await, user);
    })
    .await;
}

#[tokio::test]
async fn only_an_active_live_admin_counts_for_the_last_one() {
    // ADR 0007 §6: "the last active, live holder of the `admin` role".
    with_app(|_router, ctx| async move {
        let at = || ActiveValue::Set(Some("2026-11-15T08:00:00Z".parse().expect("RFC 3339")));
        let last = account_with(&ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let inactive = account_with(&ctx, "volt@example.test", &[Role::Admin], &[], |row| {
            row.active = ActiveValue::Set(false);
        })
        .await;
        account_with(&ctx, "lomtar@example.test", &[Role::Admin], &[], |row| {
            row.deleted_at = at();
        })
        .await;
        // Every permission is not the role.
        let everything =
            account_with(&ctx, "minden@example.test", &[], &Permission::ALL, |_| {}).await;
        let txn = ctx.db.begin().await.expect("begin");
        for (user, expected) in [(&last, true), (&inactive, false), (&everything, false)] {
            let answer = user.is_last_admin(&txn).await.expect("the holders");
            assert_eq!(answer, expected, "{:?}", user.email);
        }
        txn.rollback().await.expect("roll back");

        account_with(&ctx, "masik@example.test", &[Role::Admin], &[], |_| {}).await;
        let txn = ctx.db.begin().await.expect("begin");
        assert!(!last.is_last_admin(&txn).await.expect("the holders"));
        txn.rollback().await.expect("roll back");
    })
    .await;
}

#[tokio::test]
async fn an_address_is_taken_whatever_its_case_also_by_an_account_in_the_trash() {
    // ADR 0011 §3: unique on lower(email) over every row.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        create(db, "Anna@example.test").await;
        let trashed = create(db, "lomtar@example.test").await;
        let own = create(db, "sajat@example.test").await;
        db.execute_unprepared(&format!(
            "UPDATE users SET deleted_at = CURRENT_TIMESTAMP WHERE id = {}",
            trashed.id
        ))
        .await
        .expect("trash");
        let before = totals(db).await;
        for taken in [
            "Anna@example.test",
            "ANNA@EXAMPLE.TEST",
            "Lomtar@example.test",
        ] {
            let next = input("Próba Béla", taken);
            let txn = db.begin().await.expect("begin");
            let created = Model::create(&txn, Actor::System, &next, None).await;
            txn.rollback().await.expect("roll back");
            for outcome in [created, edit(db, own.id, &next).await] {
                assert!(
                    matches!(outcome, Err(ModelError::EntityAlreadyExists)),
                    "{taken}: {outcome:?}"
                );
            }
        }
        assert_eq!(totals(db).await, before, "a refused save writes nothing");
        assert_eq!(stored(db, own.id).await, own);

        // Its own address in another case is free.
        let capitals = input("Próba Anna", "SAJAT@example.test");
        let saved = edit(db, own.id, &capitals).await.expect("its own address");
        assert_eq!(saved.email.as_deref(), Some("SAJAT@example.test"));
    })
    .await;
}

#[tokio::test]
async fn a_save_that_meets_an_uncommitted_address_waits_for_its_outcome() {
    // The index decides, not a lookup before the write.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let own = create(db, "sajat@example.test").await.id;
        // Two sessions for the two saves; the poll runs on the app's pool.
        with_second_pool(ctx.config.database.uri.as_str(), 2, |pool| async move {
            for (email, commits, second_edits) in [
                ("a@example.test", true, false),
                ("b@example.test", true, true),
                ("c@example.test", false, false),
                ("d@example.test", false, true),
            ] {
                let case = format!("{email} commits: {commits}, the second edits: {second_edits}");
                let first = pool.begin().await.expect("begin the first save");
                Model::create(&first, Actor::System, &input("Első", email), None)
                    .await
                    .unwrap_or_else(|error| panic!("{case}: the first save: {error}"));
                let next = input("Második", &email.to_uppercase());
                let second = async {
                    if second_edits {
                        return edit(&pool, own, &next).await;
                    }
                    let txn = pool.begin().await?;
                    let created = Model::create(&txn, Actor::System, &next, None).await;
                    if created.is_ok() {
                        txn.commit().await?;
                    } else {
                        txn.rollback().await?;
                    }
                    created
                };
                let end_first = async {
                    until_one_waits(db).await;
                    if commits {
                        first.commit().await.expect("commit the first save");
                    } else {
                        first.rollback().await.expect("roll the first save back");
                    }
                };
                let (outcome, ()) = tokio::join!(second, end_first);
                if commits {
                    assert!(
                        matches!(outcome, Err(ModelError::EntityAlreadyExists)),
                        "{case}: {outcome:?}"
                    );
                } else {
                    let saved = outcome.unwrap_or_else(|error| panic!("{case}: {error}"));
                    assert_eq!(saved.email, Some(email.to_uppercase()), "{case}");
                }
            }
        })
        .await;
    })
    .await;
}

#[tokio::test]
async fn only_a_live_account_is_locked_and_saved() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let trashed = create(db, "lomtar@example.test").await.id;
        let anonymised = create(db, "torolt@example.test").await.id;
        for statement in [
            "UPDATE users SET deleted_at = CURRENT_TIMESTAMP".to_owned(),
            format!(
                "UPDATE users SET anonymised_at = CURRENT_TIMESTAMP, email = NULL, \
                 active = false WHERE id = {anonymised}"
            ),
        ] {
            db.execute_unprepared(&statement).await.expect(&statement);
        }
        let before = totals(db).await;
        let next = input("Új Név", "uj@example.test");
        for id in [trashed, anonymised, 999_999] {
            let txn = db.begin().await.expect("begin");
            let locked = Model::lock_live_by_id(&txn, id).await;
            txn.rollback().await.expect("roll back");
            for outcome in [locked, edit(db, id, &next).await] {
                assert!(
                    matches!(outcome, Err(ModelError::EntityNotFound)),
                    "{id}: {outcome:?}"
                );
            }
        }
        assert_eq!(totals(db).await, before, "a refused save writes nothing");

        let txn = db.begin().await.expect("begin");
        let unnamed = ActiveModel::default();
        let (none, request) = (AccountGrants::default(), RequestContext::default());
        let outcome = unnamed
            .edit(&txn, Actor::System, &next, &none, None, request)
            .await;
        let Err(ModelError::Any(error)) = outcome else {
            panic!("{outcome:?}");
        };
        assert_eq!(
            error.downcast_ref::<EditUserError>(),
            Some(&EditUserError::NoId)
        );
        txn.rollback().await.expect("roll back");
    })
    .await;
}
