//! `staging_seed`: fills an empty staging database with invented content
//! (ADR 0113; research: DECISIONS R80 (D363)).
//!
//! ```sh
//! backend3-cli task staging_seed confirm:<host name of this staging's public address>
//! ```
//!
//! After the go-live step staging holds an empty, migrated database and no
//! uploads. This task gives it posts, pages, authors, labels, colleagues, a
//! menu, notices and the canteen's current week, all invented
//! (`domain::staging_seed::content`), so that it can be clicked through. It
//! is a task of its own because `db seed` creates an account whose password
//! this repository publishes, and so refuses every environment that is not
//! local; both of its refusals stay (ADR 0040 §3). This one creates no
//! account: `create_account` makes the first one afterwards.
//!
//! **It must never run on production**, and staging runs production's image
//! and configuration. Four guards stand in the way, each of which refuses
//! alone (`domain::staging_seed`, ADR 0113 §2):
//!
//! 1. the switch `settings.staging_seed.enabled`, which only staging's
//!    manifests turn on;
//! 2. the configured addresses, none of which may be production's, whatever
//!    the switch says;
//! 3. the argument `confirm`, which must name the host of this backend3;
//! 4. every table that content lives in, which must be empty.
//!
//! The first three are checked before the lock and before any query, and
//! [`fill`] takes the proof that they passed. The fourth is checked in the
//! transaction that writes, after it has locked those tables against every
//! other writer, so nothing can appear in them between the check and the
//! commit.
//!
//! What a run does, all of it under the task lock (ADR 0016 §4):
//!
//! 1. It locks and checks the tables, and prints what it is about to write,
//!    and where.
//! 2. It writes every record through the model that an editor's save uses, as
//!    [`Actor::System`], in one transaction: each has its revisions and its
//!    activity entries, which name the system („Rendszer”). A post or a page
//!    with a body is saved twice, as in the admin: it is created as a draft or
//!    hidden, and the edit after it brings the body, through the content
//!    write service, and publishes it. So revision 2 is the one that shows,
//!    and the log holds the `publish` entry.
//! 3. It gives each post a generated picture (`domain::staging_seed::
//!    placeholder`) through the upload path of the models: the allow-list, the
//!    pixel budget, the optimiser and the free-space reserve all apply. The
//!    posts come last, so that a refusal of anything else comes before any
//!    file is written.
//! 4. It commits, and prints what it wrote and what comes next.
//!
//! **A run that fails leaves nothing.** Its transaction is rolled back, and
//! the pictures that it had stored are removed again, by the same function
//! that removes an editor's replaced image. Three ends leave files behind (ADR
//! 0113 §4):
//!
//! - a process that is killed;
//! - a commit whose answer is lost, after which the rows may exist and need
//!   their pictures, as its message says;
//! - a picture that is in place when the flush of its folder fails
//!   (`store_entity_image`, "Errors"). The call returns an error and no path,
//!   so the run cannot remove that one file, which its message names.
//!
//! A second run is refused, because the tables hold the first one's content.
//! Whoever recreates the database for another run also empties the uploads:
//! the pictures of the run before stay there, and no row names them any more.
//! A run that finds the lock held prints one line and does nothing. It is no
//! `CronJob` task: an operator runs it by hand (`oc exec`), in a backend3 pod,
//! which mounts the uploads volume.

use std::{
    collections::BTreeMap,
    io::{self, Write},
};

use chrono::NaiveDate;
use futures_util::stream;
use loco_rs::prelude::*;
use sea_orm::{ConnectionTrait, DatabaseTransaction, DbBackend, Statement, TryGetable};

