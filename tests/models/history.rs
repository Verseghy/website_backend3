//! The reads of a record's history (`models::history`, ADR 0011 §4, §8) over
//! the probe entity, whose snapshot type has an earlier version: an old
//! snapshot is read in the current shape, and one that a newer release wrote
//! only with the fields that this one knows. The rest of the module is
//! tested through its routes (`tests/requests/admin_history.rs`).

use backend3::{
    domain::{activity::Actor, revision::RevisionSnapshot},
    models::{
        history::snapshot_fields,
        trash::{self, is_outside_trash},
    },
};
use loco_rs::model::ModelError;
use sea_orm::{ConnectionTrait, TransactionTrait};
use serde_json::json;

use crate::support::{
    probe_notes::{self, ProbeNoteRevision, first_note, note, notes},
    with_app,
};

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
        let fields = async |id, number| snapshot_fields::<ProbeNoteRevision>(db, id, number).await;
        assert_eq!(
            fields(4, 1).await.expect("an old snapshot"),
            [
                ("title", json!("Próba")),
                ("body", json!(null)),
                ("color", json!("#123456")),
            ]
        );
        assert_eq!(
            fields(4, 2).await.expect("a newer snapshot"),
            [("title", json!("Próba")), ("color", json!("#123456"))]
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
