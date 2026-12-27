//! That the checks of the suite find their faults: each test breaks one thing,
//! in the database with a trigger or in a copy of the list, and the suite must
//! name it, for the reason that it was broken for.

use std::collections::BTreeSet;

use axum::http::Method;
use backend3::domain::authz::AccessAction;

use super::{application, life_by, life_of};
use crate::support::{
    record_types::{
        Application, ORDINARY, Purge, RecordType, Registry, Revisions, SITEMAP, Trash,
        WritingRoute, gaps,
    },
    with_app,
};

/// A trigger that runs `body` for each row of `table` at `when`, and the
/// function behind it. It does not run for the writes of a trigger, its own
/// among them.
fn trigger(table: &str, when: &str, body: &str) -> String {
    format!(
        "CREATE FUNCTION fault_{table}() RETURNS trigger LANGUAGE plpgsql AS $$ \
         BEGIN {body} RETURN NEW; END $$; \
         CREATE TRIGGER zz_fault {when} ON {table} FOR EACH ROW \
         WHEN (pg_trigger_depth() = 0) EXECUTE FUNCTION fault_{table}();"
    )
}

/// Takes `name` through its life on a database with `fault`, and checks that
/// one of the findings has each of `expected`.
async fn assert_found(name: &str, fault: &str, expected: &[&str]) {
    let found = life_of(name, &[fault]).await;
    for words in expected {
        assert!(
            found.iter().any(|finding| finding.contains(words)),
            "expected a finding with {words:?}, found:\n{}",
            found.join("\n")
        );
    }
}

/// SQL that writes the entry `NEW` once more.
const ONE_MORE_ENTRY: &str = "INSERT INTO activity_log \
     (actor_kind, actor_id, action, entity_type, entity_id, revision_id, label, details) \
     VALUES (NEW.actor_kind, NEW.actor_id, NEW.action, NEW.entity_type, NEW.entity_id, \
             NEW.revision_id, NEW.label, NEW.details);";

#[tokio::test]
async fn a_second_entry_for_one_step_is_found() {
    let fault = trigger("activity_log", "AFTER INSERT", ONE_MORE_ENTRY);
    let steps = ["create", "update", "revert", "delete", "restore", "purge"];
    let expected = steps.map(|step| format!("notices, {step}: expected the entries"));
    let expected: Vec<&str> = expected.iter().map(String::as_str).collect();
    assert_found("notices", &fault, &expected).await;
}

#[tokio::test]
async fn a_revision_that_a_delete_writes_is_found() {
    let fault = trigger(
        "activity_log",
        "AFTER INSERT",
        "IF NEW.action = 'delete' THEN \
           INSERT INTO revisions \
             (entity_type, entity_id, revision_no, reason, schema_version, snapshot) \
           SELECT entity_type, entity_id, revision_no + 1, 'update', schema_version, snapshot \
           FROM revisions \
           WHERE entity_type = NEW.entity_type AND entity_id = NEW.entity_id \
           ORDER BY revision_no DESC LIMIT 1; \
         END IF;",
    );
    let expected = ["notices, delete: expected the revisions []"];
    assert_found("notices", &fault, &expected).await;
}

#[tokio::test]
async fn a_wrong_list_of_changed_fields_is_found() {
    let fault = trigger(
        "activity_log",
        "BEFORE INSERT",
        "IF NEW.action = 'update' THEN \
           NEW.details := '{\"changed_fields\": [\"link\", \"message\"]}'; \
         END IF;",
    );
    let expected = ["notices, update: expected the changed fields [\"link\"]"];
    assert_found("notices", &fault, &expected).await;
}

#[tokio::test]
async fn a_row_of_the_trash_that_a_public_endpoint_shows_is_found() {
    // A live copy stands for a filter that is missing.
    let fault = trigger(
        "notices",
        "AFTER UPDATE",
        "IF NEW.deleted_at IS NOT NULL AND OLD.deleted_at IS NULL THEN \
           INSERT INTO notices (message, priority) VALUES (NEW.message, NEW.priority); \
         END IF;",
    );
    let expected = [
        "with only its row in the trash: /api/v1/notices shows the record of notices",
        "in the trash: /api/v1/notices shows the record of notices",
    ];
    assert_found("notices", &fault, &expected).await;
}

#[tokio::test]
async fn a_label_of_the_trash_inside_a_live_post_is_found() {
    let fault = trigger(
        "labels",
        "AFTER UPDATE",
        "IF NEW.deleted_at IS NOT NULL AND OLD.deleted_at IS NULL THEN \
           UPDATE posts SET title = title || ' ' || NEW.name; \
         END IF;",
    );
    let expected = [
        "/api/v1/posts shows the record of labels",
        "/api/v1/posts/{id} shows the record of labels",
        "/api/v1/posts/search shows the record of labels",
        "/api/v1/archive/{year}/{month} shows the record of labels",
        "/api/v1/authors/{id}/posts shows the record of labels",
    ];
    assert_found("labels", &fault, &expected).await;
}