use crate::{
    app::clock,
    domain::{
        activity::Actor,
        authors::AuthorInput,
        budapest,
        canteen::CanteenDayInput,
        colleagues::ColleagueInput,
        dishes::DishInput,
        import_mysql::target::{has_rows_statement, lock_statement},
        labels::LabelInput,
        media_rules::EntityImageFolder,
        menu::{MenuItemInput, MenuItemKind},
        notices::NoticeInput,
        owned_files::OwnedPath,
        pages::{PageInput, PageSave},
        posts::{PostFlags, PostInput},
        rich_text::integrity::ContentEntity,
        staging_seed::{
            Addresses, Clearance, Refusal, SKIPPED_RUN, SeedOptions, TASK_NAME,
            content::{
                self, AUTHORS, COLLEAGUES, Counts, DISHES, LABELS, MENU, NOTICES, PAGES, POSTS,
                SampleMenuItem, SamplePage, SamplePost, SampleTarget, WEEK,
            },
            done_notice, guarded_tables, placeholder, plan_notice,
        },
        storage_rules::entity_image_url,
    },
    models::{
        authors, canteen_days, colleagues,
        content::{AdminContent, ContentSanitising, StoredContent},
        dishes, labels,
        media::{BodyError, UploadGate, random_name_bytes, receive_image, store_entity_image},
        menu_items, notices,
        owned_files::delete_unreferenced,
        pages::{self, PageEdit},
        posts::{self, EditedImages, PostEdit},
        task_lock::{TaskLockOutcome, with_task_lock},
    },
    settings::{ImageOptimisationSettings, Settings},
    workers::delete_owned_files::{OwnedFiles, owned_files},
};

/// Whose saves these are: nobody's account, so `created_by` is NULL and the
/// activity log shows „Rendszer” (ADR 0011 §2).
const ACTOR: Actor = Actor::System;

/// The folder of the generated pictures: a post's index image.
const PICTURE_FOLDER: EntityImageFolder = EntityImageFolder::PostIndexImages;

/// The file name that a generated picture is received under. Only its
/// extension counts: the stored name is random, as an upload's is.
const PICTURE_FILE_NAME: &str = "staging-seed.png";

/// How long the task waits for the lock on the guarded tables. A server that
/// is just answering a sign-in holds one of them for milliseconds; a longer
/// holder is a migration or an import, and this run has no business beside
/// either.
const LOCK_TIMEOUT: &str = "SET LOCAL lock_timeout = '10s'";

/// The task: `backend3-cli task staging_seed confirm:<host name>`.
pub struct StagingSeed;

#[async_trait]
impl Task for StagingSeed {
    fn task(&self) -> TaskInfo {
        TaskInfo {
            name: TASK_NAME.to_owned(),
            detail: "STAGING ONLY: fills an empty staging database with made-up content (ADR \
                     0113); refuses production, a database that holds a row, and a run that does \
                     not name this backend3: confirm:<host name of its public address>"
                .to_owned(),
        }
    }

    /// Checks the argument and the three guards that need no database, then
    /// fills the database under the task lock ([`fill`]), printing to stdout.
    ///
    /// - `ctx`: the application context: the database, the configuration, the
    ///   app clock, the content write service and the owned-files handles.
    /// - `vars`: the `key:value` arguments, both as Loco reads them
    ///   (`Vars::cli`) and as they were given (`Vars::args`), from which an
    ///   argument given twice is told.
    ///
    /// # Errors
    ///
    /// Every refusal of [`SeedOptions::from_arguments`] and
    /// [`Clearance::check`], before the lock and before any query; settings
    /// that do not read, a clock out of range and a context without the
    /// services; the errors of [`with_task_lock`] and [`fill`]; and a stdout
    /// that does not take [`SKIPPED_RUN`]. A run that finds the lock held
    /// returns `Ok(())` and writes nothing.
    async fn run(&self, ctx: &AppContext, vars: &task::Vars) -> Result<()> {
        let options = SeedOptions::from_arguments(&vars.cli, vars.args()).map_err(Error::msg)?;
        let settings = Settings::from_section(ctx.config.settings.as_ref()).map_err(Error::msg)?;
        let addresses = Addresses {
            host: &ctx.config.server.host,
            admin_origin: settings.admin_auth.origin.as_str(),
            public_site_url: settings.public_site_url.as_str(),
            media_public_base_url: settings.media.public_base_url.as_str(),
        };
        let clearance = Clearance::check(settings.staging_seed.enabled, &addresses, &options)
            .map_err(Error::msg)?;
        let today = budapest::today(clock(ctx)?.now()).map_err(Error::msg)?;
        let sanitising = ctx.shared_store.get::<ContentSanitising>().ok_or_else(|| {
            Error::string(
                "staging_seed: the content write service is missing from the shared store; \
                 App::after_context registers it, so this context was not built by App::boot. \
                 Nothing was written.",
            )
        })?;
        let run = SeedRun {
            clearance: &clearance,
            today,
            sanitising: &sanitising,
            files: &owned_files(ctx)?,
            images: &settings.image_optimisation,
        };
        let outcome = with_task_lock(&ctx.db, &self.task().name, || async {
            fill(&ctx.db, &run, &mut io::stdout()).await
        })
        .await?;
        match outcome {
            TaskLockOutcome::Ran(counts) => tracing::info!(
                task = TASK_NAME,
                posts = counts.published_posts + counts.drafts,
                pages = counts.pages,
                colleagues = counts.colleagues,
                canteen_days = counts.canteen_days,
                "filled the empty staging database with invented content"
            ),
            TaskLockOutcome::AlreadyRunning => print(&mut io::stdout(), SKIPPED_RUN)?,
        }
        Ok(())
    }
}

