//! The reads of a record's history (`models::history`, ADR 0011 §4, §8) over
//! the probe entity, whose snapshot type has an earlier version: an old
//! snapshot is read in the current shape, and one that a newer release wrote
//! only with the fields that this one knows. Ids of other rows come with
//! those that were permanently deleted since, and rich text comes apart from
//! the plain fields with the revision's reason. The rest of the module is
//! tested through its routes (`tests/requests/admin_history.rs`).

use backend3::{
    domain::{
        activity::Actor,
        revision::{Reason, Reference, RevisionSnapshot},
    },
    models::{
        history::{
            RevisionField, RevisionFields, SnapshotField, StoredRichText, original_body,
            snapshot_fields,
        },
        trash::{self, is_outside_trash},
    },
};
use loco_rs::model::ModelError;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::support::{
    probe_notes::{self, ProbeNoteRevision, first_note, note, notes},
    with_app,
};

/// A snapshot type with a list of labels and one note.
#[derive(Serialize, Deserialize)]
struct ProbeLinkRevision {
    title: String,
    label_ids: Vec<i64>,
    note_id: Option<i64>,
}

impl RevisionSnapshot for ProbeLinkRevision {
    const ENTITY_TYPE: &'static str = "probe_links";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &["title", "label_ids", "note_id"];
    const REFERENCES: &'static [Reference] = &[
        Reference {
            field: "label_ids",
            table: "labels",
        },
        Reference {
            field: "note_id",
            table: "probe_notes",
        },
    ];
}

/// A plain field whose ids, if it has any, all name a row.
const fn field(name: &'static str, value: Value) -> RevisionField {
    purged(name, value, Vec::new())
}

/// A plain field with `purged_ids`, the ids in it that name no row.
const fn purged(name: &'static str, value: Value, purged_ids: Vec<i64>) -> RevisionField {
    RevisionField::Plain(SnapshotField {
        name,
        value,
        purged_ids,
    })
}

#[tokio::test]
async fn ids_of_purged_rows_are_named_and_those_of_trashed_rows_are_not() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        probe_notes::create_table(db).await;
        // Label 2 is in the trash; labels 8 and 9 and note 7 are no rows.
        db.execute_unprepared(
            "INSERT INTO labels (id, name, color, deleted_at) VALUES \
             (1, 'Hírek', '#123456', NULL), (2, 'Régi', '#123456', CURRENT_TIMESTAMP); \
             INSERT INTO probe_notes (id, title, color) VALUES (6, 'Próba', '#123456'); \
             INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) VALUES \
             ('probe_links', 4, 1, 'create', 1, \
              '{\"title\": \"A\", \"label_ids\": [9, 2, 8, 1, 9], \"note_id\": 7}'), \
             ('probe_links', 4, 2, 'update', 1, \
              '{\"title\": \"A\", \"label_ids\": [1], \"note_id\": 6}'), \
             ('probe_links', 4, 3, 'update', 1, \
              '{\"title\": \"A\", \"label_ids\": [], \"note_id\": null}')",
        )
        .await
        .expect("insert the rows");
        for (number, expected) in [
            (
                1,
                [
                    field("title", json!("A")),
                    // The value stays as stored, for the comparison.
                    purged("label_ids", json!([9, 2, 8, 1, 9]), vec![8, 9]),
                    purged("note_id", json!(7), vec![7]),
                ],
            ),
            (
                2,
                [
                    field("title", json!("A")),
                    field("label_ids", json!([1])),
                    field("note_id", json!(6)),
                ],
            ),
            (
                3,
                [
                    field("title", json!("A")),
                    field("label_ids", json!([])),
                    field("note_id", json!(null)),
                ],
            ),
        ] {
            assert_eq!(
                snapshot_fields::<ProbeLinkRevision>(db, 4, number)
                    .await
                    .expect("a snapshot")
                    .fields,
                expected,
                "revision {number}"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_snapshot_is_read_in_the_current_shape_whatever_release_wrote_it() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Version 1 called `title` `name`; a third version is not written yet.
        let newer = ProbeNoteRevision::SCHEMA_VERSION + 1;
        db.execute_unprepared(&format!(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) VALUES \
             ('probe_notes', 4, 1, 'create', 1, \
              '{{\"name\": \"Próba\", \"body\": null, \"color\": \"#123456\"}}'), \
             ('probe_notes', 4, 2, 'update', {newer}, \
              '{{\"title\": \"Próba\", \"color\": \"#123456\", \"later\": 1}}')"
        ))
        .await
        .expect("insert the revisions");
        let fields = async |id, number| {
            snapshot_fields::<ProbeNoteRevision>(db, id, number)
                .await
                .map(|read| read.fields)
        };
        assert_eq!(
            fields(4, 1).await.expect("an old snapshot"),
            [
                field("title", json!("Próba")),
                field("body", json!(null)),
                field("color", json!("#123456")),
            ]
        );
        assert_eq!(
            fields(4, 2).await.expect("a newer snapshot"),
            [
                field("title", json!("Próba")),
                field("color", json!("#123456")),
            ]
        );
        for (id, number) in [(4, 3), (5, 1)] {
            assert!(
                matches!(fields(id, number).await, Err(ModelError::EntityNotFound)),
                "revision {number} of {id}"
            );
        }
    })
    .await;
}

