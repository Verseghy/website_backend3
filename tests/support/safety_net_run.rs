//! The run of `tests/requests/safety_net.rs`: one record type of
//! [`super::record_types`] through its life over the HTTP API, held to the
//! rules of ADR 0011.
//!
//! [`Suite::run`] creates one record of **every** type, linked as on the real
//! site (the post has the label and the author, the menu item the page, the
//! canteen day the dish), and takes the record of the type under test through
//! create, update, a new file, revert, delete, restore and permanent delete.
//! After each step it reads the whole history of the database, not only the
//! record's own, so it finds an entry too many as well as a missing one. With
//! the record created, reverted, trashed, restored and purged, it asks every
//! public endpoint and the sitemap which of the records they show, so it finds
//! an endpoint that shows a record which nobody expected there.
//!
//! What it checks:
//!
//! - **The history** (ADR 0011 §4, §5). A create, an update and a revert each
//!   write the next revision and one entry about it, with exactly the changed
//!   fields. A delete, a restore and a purge write one entry and no revision.
//!   What was written before stays as it was.
//! - **The public side** (§3). The live record is shown by exactly the outputs
//!   of its line. A row in the trash is shown by none, neither by itself nor
//!   inside another record, and every other record is shown as before. The run
//!   sets `deleted_at` in the table first, while other records still name the
//!   row, which is what the filters are for and what the admin refuses to
//!   make, and then deletes the record through the API.
//! - **The marks.** The run recognises a record by the texts of its line, and
//!   comes across each of them, in the admin's answer about the record or in a
//!   public output. Without that, a mistyped mark would pass for a record that
//!   nothing shows.
//! - **The trash** (§3, §6). A delete is refused while a live record of
//!   another type needs the record. A deleted record is in the trash's list
//!   and not in the other one, and a restored one the other way round.
//! - **The permanent delete** (§6). It is refused while a record of another
//!   type in the trash needs the record, and every permission together does
//!   not allow it without the `admin` role. It takes the row and the
//!   revisions, or what the type's line says instead, and queues one job with
//!   exactly the files that the record was ever given: until then they stay on
//!   the volume (§3).
//!
//! The run answers what is wrong instead of failing, so that
//! `tests/requests/safety_net/proof.rs` can show that each check finds its
//! fault.
//!
//! What a type does beyond these rules is in its own tests. So is what the run
//! leaves out of ADR 0011: a restore that is refused (§3), and what a line of
//! the list names as left out.

use std::collections::{BTreeMap, BTreeSet};

use axum::{Router, http::Method};
use axum_test::TestServer;
use backend3::{
    app::App,
    domain::{
        activity::{Action, Actor, CHANGED_FIELDS_KEY},
        authz::{Permission, Role},
        base_url::BaseUrl,
        owned_files::FILE_OWNERS,
        revision::Reason,
        storage_rules,
    },
    models::{activity_log, revisions},
    workers::generate_sitemap::{Sitemap, Worker, WorkerArgs},
};
use loco_rs::{
    app::{AppContext, Hooks as _},
    bgworker::BackgroundWorker as _,
};
use sea_orm::{ConnectionTrait as _, DbBackend, EntityTrait as _, QueryOrder as _, Statement};
use serde_json::{Value, json};

use super::{
    CLI_PUBLIC_SITE_URL, TempMedia,
    admin_probe::account_with,
    create_queue_table,
    form_rules::{Answer, Bench, Encoding},
    public_get,
    queued::{queued_context, queued_jobs},
    record_types::{
        ANOTHER_DISH, LIBRARY_FILES, LIBRARY_FOLDER, Purge, RENAMED_NAME, RecordType, Registry,
        Revisions, SITEMAP, Trash, UPLOADED_NAME, World, Writes,
    },
    test_server,
};

/// The name of the job that removes owned files.
const FILE_JOB: &str = "DeleteOwnedFiles";

/// The rows of both history tables, oldest first.
#[derive(Debug, Clone, PartialEq, Eq)]
struct History {
    revisions: Vec<revisions::Model>,
    entries: Vec<activity_log::Model>,
}

impl History {
    /// Reads both tables whole.
    async fn read(ctx: &AppContext) -> Self {
        Self {
            revisions: revisions::Entity::find()
                .order_by_asc(revisions::Column::Id)
                .all(&ctx.db)
                .await
                .expect("read the revisions"),
            entries: activity_log::Entity::find()
                .order_by_asc(activity_log::Column::Id)
                .all(&ctx.db)
                .await
                .expect("read the entries"),
        }
    }
}

/// What a step must write.
struct Expected<'a> {
    /// The number and the reason of its revision.
    revision: Option<(i32, Reason)>,
    /// Its entries.
    actions: &'a [Action],
    /// The changed fields of its first entry, sorted.
    fields: Option<Vec<&'a str>>,
}