/// What one run of [`fill`] works with.
pub struct SeedRun<'a> {
    /// The proof that the switch, the addresses and the confirmation allow
    /// the run.
    pub clearance: &'a Clearance,
    /// The Budapest day of the run, from which every date is counted.
    pub today: NaiveDate,
    /// The content write service of the process: its sanitiser and its key
    /// ring.
    pub sanitising: &'a ContentSanitising,
    /// The media volume, and the owners of its files, for the pictures and
    /// for their removal after a failure.
    pub files: &'a OwnedFiles,
    /// The pixel budget and the PNG effort that every upload is held to.
    pub images: &'a ImageOptimisationSettings,
}

/// Fills the empty database behind `db`, as [`StagingSeed`] does under its
/// lock (the module documentation), and returns how many records it wrote.
///
/// - `db`: the application's pool. The run takes one connection of it for its
///   transaction.
/// - `run`: the passed guards and what the content is made with.
/// - `out`: where the two notices go: stdout in the task, a buffer in a test.
///
/// # Errors
///
/// - [`Refusal::MissingTable`] and [`Refusal::NotEmpty`], before anything is
///   written or stored, and a lock that another session kept;
/// - every error of the models, the content write service and the upload, and
///   a date outside the calendar;
/// - a notice that cannot be written. The first one is written before any
///   record, so nothing is there after it fails; the second comes after the
///   commit, so its error says that the content is there;
/// - a failed commit, which cannot say whether the content is there: the
///   server may have committed before the connection broke. Its message says
///   how to find out.
///
/// After every error before the commit the transaction is rolled back and the
/// pictures stored so far are removed ([`remove_pictures`]).
pub async fn fill(
    db: &DatabaseConnection,
    run: &SeedRun<'_>,
    out: &mut (dyn Write + Send),
) -> Result<Counts> {
    // `READ COMMITTED`, whatever the server's default is, for two reasons:
    // a page's slug asks for it, and a stricter level would keep the
    // snapshot of the transaction's first query, so a row that another
    // session commits while the lock below waits for it would stay unseen.
    let txn = pages::begin_new_page(db).await?;
    if let Err(refusal) = refuse_non_empty(&txn).await {
        roll_back(txn).await;
        return Err(refusal);
    }
    let mut pictures = Vec::new();
    let counts = match write_everything(&txn, run, &mut pictures, out).await {
        Ok(counts) => counts,
        Err(error) => {
            roll_back(txn).await;
            let failed = format!(
                "{TASK_NAME} failed, and its one transaction was rolled back, so nothing was \
                 written: {error}"
            );
            return Err(Error::Message(
                match remove_pictures(db, run.files, &pictures).await {
                    Ok(()) => failed,
                    Err(left) => format!("{failed}; then also: {left}"),
                },
            ));
        }
    };
    txn.commit().await.map_err(|error| {
        Error::Message(format!(
            "{TASK_NAME}: the commit was not confirmed ({error}), so the content may or may not \
             be there: the database may have committed it before the connection broke. Its \
             pictures were kept for that reason. Run the task again: if it refuses because a \
             table already holds a row, the content is there; if it runs, it was not."
        ))
    })?;
    print(out, &done_notice(&counts)).map_err(|error| {
        Error::Message(format!(
            "{error}. The content was written and committed before that."
        ))
    })?;
    Ok(counts)
}

/// Rolls back the transaction of a run that is refused or failed.
///
/// - `txn`: the transaction.
///
/// A rollback that fails is logged and not returned: the error to fix is the
/// run's, and PostgreSQL ends the transaction with its connection too.
async fn roll_back(txn: DatabaseTransaction) {
    if let Err(rollback) = txn.rollback().await {
        tracing::error!(
            task = TASK_NAME,
            %rollback,
            "the run's transaction could not be rolled back"
        );
    }
}