/// A snapshot type with rich text after its plain field.
#[derive(Serialize, Deserialize)]
struct ProbeArticleRevision {
    title: String,
    content: Option<String>,
}

impl RevisionSnapshot for ProbeArticleRevision {
    const ENTITY_TYPE: &'static str = "probe_articles";
    const SCHEMA_VERSION: i32 = 1;
    const FIELDS: &'static [&'static str] = &["title", "content"];
    const RICH_TEXT_FIELDS: &'static [&'static str] = &["content"];
}

#[tokio::test]
async fn rich_text_comes_apart_with_the_reason_that_decides_its_copy() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) VALUES \
             ('probe_articles', 4, 1, 'import_original', 1, \
              '{\"title\": \"A\", \"content\": \"<center><script>x</script></center>\"}'), \
             ('probe_articles', 4, 2, 'update', 1, '{\"title\": \"A\", \"content\": null}'), \
             ('probe_articles', 4, 3, 'update', 1, '{\"title\": \"A\", \"content\": 5}')",
        )
        .await
        .expect("insert the revisions");
        let read = async |number| snapshot_fields::<ProbeArticleRevision>(db, 4, number).await;
        // The stored bytes are handed over apart, never as a plain value, so
        // the history sends only their display copy.
        assert_eq!(
            read(1).await.expect("the legacy revision"),
            RevisionFields {
                reason: Reason::ImportOriginal,
                fields: vec![
                    field("title", json!("A")),
                    RevisionField::RichText(StoredRichText {
                        name: "content",
                        stored: Some("<center><script>x</script></center>".to_owned()),
                    }),
                ],
            }
        );
        assert_eq!(
            read(2).await.expect("an update"),
            RevisionFields {
                reason: Reason::Update,
                fields: vec![
                    field("title", json!("A")),
                    RevisionField::RichText(StoredRichText {
                        name: "content",
                        stored: None,
                    }),
                ],
            }
        );
        // A body that is neither text nor null is a defect of the revision.
        let error = read(3).await.expect_err("not text");
        assert!(error.to_string().contains("content"), "{error}");
    })
    .await;
}

#[tokio::test]
async fn only_an_original_with_a_body_is_handed_over_as_it_is_stored() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO revisions (entity_type, entity_id, revision_no, reason, schema_version, \
             snapshot) VALUES \
             ('probe_articles', 4, 1, 'import_original', 1, \
              '{\"title\": \"A\", \"content\": \"<center><script>x</script></CENTER>\"}'), \
             ('probe_articles', 4, 2, 'import', 1, '{\"title\": \"A\", \"content\": \"x\"}'), \
             ('probe_articles', 4, 3, 'import_original', 1, \
              '{\"title\": \"A\", \"content\": null}'), \
             ('probe_articles', 4, 4, 'import_original', 1, \
              '{\"title\": \"A\", \"content\": 5}'), \
             ('probe_others', 4, 5, 'import_original', 1, \
              '{\"title\": \"A\", \"content\": \"x\"}')",
        )
        .await
        .expect("insert the revisions");
        let read = async |id, number| original_body::<ProbeArticleRevision>(db, id, number).await;
        assert_eq!(
            read(4, 1).await.expect("the original"),
            "<center><script>x</script></CENTER>"
        );
        // Another reason, no body, another record type's, and nothing at all.
        for (id, number) in [(4, 2), (4, 3), (4, 5), (4, 6), (5, 1)] {
            assert!(
                matches!(read(id, number).await, Err(ModelError::EntityNotFound)),
                "revision {number} of {id}"
            );
        }
        // A body that is neither text nor null is a defect of the revision,
        // which must not look like a revision without a body.
        let error = read(4, 4).await.expect_err("not text");
        assert!(matches!(error, ModelError::Any(_)), "{error:?}");
        assert!(error.to_string().contains("content"), "{error}");
    })
    .await;
}

#[tokio::test]
async fn only_a_stored_record_outside_the_trash_is_live() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        probe_notes::create_table(db).await;
        let txn = db.begin().await.expect("begin");
        let (id, _) = probe_notes::create(&txn, Actor::System, &first_note(), None)
            .await
            .expect("created");
        // The caller's own transaction is read.
        assert!(
            is_outside_trash::<notes::Entity>(&txn, id)
                .await
                .expect("a lookup")
        );
        assert!(
            !is_outside_trash::<notes::Entity>(db, id)
                .await
                .expect("a lookup")
        );
        txn.commit().await.expect("commit");
        assert!(
            is_outside_trash::<notes::Entity>(db, id)
                .await
                .expect("a lookup")
        );

        let txn = db.begin().await.expect("begin");
        trash::move_to_trash::<notes::Entity>(&txn, Actor::System, note(id), None)
            .await
            .expect("trashed");
        txn.commit().await.expect("commit");
        assert!(
            !is_outside_trash::<notes::Entity>(db, id)
                .await
                .expect("a lookup")
        );
    })
    .await;
}