/// What the public outputs show.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Shown {
    /// The outputs that show the record of each type.
    by: BTreeMap<&'static str, BTreeSet<&'static str>>,
    /// The outputs that answered `404`.
    not_found: BTreeSet<&'static str>,
}

/// One run: the application, its accounts, the records and what was found.
pub struct Suite<'a> {
    registry: &'a Registry,
    /// The application in production's queue mode, so that a purge's job stays
    /// in the queue.
    server: TestServer,
    ctx: AppContext,
    /// The test's own context, which runs a job at once: the sitemap's.
    inline: &'a AppContext,
    volume: &'a TempMedia,
    /// An account with the `admin` role.
    admin: i64,
    /// An account with every permission and no role.
    editor: i64,
    world: World,
    /// The marks that a text of the run had.
    seen: BTreeSet<String>,
    found: Vec<String>,
}

/// What a refused step must leave as it was: both history tables, and the
/// files of the jobs in the queue.
type Written = (History, Vec<BTreeSet<String>>);

impl<'a> Suite<'a> {
    /// The application on the test's database, without a record yet.
    ///
    /// - `ctx`: the test's context.
    /// - `volume`: its media volume, which the application already uses.
    /// - `registry`: the record types.
    pub async fn new(ctx: &'a AppContext, volume: &'a TempMedia, registry: &'a Registry) -> Self {
        create_queue_table(ctx).await;
        ctx.shared_store.insert(Sitemap {
            media: volume.settings().clone(),
            site: BaseUrl::parse(CLI_PUBLIC_SITE_URL).expect("a base URL"),
            allow_without_import: true,
        });
        for (file, content) in LIBRARY_FILES {
            let path = volume.settings().root.join(file);
            std::fs::create_dir_all(path.parent().expect("a folder")).expect("create the folder");
            std::fs::write(path, content).expect("write the file");
        }
        let sql = "INSERT INTO dishes (name, course) VALUES ('Köret', 1) RETURNING id";
        let mut world = World::default();
        world.insert(ANOTHER_DISH, number(ctx, sql).await);
        let queueing = queued_context(ctx);
        let router = App::routes(&queueing)
            .to_router::<App>(queueing.clone(), Router::new())
            .expect("Loco's middleware stack");
        let admin = account_with(ctx, "admin@example.test", &[Role::Admin], &[], |_| {}).await;
        let everything: Vec<Permission> = Permission::ALL.into_iter().collect();
        let editor = account_with(ctx, "szerk@example.test", &[], &everything, |_| {}).await;
        Self {
            registry,
            server: test_server(router),
            ctx: queueing,
            inline: ctx,
            volume,
            admin: admin.id,
            editor: editor.id,
            world,
            seen: BTreeSet::new(),
            found: Vec::new(),
        }
    }

    /// Takes the record type `name` through its life and answers what is wrong
    /// with it.
    pub async fn run(mut self, name: &str) -> Vec<String> {
        let kind = self.registry.of(name);
        if let Err(stop) = self.life_of(kind).await {
            self.found.push(stop);
        }
        self.found.extend(self.unregistered_history().await);
        self.found
    }

    /// The steps of a life; an error is a step that could not be taken at all.
    async fn life_of(&mut self, kind: &'static RecordType) -> Result<(), String> {
        for other in self.registry.types.clone() {
            let before = History::read(&self.ctx).await;
            self.create(other).await?;
            if other.name == kind.name {
                let mut actions = vec![kind.action(Action::Create)];
                actions.extend(kind.also_logs.map(|(action, _)| action));
                let expected = Expected {
                    revision: Some((1, Reason::Create)),
                    actions: &actions,
                    fields: None,
                };
                self.check_history(kind, "create", &before, &expected).await;
            }
        }
        self.look(kind).await?;
        let live = self.shown().await?;
        self.check_line(kind, &live);

        self.edit(kind).await?;
        self.check_lists(kind, "live", true, false).await?;
        self.look(kind).await?;
        let edited = self.shown().await?;
        self.check_shown("after the revert", &live, &edited);
        self.check_marks(kind);

        if matches!(kind.trash, Trash::Kept) {
            if kind.table.is_some() {
                self.trash_the_row_alone(kind, &live).await?;
            }
            self.check_needed(kind, "delete").await?;
            self.move_to_trash(kind, &live).await?;
            self.restore(kind, &live).await?;
        }
        if !matches!(kind.purge, Purge::None(_)) {
            self.purge(kind, &live).await?;
        }
        Ok(())
    }