/// The work of [`fill`] in its transaction, once the database is known to be
/// empty: the first notice and every record.
///
/// - `txn`: the transaction.
/// - `run`: what the run works with.
/// - `pictures`: receives each stored picture as soon as it is in place, so
///   that the caller can remove them all after an error.
/// - `out`: where the first notice goes.
async fn write_everything(
    txn: &DatabaseTransaction,
    run: &SeedRun<'_>,
    pictures: &mut Vec<OwnedPath>,
    out: &mut (dyn Write + Send),
) -> Result<Counts> {
    let days = content::canteen_days(run.today).map_err(Error::msg)?;
    let database: String = scalar(txn, "SELECT current_database()::text".to_owned()).await?;
    let [monday, .., friday] = days;
    let notice = plan_notice(
        run.clearance,
        &database,
        &Counts::planned(),
        (monday, friday),
    );
    print(out, &notice)?;

    let author_ids = write_authors(txn).await?;
    let label_ids = write_labels(txn).await?;
    let page_ids = write_pages(txn, run.sanitising).await?;
    let menu_items = write_menu(txn, &page_ids).await?;
    write_notices(txn, run.today).await?;
    let dishes = write_canteen(txn, days).await?;
    write_colleagues(txn).await?;
    // Last, because each writes a file.
    let gate = UploadGate::new();
    let links = PostLinks {
        authors: &author_ids,
        labels: &label_ids,
    };
    let mut published_posts = 0;
    for post in POSTS {
        write_post(txn, run, &gate, post, &links, pictures).await?;
        published_posts += usize::from(post.published);
    }
    Ok(Counts {
        authors: author_ids.len(),
        labels: label_ids.len(),
        published_posts,
        drafts: POSTS.len() - published_posts,
        pages: page_ids.len(),
        menu_items,
        colleagues: COLLEAGUES.len(),
        notices: NOTICES.len(),
        dishes,
        canteen_days: days.len(),
    })
}

/// The one value of the one row that `sql` gives.
///
/// - `txn`: the transaction.
/// - `sql`: a statement without a parameter, made of this file's own text.
///
/// # Errors
///
/// A failed query, and no row, which none of the statements here can give.
async fn scalar<T: TryGetable>(txn: &DatabaseTransaction, sql: String) -> Result<T> {
    let row = txn
        .query_one_raw(Statement::from_string(DbBackend::Postgres, sql))
        .await?
        .ok_or_else(|| Error::string("staging_seed: a check of the database returned no row"))?;
    Ok(row.try_get_by_index(0)?)
}

/// Locks every guarded table ([`guarded_tables`]) against other writers until
/// the transaction ends, then refuses when any of them holds a row: the
/// fourth guard.
///
/// - `txn`: the transaction that writes the content, under `READ COMMITTED`.
///
/// The legacy import checks its target in the same way
/// (`tasks::import_mysql::target`), but skips a table that is not there. This
/// guard refuses one instead: a table that it cannot check may stand for a
/// database that it does not understand.
///
/// # Errors
///
/// [`Refusal::MissingTable`] and [`Refusal::NotEmpty`], each for the first
/// such table; a lock that another session kept for the whole
/// [`LOCK_TIMEOUT`]; and a failed query.
async fn refuse_non_empty(txn: &DatabaseTransaction) -> Result<()> {
    let tables: Vec<&'static str> = guarded_tables().collect();
    for &table in &tables {
        // The names are constants of the domain, all lower-case words.
        let exists: bool = scalar(
            txn,
            format!("SELECT to_regclass('\"{table}\"') IS NOT NULL"),
        )
        .await?;
        if !exists {
            return Err(Error::msg(Refusal::MissingTable { table }));
        }
    }
    txn.execute_unprepared(LOCK_TIMEOUT).await?;
    if let Some(lock) = lock_statement(&tables) {
        txn.execute_unprepared(&lock).await.map_err(|error| {
            Error::Message(format!(
                "Refusing to run {TASK_NAME}: the content tables could not be locked ({error}), \
                 so something else is writing to this database: a migration, an import or an \
                 editor. Find out what it is before you run the task again. Nothing was written."
            ))
        })?;
    }
    for table in tables {
        if scalar(txn, has_rows_statement(table)).await? {
            return Err(Error::msg(Refusal::NotEmpty { table }));
        }
    }
    Ok(())
}

