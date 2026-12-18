//! The page of the global trash, `models::global_trash` (parity NEW-05;
//! ADR 0011 §8), over two types: the labels and the test-only `probe_notes`
//! (`tests/support/probe_notes.rs`). The routes are in
//! `tests/requests/admin_trash.rs`.

use backend3::{
    domain::{history::ShownActor, list_query::parse, trash::LIST},
    models::{
        global_trash::{page, trashed_rows},
        labels,
    },
};
use sea_orm::ConnectionTrait;

use crate::support::{
    admin_probe::account_with,
    probe_notes::{self, notes},
    with_app,
};

#[tokio::test]
async fn the_page_merges_the_types_in_one_total_order() {
    with_app(|_router, ctx| async move {
        probe_notes::create_table(&ctx.db).await;
        let user = account_with(&ctx, "lomtar@example.test", &[], &[], |_| {}).await;
        // Label 2 and note 2 share their instant and their id, so only the
        // type tells them apart; label 4 and note 4 are live.
        ctx.db
            .execute_unprepared(&format!(
                "INSERT INTO labels (id, name, color, deleted_at, deleted_by) VALUES
                     (1, 'Zene', '#1E88E5', '2026-11-15 08:00:00+00', {by}),
                     (2, 'Sport', '#1E88E5', '2026-11-16 08:00:00+00', NULL),
                     (4, 'Hírek', '#1E88E5', NULL, NULL);
                 INSERT INTO probe_notes (id, title, color, deleted_at) VALUES
                     (2, 'Jegyzet', '#1E88E5', '2026-11-16 08:00:00+00'),
                     (3, 'Emlékeztető', '#1E88E5', '2026-11-16 08:00:00+00'),
                     (4, 'Élő', '#1E88E5', NULL)",
                by = user.id
            ))
            .await
            .expect("insert the rows");

        let read = async |raw: &str| {
            let types = vec![
                trashed_rows::<notes::Entity>("notes").expect("a trash"),
                trashed_rows::<labels::Entity>("labels").expect("a trash"),
            ];
            let query = parse(&LIST, Some(raw)).expect("a valid query");
            page(&ctx.db, types, &query).await.expect("a page")
        };
        let all = read("").await;
        let listed: Vec<_> = all
            .rows
            .iter()
            .map(|row| (row.resource.as_str(), row.id, row.label.as_deref()))
            .collect();
        assert_eq!(
            listed,
            [
                ("notes", 3, Some("Emlékeztető")),
                ("labels", 2, Some("Sport")),
                ("notes", 2, Some("Jegyzet")),
                ("labels", 1, Some("Zene")),
            ]
        );
        assert_eq!(all.total, 4);
        assert_eq!(all.rows[0].deletion.by, ShownActor::System);
        assert_eq!(
            all.rows[3].deletion.by,
            ShownActor::User {
                name: user.name,
                active: true,
            }
        );

        // Past the last page: no row, and still the total.
        let past = read("page=2").await;
        assert_eq!((past.rows.len(), past.total), (0, 4));
        let oldest = read("order=ASC&perPage=10").await;
        assert_eq!(oldest.rows[0].label.as_deref(), Some("Zene"));
    })
    .await;
}

#[tokio::test]
async fn no_type_is_an_empty_trash() {
    with_app(|_router, ctx| async move {
        let query = parse(&LIST, None).expect("a valid query");
        let page = page(&ctx.db, Vec::new(), &query).await.expect("a page");
        assert_eq!((page.rows.len(), page.total), (0, 0));
    })
    .await;
}