    /// Creates the record of `kind`.
    async fn create(&mut self, kind: &'static RecordType) -> Result<(), String> {
        match kind.writes {
            Writes::Records { encoding, create } => {
                let body = create(&self.world);
                let answer = self.send(&Method::POST, kind.path, encoding, &body).await;
                let answer = saved(kind, "create", answer)?;
                let id = answer["id"].as_i64();
                let id = id.ok_or_else(|| format!("{}, create: no id: {answer}", kind.name))?;
                self.world.insert(kind.name, id);
            }
            Writes::OneRecord { id, first, .. } => {
                let mut body = first();
                body["version"] = self.read(kind).await?["version"].clone();
                self.put(kind, "create", &body).await?;
                self.world.insert(kind.name, id);
            }
            Writes::Library { .. } => {
                let path = format!("{}/files?path={LIBRARY_FOLDER}", kind.path);
                let file = Encoding::Multipart;
                let answer = self.send(&Method::POST, &path, file, &Value::Null).await;
                saved(kind, "create", answer)?;
            }
        }
        Ok(())
    }

    /// Updates the record, gives it a new file when it owns one, and saves it
    /// as it was after the create, each with its revision and its entry.
    async fn edit(&mut self, kind: &'static RecordType) -> Result<(), String> {
        if let Writes::Library { .. } = kind.writes {
            let before = History::read(&self.ctx).await;
            let path = format!("{}/rename", kind.path);
            let body = json!({"path": format!("{LIBRARY_FOLDER}/{UPLOADED_NAME}"),
                              "name": RENAMED_NAME});
            let answer = self.send(&Method::POST, &path, Encoding::Json, &body).await;
            saved(kind, "update", answer)?;
            let expected = Expected {
                revision: None,
                actions: &[kind.action(Action::Update)],
                fields: None,
            };
            self.check_history(kind, "update", &before, &expected).await;
            return Ok(());
        }

        let original = self.read(kind).await?;
        let (field, value) = kind.change;
        let mut changed = vec![field];
        let mut number = 2;
        let before = History::read(&self.ctx).await;
        let mut body = body_of(kind, &original, &original);
        body[field] = value();
        self.put(kind, "update", &body).await?;
        let expected = Expected {
            revision: Some((number, Reason::Update)),
            actions: &[Action::Update],
            fields: Some(vec![field]),
        };
        self.check_history(kind, "update", &before, &expected).await;

        if let Some(file) = &kind.file {
            number += 1;
            changed.push(file.field);
            changed.sort_unstable();
            let before = History::read(&self.ctx).await;
            let path = format!("{}/{}", self.record_path(kind), file.route);
            let version = json!({"version": self.read(kind).await?["version"]});
            let form = Encoding::Multipart;
            let answer = self.send(&Method::POST, &path, form, &version).await;
            saved(kind, "new file", answer)?;
            let expected = Expected {
                revision: Some((number, Reason::Update)),
                actions: &[Action::Update],
                fields: Some(vec![file.field]),
            };
            self.check_history(kind, "new file", &before, &expected)
                .await;
        }

        let before = History::read(&self.ctx).await;
        let mut body = body_of(kind, &original, &self.read(kind).await?);
        body["revert_of"] = json!(1);
        self.put(kind, "revert", &body).await?;
        let expected = Expected {
            revision: Some((number + 1, Reason::Revert)),
            actions: &[Action::Revert],
            fields: Some(changed),
        };
        self.check_history(kind, "revert", &before, &expected).await;
        Ok(())
    }

    /// Sets `deleted_at` of the record's row and nothing else, asks the public
    /// side, and clears it again.
    async fn trash_the_row_alone(
        &mut self,
        kind: &'static RecordType,
        live: &Shown,
    ) -> Result<(), String> {
        let table = kind.table.unwrap_or_default();
        let id = self.world.id(kind.name);
        let set = format!("deleted_at = now(), deleted_by = {}", self.admin);
        self.sql(&format!("UPDATE {table} SET {set} WHERE id = {id}"))
            .await;
        let now = self.shown().await?;
        let what = "with only its row in the trash";
        self.check_shown(what, &self.without(live, &[kind]), &now);
        let clear = "deleted_at = NULL, deleted_by = NULL";
        self.sql(&format!("UPDATE {table} SET {clear} WHERE id = {id}"))
            .await;
        let now = self.shown().await?;
        self.check_shown("with its row live again", live, &now);
        Ok(())
    }