/// The id of the record that `name` names, among those this run has written.
///
/// - `ids`: the ids by name.
/// - `name`: the name.
/// - `what`: what the record is, for the message.
///
/// # Errors
///
/// A name that is not there, which the unit tests of the content rule out.
fn id_of(ids: &BTreeMap<&'static str, i64>, name: &str, what: &str) -> Result<i64> {
    ids.get(name).copied().ok_or_else(|| {
        Error::Message(format!(
            "{TASK_NAME}: the invented content names the {what} {name:?}, which it does not hold"
        ))
    })
}

/// Creates the authors, and returns their ids by name.
///
/// - `txn`: the transaction.
async fn write_authors(txn: &DatabaseTransaction) -> Result<BTreeMap<&'static str, i64>> {
    let mut ids = BTreeMap::new();
    for author in AUTHORS {
        let input = AuthorInput::check(author.name, author.description).map_err(Error::msg)?;
        let stored = authors::Model::create(txn, ACTOR, &input, None).await?;
        ids.insert(author.name, stored.id);
    }
    Ok(ids)
}

/// Creates the labels, and returns their ids by name.
///
/// - `txn`: the transaction.
async fn write_labels(txn: &DatabaseTransaction) -> Result<BTreeMap<&'static str, i64>> {
    let mut ids = BTreeMap::new();
    for label in LABELS {
        let input = LabelInput::check(label.name, label.color).map_err(Error::msg)?;
        let stored = labels::Model::create(txn, ACTOR, &input, None).await?;
        ids.insert(label.name, stored.id);
    }
    Ok(ids)
}

/// Passes a body through the content write service, as an admin write's
/// (ADR 0013 §5), and returns what may be stored.
///
/// - `sanitising`: the service.
/// - `entity`, `id`: the record that the body is for; its integrity tag binds
///   both.
/// - `body`: the body.
///
/// # Errors
///
/// A body that the service refuses, which the unit tests of the content rule
/// out, a sanitiser that stayed busy, and the service's own errors.
async fn accepted_body(
    sanitising: &ContentSanitising,
    entity: ContentEntity,
    id: i64,
    body: &str,
) -> Result<StoredContent> {
    match sanitising
        .check_admin_write(entity, id, body.to_owned())
        .await?
    {
        Ok(AdminContent::Accepted(accepted)) => Ok(accepted.stored),
        Ok(AdminContent::Refused(findings)) => Err(Error::Message(format!(
            "{TASK_NAME}: the sanitiser refused an invented body of {}: {findings:?}",
            entity.as_str()
        ))),
        Err(_) => Err(Error::Message(format!(
            "{TASK_NAME}: the sanitiser stayed busy; run the task again"
        ))),
    }
}

/// Creates the information pages, each hidden and without a body at first,
/// then saves its body and shows it, as an editor does. Returns their ids by
/// slug.
///
/// - `txn`: the transaction, from [`pages::begin_new_page`].
/// - `sanitising`: the content write service.
async fn write_pages(
    txn: &DatabaseTransaction,
    sanitising: &ContentSanitising,
) -> Result<BTreeMap<&'static str, i64>> {
    let checked = |save: PageSave, page: &SamplePage, published: bool| {
        PageInput::check(
            save,
            page.title,
            Some(page.slug),
            page.internal_note,
            page.seo_description,
            published,
        )
        .map_err(Error::msg)
    };
    let mut ids = BTreeMap::new();
    for page in PAGES {
        let new = checked(PageSave::Create, page, false)?;
        let stored = pages::Model::create(txn, sanitising, ACTOR, &new, None).await?;
        let id = stored.id;
        let body = accepted_body(sanitising, ContentEntity::Pages, id, page.body).await?;
        let input = checked(PageSave::Edit, page, page.published)?;
        let edit = PageEdit::new(&input).with_content(&body);
        stored
            .into_active_model()
            .edit(txn, ACTOR, edit, None, None)
            .await?;
        ids.insert(page.slug, id);
    }
    Ok(ids)
}