#[tokio::test]
async fn a_restore_that_brings_back_less_is_found() {
    let fault = trigger(
        "posts",
        "BEFORE UPDATE",
        "IF NEW.deleted_at IS NULL AND OLD.deleted_at IS NOT NULL THEN \
           NEW.published := false; \
         END IF;",
    );
    let expected = [
        "restored: /api/v1/posts does not show the record of posts",
        "restored: /api/v1/archive does not show the record of posts",
        "restored: sitemap.xml does not show the record of posts",
        "restored: expected a 404 from {}, got one from {\"/api/v1/posts/{id}\"}",
    ];
    assert_found("posts", &fault, &expected).await;
}

#[tokio::test]
async fn a_delete_that_keeps_the_row_in_the_list_is_found() {
    let fault = trigger(
        "events",
        "BEFORE UPDATE",
        "IF NEW.deleted_at IS NOT NULL THEN \
           NEW.deleted_at := NULL; NEW.deleted_by := NULL; \
         END IF;",
    );
    let expected = [
        "events, deleted: /api/admin/events still has it",
        "events, deleted: /api/admin/events?trashed=true misses it",
    ];
    assert_found("events", &fault, &expected).await;
}

#[tokio::test]
async fn a_purge_that_leaves_revisions_is_found() {
    let fault = "CREATE FUNCTION fault() RETURNS trigger LANGUAGE plpgsql \
                 AS $$ BEGIN RETURN NULL; END $$; \
                 CREATE TRIGGER zz_fault BEFORE DELETE ON revisions FOR EACH ROW \
                 EXECUTE FUNCTION fault();";
    let expected = ["notices, purge: expected"];
    assert_found("notices", fault, &expected).await;
}

#[tokio::test]
async fn a_purge_whose_files_no_job_removes_is_found() {
    let fault = "CREATE FUNCTION fault() RETURNS trigger LANGUAGE plpgsql \
                 AS $$ BEGIN RETURN NULL; END $$; \
                 CREATE TRIGGER zz_fault BEFORE INSERT ON pg_loco_queue FOR EACH ROW \
                 WHEN (NEW.name = 'DeleteOwnedFiles') EXECUTE FUNCTION fault();";
    let expected = ["authors, purge: expected the file jobs [{\"authors_images/"];
    assert_found("authors", fault, &expected).await;
}

#[tokio::test]
async fn a_purge_that_leaves_a_record_without_what_it_needs_is_found() {
    // The day forgets its dishes in the trash, so nothing holds the permanent
    // delete of a dish back.
    let fault = trigger(
        "canteen_days",
        "AFTER UPDATE",
        "IF NEW.deleted_at IS NOT NULL THEN \
           DELETE FROM canteen_day_dishes WHERE canteen_day_id = NEW.id; \
         END IF;",
    );
    let expected = [
        "dishes, purge: records of [\"canteen_days\"] need it, but the answer is not a 409",
        "dishes, purge: it was taken too early, the run ends",
    ];
    assert_found("dishes", &fault, &expected).await;
}

#[tokio::test]
async fn an_anonymised_account_that_keeps_the_name_is_found() {
    let fault = trigger(
        "users",
        "BEFORE UPDATE",
        "IF NEW.anonymised_at IS NOT NULL THEN NEW.name := OLD.name; END IF;",
    );
    let found = life_of("users", &[&fault]).await;
    assert_eq!(found, ["users, purge: its row still has \"Minta users\""]);
}

#[tokio::test]
async fn a_mark_that_the_record_never_has_is_found() {
    // No output shows an account, so only this check can tell the typing error
    // from a record that is hidden.
    let registry = Registry::committed().with_line("users", |line| {
        line.marks = |_| vec!["Minta users".to_owned(), "minta@example.tset".to_owned()];
    });
    let found = life_by(&registry, "users", &[]).await;
    assert_eq!(
        found,
        [
            "users: neither its record nor a public output had the text \"minta@example.tset\", so \
          the run cannot recognise it by that"
        ]
    );
}

/// The findings of [`gaps`] after `change`, one per line.
async fn gaps_after(change: impl FnOnce(&mut Registry, &mut Application)) -> BTreeSet<String> {
    with_app(|_router, ctx| async move {
        let mut registry = Registry::committed();
        let mut application = application(&ctx).await;
        change(&mut registry, &mut application);
        gaps(&registry, &application).into_iter().collect()
    })
    .await
}

/// `expected` as [`gaps_after`] answers it.
fn lines(expected: &[&str]) -> BTreeSet<String> {
    expected.iter().map(|line| (*line).to_owned()).collect()
}