    /// Checks that `step` is refused while the records that need this one are
    /// still there, and writes nothing.
    ///
    /// - `step`: `delete`, with those records live, or `purge`, with all of
    ///   them in the trash.
    async fn check_needed(&mut self, kind: &'static RecordType, step: &str) -> Result<(), String> {
        if kind.needed_by.is_empty() {
            return Ok(());
        }
        let before = self.written().await;
        let answer = if step == "delete" {
            self.delete(kind).await
        } else {
            self.step(self.admin, kind, step).await
        };
        if answer.status != 409 || self.written().await != before {
            self.found.push(format!(
                "{}, {step}: records of {:?} need it, but the answer is not a 409 that writes \
                 nothing: {}",
                kind.name,
                kind.needed_by,
                answer.words()
            ));
        }
        if answer.is_saved() {
            return Err(format!(
                "{}, {step}: it was taken too early, the run ends",
                kind.name
            ));
        }
        Ok(())
    }

    /// Deletes the record, after the ones that need it, with the checks.
    async fn move_to_trash(
        &mut self,
        kind: &'static RecordType,
        live: &Shown,
    ) -> Result<(), String> {
        self.delete_dependents(kind).await?;
        let before = History::read(&self.ctx).await;
        self.delete_one(kind).await?;
        let actions = [kind.action(Action::Delete)];
        self.check_history(kind, "delete", &before, &Expected::only(&actions))
            .await;
        self.check_lists(kind, "deleted", false, true).await?;
        let now = self.shown().await?;
        self.check_shown(
            "in the trash",
            &self.without(live, &self.gone_with(kind)),
            &now,
        );
        Ok(())
    }

    /// Restores the record, and the ones that need it after it, with the
    /// checks.
    async fn restore(&mut self, kind: &'static RecordType, live: &Shown) -> Result<(), String> {
        let before = History::read(&self.ctx).await;
        self.take(kind, "restore").await?;
        let actions = [kind.action(Action::Restore)];
        self.check_history(kind, "restore", &before, &Expected::only(&actions))
            .await;
        for dependent in self.dependents(kind) {
            self.take(dependent, "restore").await?;
        }
        self.check_lists(kind, "restored", true, false).await?;
        let now = self.shown().await?;
        self.check_shown("restored", live, &now);
        Ok(())
    }

    /// Deletes the record again and purges it, after the ones that need it,
    /// with the checks.
    async fn purge(&mut self, kind: &'static RecordType, live: &Shown) -> Result<(), String> {
        self.delete_dependents(kind).await?;
        self.delete_one(kind).await?;
        self.check_needed(kind, "purge").await?;
        for dependent in self.dependents(kind) {
            self.take(dependent, "purge").await?;
        }

        let before = self.written().await;
        let answer = self.step(self.editor, kind, "purge").await;
        if answer.status != 403 || self.written().await != before {
            self.found.push(format!(
                "{}, purge: an account without the admin role is not refused with a 403 that \
                 writes nothing: {}",
                kind.name,
                answer.words()
            ));
        }
        self.check_lists(kind, "after a refused purge", false, true)
            .await?;

        let files = self.owned_files(kind);
        if files.is_empty() && kind.file.is_some() {
            self.found.push(format!(
                "{}, before the purge: the file it was given is no longer on the volume",
                kind.name
            ));
        }
        let (history, jobs) = before;
        let id = self.world.id(kind.name);
        self.take(kind, "purge").await?;
        self.check_history(
            kind,
            "purge",
            &history.without_revisions_of(kind, id),
            &Expected::only(&[kind.action(Action::Purge)]),
        )
        .await;
        self.check_row_after_purge(kind, id).await;
        self.check_lists(kind, "purged", false, false).await?;
        let now = self.shown().await?;
        self.check_shown("purged", &self.without(live, &self.gone_with(kind)), &now);
        let mut queued = self.file_jobs().await;
        queued.retain(|job| !jobs.contains(job));
        let expected: Vec<BTreeSet<String>> = [files]
            .into_iter()
            .filter(|files| !files.is_empty())
            .collect();
        if queued != expected {
            self.found.push(format!(
                "{}, purge: expected the file jobs {expected:?}, queued {queued:?}",
                kind.name
            ));
        }
        Ok(())
    }

    /// Checks what the purge left of the row: nothing, or the row of an
    /// anonymised account without the marks of the record.
    async fn check_row_after_purge(&mut self, kind: &'static RecordType, id: i64) {
        let Some(table) = kind.table else { return };
        let sql = format!("SELECT to_jsonb(kept) FROM {table} kept WHERE id = {id}");
        let faults: Vec<String> = match (&kind.purge, row(&self.ctx, &sql).await) {
            (Purge::Anonymises(_), Some(row)) => {
                let unset = ["anonymised_at", "deleted_at"].into_iter();
                let unset = unset.filter(|column| row[*column].is_null());
                let text = row.to_string();
                let marks = (kind.marks)(&self.world).into_iter();
                let left = marks.filter(|mark| text.contains(mark));
                unset
                    .map(|column| format!("has no {column}"))
                    .chain(left.map(|mark| format!("still has {mark:?}")))
                    .collect()
            }
            (Purge::Anonymises(_), None) => vec!["is gone".to_owned()],
            (_, Some(_)) => vec!["is still there".to_owned()],
            (_, None) => Vec::new(),
        };
        let faults = faults.into_iter();
        self.found
            .extend(faults.map(|fault| format!("{}, purge: its row {fault}", kind.name)));
    }