/// Creates the menu, each item before those below it, and returns how many
/// items it has.
///
/// - `txn`: the transaction.
/// - `page_ids`: the pages' ids by slug.
async fn write_menu(
    txn: &DatabaseTransaction,
    page_ids: &BTreeMap<&'static str, i64>,
) -> Result<usize> {
    let mut written = 0;
    for item in MENU {
        let input = menu_input(item, page_ids)?;
        let parent = menu_items::Model::create(txn, ACTOR, &input, None, None).await?;
        for child in item.children {
            let input = menu_input(child, page_ids)?;
            menu_items::Model::create(txn, ACTOR, &input, Some(parent.id), None).await?;
        }
        written += 1 + item.children.len();
    }
    Ok(written)
}

/// The checked fields of a menu item.
///
/// - `item`: the item.
/// - `page_ids`: the pages' ids by slug.
fn menu_input(
    item: &SampleMenuItem,
    page_ids: &BTreeMap<&'static str, i64>,
) -> Result<MenuItemInput> {
    let (kind, page_id, link) = match item.target {
        SampleTarget::Page(slug) => {
            let id = id_of(page_ids, slug, "page")?;
            (MenuItemKind::PageLink, Some(id), None)
        }
        SampleTarget::Internal(path) => (MenuItemKind::InternalLink, None, Some(path)),
        SampleTarget::External(url) => (MenuItemKind::ExternalLink, None, Some(url)),
    };
    MenuItemInput::check(item.name, kind, page_id, link).map_err(Error::msg)
}

/// Creates the notices.
///
/// - `txn`: the transaction.
/// - `today`: the day of the run, from which a notice's end is counted.
async fn write_notices(txn: &DatabaseTransaction, today: NaiveDate) -> Result<()> {
    for notice in NOTICES {
        let end = content::notice_end(notice, today).map_err(Error::msg)?;
        let input = NoticeInput::check(notice.message, notice.link, Some(notice.priority), end)
            .map_err(Error::msg)?;
        notices::Model::create(txn, ACTOR, &input, None).await?;
    }
    Ok(())
}

/// Creates the dishes and the canteen's days, and returns how many dishes
/// there are.
///
/// - `txn`: the transaction.
/// - `days`: Monday to Friday of the week.
async fn write_canteen(txn: &DatabaseTransaction, days: [NaiveDate; 5]) -> Result<usize> {
    let mut ids = BTreeMap::new();
    for dish in DISHES {
        let input = DishInput::check(dish.name, Some(dish.course)).map_err(Error::msg)?;
        let stored = dishes::Model::create(txn, ACTOR, &input, None).await?;
        ids.insert(dish.name, stored.id);
    }
    for (day, names) in days.into_iter().zip(WEEK) {
        let slots = names
            .iter()
            .map(|name| id_of(&ids, name, "dish").map(Some))
            .collect::<Result<Vec<_>>>()?;
        let input = CanteenDayInput::check(Some(day), &slots).map_err(Error::msg)?;
        canteen_days::Model::create(txn, ACTOR, &input, None).await?;
    }
    Ok(ids.len())
}

/// Creates the colleagues.
///
/// - `txn`: the transaction.
async fn write_colleagues(txn: &DatabaseTransaction) -> Result<()> {
    for colleague in COLLEAGUES {
        let input = ColleagueInput::check(
            colleague.name,
            colleague.jobs,
            colleague.subjects,
            colleague.roles,
            Some(colleague.category),
            colleague.awards,
        )
        .map_err(Error::msg)?;
        colleagues::Model::create(txn, ACTOR, &input, None).await?;
    }
    Ok(())
}

/// The ids of the records that the posts refer to, by name.
struct PostLinks<'a> {
    /// The authors.
    authors: &'a BTreeMap<&'static str, i64>,
    /// The labels.
    labels: &'a BTreeMap<&'static str, i64>,
}