#[tokio::test]
async fn a_type_without_a_line_is_named_by_every_list_of_the_application() {
    let found =
        gaps_after(|registry, _| registry.types.retain(|kind| kind.name != "authors")).await;
    for words in [
        "authors: the access table offers a write of it",
        "POST /api/admin/authors: writes the resource authors",
        "authors: the global trash has it",
        "authors: the revision snapshots have it",
        "authors: the owned files have it",
        "the table authors has no line",
    ] {
        assert!(
            found.iter().any(|finding| finding.contains(words)),
            "expected a finding with {words:?}, found {found:#?}"
        );
    }
}

#[tokio::test]
async fn whatever_the_application_gains_is_named() {
    let found = gaps_after(|_, application| {
        application.tables.insert("sponsors".to_owned());
        application
            .public_routes
            .insert("/api/v1/sponsors".to_owned());
        application.snapshots.insert("sponsors".to_owned());
        application.access.insert(
            "sponsors".to_owned(),
            BTreeSet::from([AccessAction::List, AccessAction::Edit]),
        );
        application.access.insert(
            "reports".to_owned(),
            BTreeSet::from([AccessAction::List, AccessAction::Show]),
        );
        application
            .file_owners
            .insert(("posts".to_owned(), "attachments".to_owned()));
        application.writes.push(WritingRoute {
            name: format!("{} /api/admin/tools/rebuild", Method::POST),
            path: "/api/admin/tools/rebuild".to_owned(),
            resources: Vec::new(),
        });
    })
    .await;
    let expected = lines(&[
        "the table sponsors has no line",
        "/api/v1/sponsors: the public endpoint has no address",
        "posts.attachments: the owned files have it, its line does not",
        "sponsors: the revision snapshots have it, and it has no line",
        "sponsors: the access table offers a write of it, and it has no line",
        "POST /api/admin/tools/rebuild: writes no resource of the access table, and has no reason",
    ]);
    assert_eq!(found, expected);
}

#[tokio::test]
async fn a_line_that_the_application_contradicts_is_named() {
    /// A type that the application knows with a trash, a purge and revisions.
    static FAULTY: RecordType = RecordType {
        name: "notices",
        table: Some("notices"),
        trash: Trash::None("invented"),
        purge: Purge::None("invented"),
        revisions: Revisions::None(""),
        needed_by: &["nobody"],
        marks: |_| vec!["Minta".to_owned()],
        shown_by: &["/api/v1/notices", "/api/v1/nowhere"],
        other_files: &[("image", "invented")],
        ..ORDINARY
    };
    let found = gaps_after(|registry, _| {
        registry.types.retain(|kind| kind.name != "notices");
        registry.types.push(&FAULTY);
        registry.other_resources.push(("reports", "invented"));
        registry
            .other_writes
            .push(("/api/admin/reports/", "invented"));
    })
    .await;
    let expected = lines(&[
        "notices, trash: its line says no, the global trash yes",
        "notices, trash: its line says no, the access table's delete yes",
        "notices, trash: its line says no, the access table's restore yes",
        "notices, permanent delete: its line says no, the access table yes",
        "notices, revisions: its line says no, the revision snapshots yes",
        "notices, revisions: its line says no, the access table's history yes",
        "notices.image: its line has it, the owned files do not",
        "notices: it names the type nobody, which has no line",
        "notices: it names the output /api/v1/nowhere, which has no address",
        "notices: it differs without a reason",
        "reports: it has a reason, but the application has no such write",
        "/api/admin/reports/: it has a reason, but the application has no such write",
    ]);
    assert_eq!(found, expected);
}

#[tokio::test]
async fn a_public_side_that_nothing_would_check_is_named() {
    let found = gaps_after(|registry, _| {
        let changed = Registry::committed()
            .with_line("notices", |line| {
                line.marks = |_| Vec::new();
                line.shown_by = &[];
            })
            .with_line("posts", |line| {
                let outputs = line.shown_by.iter().copied();
                let outputs = outputs.filter(|output| *output != SITEMAP);
                line.shown_by = Vec::leak(outputs.collect());
            })
            .with_line("pages", |line| line.shown_by = &["/api/v1/pages/{slug}"])
            .with_line("events", |line| line.not_shown = Some("invented"))
            .with_line("users", |line| line.not_shown = Some(""));
        *registry = changed;
        registry
            .without_records
            .push(("/api/v1/banners", "invented"));
        registry
            .without_records
            .push(("/api/v1/nowhere", "invented"));
    })
    .await;
    let expected = lines(&[
        "notices: it has no mark that a public answer could be searched for",
        "notices: no public output shows it, and its line does not say why",
        "/api/v1/notices: no type's line says that it shows its record",
        "sitemap.xml: no type's line says that it shows its record",
        "events: its line names /api/v1/events/{year}/{month}, and says why no output shows it",
        "users: it differs without a reason",
        "/api/v1/banners: a type's line names it, and it has a reason to show no record",
        "/api/v1/nowhere: it has a reason to show no record, but no address",
    ]);
    assert_eq!(found, expected);
}