    /// The types whose record must go before that of `kind`, themselves
    /// without dependents.
    fn dependents(&self, kind: &RecordType) -> Vec<&'static RecordType> {
        let names = kind.needed_by.iter();
        names.map(|name| self.registry.of(name)).collect()
    }

    /// `kind`, after the types whose record goes before its own.
    fn gone_with(&self, kind: &'static RecordType) -> Vec<&'static RecordType> {
        self.dependents(kind).into_iter().chain([kind]).collect()
    }

    /// Moves the records that need that of `kind` to the trash.
    async fn delete_dependents(&mut self, kind: &RecordType) -> Result<(), String> {
        for dependent in self.dependents(kind) {
            self.delete_one(dependent).await?;
        }
        Ok(())
    }

    /// Moves the record of `kind` to the trash, which must work.
    async fn delete_one(&mut self, kind: &'static RecordType) -> Result<(), String> {
        let answer = self.delete(kind).await;
        let answer = saved(kind, "delete", answer)?;
        if let Writes::Library { .. } = kind.writes {
            // The item has an id from now on.
            let id = answer["results"][0]["id"].as_i64();
            let id = id.ok_or_else(|| format!("{}, delete: refused: {answer}", kind.name))?;
            self.world.insert(kind.name, id);
        }
        Ok(())
    }

    /// Sends the delete of the record of `kind`.
    async fn delete(&self, kind: &RecordType) -> Answer {
        let (method, path, body) = match kind.writes {
            Writes::Library { .. } => (
                Method::POST,
                format!("{}/delete", kind.path),
                json!({"paths": [format!("{LIBRARY_FOLDER}/{RENAMED_NAME}")]}),
            ),
            _ => (Method::DELETE, self.record_path(kind), Value::Null),
        };
        self.send(&method, &path, Encoding::Json, &body).await
    }

    /// Takes `step`, `restore` or `purge`, with the record of `kind`, which
    /// must work.
    async fn take(&self, kind: &RecordType, step: &str) -> Result<(), String> {
        let answer = self.step(self.admin, kind, step).await;
        saved(kind, step, answer).map(|_| ())
    }

    /// Sends `step`, `restore` or `purge`, of the record of `kind` as the
    /// account `user_id`.
    async fn step(&self, user_id: i64, kind: &RecordType, step: &str) -> Answer {
        let path = format!("{}/{}/{step}", kind.path, self.world.id(kind.name));
        let bench = self.bench(user_id);
        bench
            .send(&Method::POST, &path, Encoding::Json, &Value::Null)
            .await
    }

    /// What the run has written so far.
    async fn written(&self) -> Written {
        (History::read(&self.ctx).await, self.file_jobs().await)
    }

    /// Saves `body` over the record of `kind`.
    async fn put(&self, kind: &RecordType, step: &str, body: &Value) -> Result<Value, String> {
        let path = self.record_path(kind);
        let answer = self.send(&Method::PUT, &path, Encoding::Json, body).await;
        saved(kind, step, answer)
    }

    /// The record of `kind` as the admin reads it.
    async fn read(&self, kind: &RecordType) -> Result<Value, String> {
        self.get(kind, &self.record_path(kind)).await
    }

    /// What the admin API answers for `path`, for a check of `kind`.
    async fn get(&self, kind: &RecordType, path: &str) -> Result<Value, String> {
        let answer = self
            .send(&Method::GET, path, Encoding::Json, &Value::Null)
            .await;
        saved(kind, &format!("GET {path}"), answer)
    }

    /// The path of the record of `kind`.
    fn record_path(&self, kind: &RecordType) -> String {
        match kind.writes {
            Writes::OneRecord { .. } => kind.path.to_owned(),
            _ => format!("{}/{}", kind.path, self.world.id(kind.name)),
        }
    }

    /// Sends a request as the admin.
    async fn send(&self, method: &Method, path: &str, encoding: Encoding, body: &Value) -> Answer {
        self.bench(self.admin)
            .send(method, path, encoding, body)
            .await
    }

    /// The requests of the account `user_id`.
    const fn bench(&self, user_id: i64) -> Bench<'_> {
        Bench {
            server: &self.server,
            ctx: &self.ctx,
            user_id,
        }
    }

    /// Checks that `step`, which began with `before`, wrote what is `expected`
    /// about the record of `kind`, and changed nothing that was there.
    async fn check_history(
        &mut self,
        kind: &'static RecordType,
        step: &str,
        before: &History,
        expected: &Expected<'_>,
    ) {
        let name = kind.name;
        let now = History::read(&self.ctx).await;
        let last = before.revisions.last().map_or(0, |revision| revision.id);
        let (old, new): (Vec<_>, Vec<_>) = now
            .revisions
            .into_iter()
            .partition(|revision| revision.id <= last);
        if old != before.revisions {
            self.found.push(format!(
                "{name}, {step}: expected {} earlier revisions unchanged, found {}",
                before.revisions.len(),
                old.len()
            ));
        }
        let id = match kind.writes {
            // A live file has no id; its entry tells the path.
            Writes::Library { .. } if ["create", "update"].contains(&step) => None,
            _ => Some(self.world.id(name)),
        };
        let wanted: Vec<_> = match (&kind.revisions, expected.revision, id) {
            (Revisions::Kept, Some((number, reason)), Some(id)) => {
                vec![(name.to_owned(), id, number, Ok(reason))]
            }
            _ => Vec::new(),
        };
        let written: Vec<_> = new
            .iter()
            .map(|revision| {
                (
                    revision.entity_type.clone(),
                    revision.entity_id,
                    revision.revision_no,
                    revision.reason(),
                )
            })
            .collect();
        if written != wanted {
            self.found.push(format!(
                "{name}, {step}: expected the revisions {wanted:?}, written {written:?}"
            ));
        }

        let last = before.entries.last().map_or(0, |entry| entry.id);
        let (old, entries): (Vec<_>, Vec<_>) =
            now.entries.into_iter().partition(|entry| entry.id <= last);
        if old != before.entries {
            self.found
                .push(format!("{name}, {step}: an earlier entry changed"));
        }
        let about = id.map(|id| (name.to_owned(), Some(id)));
        let revision = new.first().map(|revision| revision.id);
        let wanted: Vec<_> = expected
            .actions
            .iter()
            .map(|action| {
                (
                    Ok(*action),
                    about.clone(),
                    revision,
                    Ok(Actor::User(self.admin)),
                )
            })
            .collect();
        let written: Vec<_> = entries
            .iter()
            .map(|entry| {
                let about = entry
                    .entity_type
                    .clone()
                    .map(|kind| (kind, entry.entity_id));
                (entry.action(), about, entry.revision_id, entry.actor())
            })
            .collect();
        if written != wanted {
            self.found.push(format!(
                "{name}, {step}: expected the entries {wanted:?}, written {written:?}"
            ));
        }
        if let Some(fields) = &expected.fields {
            let details = entries.first().and_then(|entry| entry.details.as_ref());
            let named = details.map_or(&Value::Null, |details| &details[CHANGED_FIELDS_KEY]);
            let mut named: Vec<&str> = named
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
                .collect();
            named.sort_unstable();
            if named != *fields {
                self.found.push(format!(
                    "{name}, {step}: expected the changed fields {fields:?}, the entry has \
                     {named:?}"
                ));
            }
        }
    }

    /// Checks whether the admin's list and the trash's have the record.
    ///
    /// - `state`: what the record is, for the message.
    /// - `listed`, `trashed`: whether each list must have it.
    async fn check_lists(
        &mut self,
        kind: &'static RecordType,
        state: &str,
        listed: bool,
        trashed: bool,
    ) -> Result<(), String> {
        let path = kind.path;
        let (list, trash, live_id) = match kind.writes {
            // The record is its own list, and has no trash.
            Writes::OneRecord { .. } => return Ok(()),
            Writes::Library { .. } => (
                format!("{path}?path={LIBRARY_FOLDER}"),
                format!("{path}/trash"),
                json!(format!("{LIBRARY_FOLDER}/{RENAMED_NAME}")),
            ),
            Writes::Records { .. } => (
                path.to_owned(),
                format!("{path}?trashed=true"),
                json!(self.world.id(kind.name)),
            ),
        };
        let has = |answer: &Value, id: &Value| {
            let rows = answer["data"].as_array();
            rows.is_some_and(|rows| rows.iter().any(|row| row["id"] == *id))
        };
        let mut checks = vec![(self.get(kind, &list).await?, live_id.clone(), listed, list)];
        // A live file has no id that the trash could list.
        if !(matches!(kind.writes, Writes::Library { .. }) && state == "live") {
            let id = json!(self.world.id(kind.name));
            checks.push((self.get(kind, &trash).await?, id, trashed, trash));
        }
        for (answer, id, expected, list) in checks {
            if has(&answer, &id) != expected {
                let word = if expected { "misses" } else { "still has" };
                self.found
                    .push(format!("{}, {state}: {list} {word} it", kind.name));
            }
        }
        Ok(())
    }

    /// Reads what the admin's screens show of the record of `kind`, for the
    /// marks: the record, or the folder of a live file.
    async fn look(&mut self, kind: &'static RecordType) -> Result<(), String> {
        let path = match kind.writes {
            Writes::Library { .. } => format!("{}?path={LIBRARY_FOLDER}", kind.path),
            _ => self.record_path(kind),
        };
        let text = self.get(kind, &path).await?.to_string();
        let marks = (kind.marks)(&self.world).into_iter();
        self.seen.extend(marks.filter(|mark| text.contains(mark)));
        Ok(())
    }

    /// Checks that the run came across every mark of `kind`.
    fn check_marks(&mut self, kind: &'static RecordType) {
        for mark in (kind.marks)(&self.world) {
            if !self.seen.contains(&mark) {
                self.found.push(format!(
                    "{}: neither its record nor a public output had the text {mark:?}, so the \
                     run cannot recognise it by that",
                    kind.name
                ));
            }
        }
    }

    /// Asks every public output which of the records it shows.
    async fn shown(&mut self) -> Result<Shown, String> {
        let marks: Vec<(&'static str, Vec<String>)> = self
            .registry
            .types
            .iter()
            .map(|kind| (kind.name, (kind.marks)(&self.world)))
            .collect();
        let mut shown = Shown {
            by: marks
                .iter()
                .map(|(name, _)| (*name, BTreeSet::new()))
                .collect(),
            not_found: BTreeSet::new(),
        };
        let mut outputs = vec![(SITEMAP, self.sitemap().await)];
        for (route, address) in &self.registry.public {
            let answer = public_get(&self.server, &address(&self.world)).await;
            match answer.status_code().as_u16() {
                200 => outputs.push((route, answer.text())),
                404 => {
                    shown.not_found.insert(route);
                }
                status => return Err(format!("{route}: answered {status}")),
            }
        }
        for (output, text) in outputs {
            for (name, marks) in &marks {
                for mark in marks.iter().filter(|mark| text.contains(*mark)) {
                    self.seen.insert(mark.clone());
                    shown.by.entry(name).or_default().insert(output);
                }
            }
        }
        Ok(shown)
    }

    /// The sitemap that its job writes now.
    async fn sitemap(&self) -> String {
        Worker::perform_later(self.inline, WorkerArgs {})
            .await
            .expect("the sitemap's job");
        let path = self.volume.settings().root.join(storage_rules::SITEMAP);
        std::fs::read_to_string(path).expect("the sitemap")
    }

    /// Checks that the live record of `kind` is shown where its line says.
    fn check_line(&mut self, kind: &'static RecordType, live: &Shown) {
        let expected: BTreeSet<&str> = kind.outputs().collect();
        let by = &live.by[kind.name];
        if *by != expected {
            self.found.push(format!(
                "{}, live: its line says that it is shown by {expected:?}, it is shown by {by:?}",
                kind.name
            ));
        }
        if !live.not_found.is_empty() {
            self.found.push(format!(
                "live records, but {:?} answered 404",
                live.not_found
            ));
        }
    }

    /// `live` without the records of `gone`: nothing shows them, nor what
    /// their lines say that they hide, nor another record inside one of these,
    /// and the routes that name them answer `404`.
    fn without(&self, live: &Shown, gone: &[&RecordType]) -> Shown {
        let hidden: BTreeSet<&str> = gone
            .iter()
            .flat_map(|kind| kind.hides.iter().copied().chain([kind.name]))
            .collect();
        let not_found: BTreeSet<&'static str> = gone
            .iter()
            .flat_map(|kind| kind.addressed_by.iter().copied())
            .collect();
        let by = live.by.iter().map(|(name, outputs)| {
            let inside = self.registry.of(name).inside.as_ref();
            let without_carrier = inside.filter(|inside| hidden.contains(inside.carrier));
            let is_shown = |output: &&str| {
                !hidden.contains(name)
                    && !not_found.contains(output)
                    && !without_carrier.is_some_and(|inside| inside.outputs.contains(output))
            };
            let rest = outputs.iter().copied().filter(is_shown);
            (*name, rest.collect())
        });
        Shown {
            by: by.collect(),
            not_found,
        }
    }

    /// Checks that the public outputs show what is `expected`.
    ///
    /// - `state`: what the record under test is, for the message.
    fn check_shown(&mut self, state: &str, expected: &Shown, now: &Shown) {
        for (name, by) in &now.by {
            let expected = &expected.by[name];
            for output in by.difference(expected) {
                self.found
                    .push(format!("{state}: {output} shows the record of {name}"));
            }
            for output in expected.difference(by) {
                self.found.push(format!(
                    "{state}: {output} does not show the record of {name}"
                ));
            }
        }
        if now.not_found != expected.not_found {
            self.found.push(format!(
                "{state}: expected a 404 from {:?}, got one from {:?}",
                expected.not_found, now.not_found
            ));
        }
    }

    /// The files on the volume that the record of `kind` owns, below
    /// `media.root`: every file in its type's folders, as the run has one
    /// record of each type.
    fn owned_files(&self, kind: &RecordType) -> BTreeSet<String> {
        FILE_OWNERS
            .iter()
            .filter(|owner| owner.entity == kind.name)
            .flat_map(|owner| {
                let folder = owner.folder.path();
                TempMedia::files(&self.volume.settings().root.join(folder))
                    .into_iter()
                    .map(move |file| format!("{folder}/{}", file.display()))
            })
            .collect()
    }

    /// The paths of each job in the queue that removes owned files.
    async fn file_jobs(&self) -> Vec<BTreeSet<String>> {
        let jobs = queued_jobs(&self.ctx).await;
        jobs.iter()
            .filter(|(name, _, _)| name == FILE_JOB)
            .map(|(_, _, arguments)| {
                let paths = arguments["paths"].as_array().into_iter().flatten();
                paths.filter_map(Value::as_str).map(str::to_owned).collect()
            })
            .collect()
    }

    /// The types that a revision or an entry of the run names and that have no
    /// line.
    async fn unregistered_history(&self) -> Vec<String> {
        let history = History::read(&self.ctx).await;
        let named: BTreeSet<String> = history
            .revisions
            .into_iter()
            .map(|revision| revision.entity_type)
            .chain(
                history
                    .entries
                    .into_iter()
                    .filter_map(|entry| entry.entity_type),
            )
            .collect();
        named
            .into_iter()
            .filter(|name| self.registry.types.iter().all(|kind| kind.name != name))
            .map(|name| format!("{name}: a revision or an entry names it, and it has no line"))
            .collect()
    }

    /// Runs `sql`.
    async fn sql(&self, sql: &str) {
        self.ctx.db.execute_unprepared(sql).await.expect(sql);
    }
}