/// Creates one post as a draft with its generated picture, then saves its
/// body and, for a published one, publishes it, as an editor does.
///
/// - `txn`: the transaction.
/// - `run`: what the run works with.
/// - `gate`: the run's permit to optimise one picture at a time.
/// - `post`: the post.
/// - `links`: the authors and labels.
/// - `pictures`: receives the picture's path as soon as the file is in place.
async fn write_post(
    txn: &DatabaseTransaction,
    run: &SeedRun<'_>,
    gate: &UploadGate,
    post: &SamplePost,
    links: &PostLinks<'_>,
    pictures: &mut Vec<OwnedPath>,
) -> Result<()> {
    let author_id = post
        .author
        .map(|name| id_of(links.authors, name, "author"))
        .transpose()?;
    let label_ids = post
        .labels
        .iter()
        .map(|name| id_of(links.labels, name, "label"))
        .collect::<Result<Vec<_>>>()?;
    let day = content::post_day(post, run.today).map_err(Error::msg)?;
    let checked = |flags: PostFlags| {
        PostInput::check(
            post.title,
            post.description,
            Some(day),
            label_ids.iter().copied(),
            author_id,
            post.color,
            flags,
        )
        .map_err(Error::msg)
    };
    let draft = checked(PostFlags {
        featured: false,
        published: false,
    })?;

    let picture = store_picture(run, gate, post.color).await?;
    let path = OwnedPath::from_stored_value(PICTURE_FOLDER, &picture).map_err(Error::msg)?;
    pictures.push(path);

    let address = entity_image_url(PICTURE_FOLDER, &picture).map_err(Error::msg)?;
    let stored = posts::Model::create(txn, ACTOR, &draft, picture, None).await?;
    let body = accepted_body(run.sanitising, ContentEntity::Posts, stored.id, post.body).await?;
    let input = checked(PostFlags {
        featured: post.featured,
        published: post.published,
    })?;
    let images = EditedImages {
        index_image: &address,
        gallery: &[],
    };
    stored
        .into_active_model()
        .edit(
            txn,
            ACTOR,
            PostEdit::new(&input, images).with_content(&body),
            None,
            None,
        )
        .await?;
    Ok(())
}

/// Draws a picture and stores it as an upload is stored, and returns the
/// value for `posts.index_image`.
///
/// - `run`: the volume and the limits of the optimiser.
/// - `gate`: the run's permit to optimise.
/// - `color`: the post's colour.
///
/// # Errors
///
/// A text that is no colour, which the unit tests of the pictures rule out,
/// and every error of the upload: a volume that is not mounted or has too
/// little free space, for example.
async fn store_picture(run: &SeedRun<'_>, gate: &UploadGate, color: &str) -> Result<String> {
    let file = placeholder::picture(color).ok_or_else(|| {
        Error::Message(format!(
            "{TASK_NAME}: the invented content holds the colour {color:?}, which is not #RRGGBB"
        ))
    })?;
    let media = &run.files.media;
    let body = stream::iter([Ok::<_, BodyError>(file)]);
    let received = receive_image(media, run.images, Some(PICTURE_FILE_NAME), body)
        .await
        .map_err(Error::msg)?;
    let name = random_name_bytes().map_err(Error::msg)?;
    let stored = store_entity_image(received, PICTURE_FOLDER, name, media, run.images, gate)
        .await
        .map_err(Error::msg)?;
    Ok(stored.stored_value)
}

/// Removes the pictures of a run whose transaction was rolled back, through
/// the function that removes an editor's replaced images, which keeps any
/// file that a row still names.
///
/// - `db`: the application's pool.
/// - `files`: the media volume and the owners of its files.
/// - `pictures`: the pictures that the run stored.
///
/// # Errors
///
/// A message that names every picture that may still be there.
async fn remove_pictures(
    db: &DatabaseConnection,
    files: &OwnedFiles,
    pictures: &[OwnedPath],
) -> Result<()> {
    let left: Vec<String> =
        match delete_unreferenced(db, &files.media, files.owners, pictures).await {
            Ok(report) => report
                .failed
                .into_iter()
                .map(|failure| format!("{} ({})", failure.path, failure.reason))
                .collect(),
            Err(error) => pictures
                .iter()
                .map(|picture| format!("{} ({error})", picture.path()))
                .collect(),
        };
    if left.is_empty() {
        return Ok(());
    }
    Err(Error::Message(format!(
        "the generated pictures that the run had stored could not all be removed. No row names \
         them, so delete them below the media root by hand: {}",
        left.join(", ")
    )))
}

/// Writes `text` to `out` and flushes it, so the operator sees it at once.
///
/// - `out`: stdout in the task.
/// - `text`: the text, with its line ends.
///
/// # Errors
///
/// A message that names the task and the operating system's error.
fn print(out: &mut (dyn Write + Send), text: &str) -> Result<()> {
    out.write_all(text.as_bytes())
        .and_then(|()| out.flush())
        .map_err(|error| {
            Error::Message(format!(
                "{TASK_NAME}: the output could not be written to stdout ({error})"
            ))
        })
}