/// The number that `sql` answers.
async fn number(ctx: &AppContext, sql: &str) -> i64 {
    let statement = Statement::from_string(DbBackend::Postgres, sql);
    let row = ctx.db.query_one_raw(statement).await.expect(sql);
    row.expect(sql).try_get_by_index(0).expect(sql)
}

/// The JSON of the one row that `sql` answers, or `None` without a row.
async fn row(ctx: &AppContext, sql: &str) -> Option<Value> {
    let statement = Statement::from_string(DbBackend::Postgres, sql);
    let row = ctx.db.query_one_raw(statement).await.expect(sql);
    row.map(|row| row.try_get_by_index(0).expect(sql))
}

impl Expected<'_> {
    /// One entry for each of `actions`, and no revision.
    const fn only(actions: &[Action]) -> Expected<'_> {
        Expected {
            revision: None,
            actions,
            fields: None,
        }
    }
}

impl History {
    /// This history without the revisions of the record `id` of `kind`.
    fn without_revisions_of(&self, kind: &RecordType, id: i64) -> Self {
        let mut rest = self.clone();
        rest.revisions.retain(|revision| {
            (revision.entity_type.as_str(), revision.entity_id) != (kind.name, id)
        });
        rest
    }
}

impl RecordType {
    /// The entry of the step that a record type logs as `action`: the media
    /// library has actions of its own (ADR 0011 §5).
    const fn action(&self, action: Action) -> Action {
        if !matches!(self.writes, Writes::Library { .. }) {
            return action;
        }
        match action {
            Action::Create => Action::MediaUpload,
            Action::Update => Action::MediaRename,
            Action::Delete => Action::MediaDelete,
            Action::Restore => Action::MediaRestore,
            Action::Purge => Action::MediaPurge,
            other => other,
        }
    }
}

/// The body of an update that saves the fields of `values`, based on the
/// version of `stored`.
fn body_of(kind: &RecordType, values: &Value, stored: &Value) -> Value {
    let mut body = json!({"version": stored["version"]});
    for field in kind.edited {
        body[*field] = values[*field].clone();
    }
    body
}

/// The JSON of an answer that must be a success, or what it was.
fn saved(kind: &RecordType, step: &str, answer: Answer) -> Result<Value, String> {
    if answer.is_saved() {
        Ok(answer.body)
    } else {
        Err(format!("{}, {step}: {}", kind.name, answer.words()))
    }
}
