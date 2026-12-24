//! The `colleagues` model (parity COL-01, COL-06; ADR 0011 §3, ADR 0020 §3
//! and §4): the live finders leave trashed colleagues out; a page of the list
//! comes in the Hungarian alphabet with one leading `Dr. ` left out of each
//! name and the id tie-break, filtered and searched as the checked query
//! asks; the SQL leaves out exactly what `Collation::sort_text` does;
//! `App::truncate` empties the table; and the seed's colleagues are created
//! once each. Rows are written in SQL with explicit ids, as the importer will
//! write them. Every name is invented.
//!
//! The window and the snapshot of a page are `models::list_page`'s, which
//! `labels.rs` covers.

use backend3::{
    app::App,
    domain::{
        colleagues::{ColleagueCategory, LIST, NAME_ORDER_PREFIX},
        list_query::{self, Collation, prefix_pattern},
        seed::SeedColleague,
    },
    models::colleagues::{Entity, Model},
};
use loco_rs::{app::Hooks, model::ModelError};
use sea_orm::{
    ConnectionTrait, DatabaseConnection, DbBackend, EntityTrait, PaginatorTrait, Statement,
};

use crate::support::with_app;

/// Inserts a live colleague in category 1; `jobs` `None` is NULL.
async fn colleague(db: &DatabaseConnection, id: i64, name: &str, jobs: Option<&str>) {
    let jobs = jobs.map_or("NULL".to_owned(), |text| format!("'{text}'"));
    db.execute_unprepared(&format!(
        "INSERT INTO colleagues (id, name, jobs, category) VALUES ({id}, '{name}', {jobs}, 1)"
    ))
    .await
    .unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// Moves the colleague `id` to the trash. Only whether `deleted_at` is NULL
/// matters, so a fixed instant keeps the tests off the database's clock.
async fn trash(db: &DatabaseConnection, id: i64) {
    db.execute_unprepared(&format!(
        "UPDATE colleagues SET deleted_at = TIMESTAMPTZ '2026-12-11 08:00:00+00' WHERE id = {id}"
    ))
    .await
    .expect("trash");
}

/// The ids of a page of the live colleagues for the query `raw`, and the
/// total.
async fn page(db: &DatabaseConnection, raw: &str) -> (Vec<i64>, u64) {
    let query =
        list_query::parse(&LIST, Some(raw)).unwrap_or_else(|error| panic!("{raw}: {error}"));
    let page = Model::list_live_page(db, &query)
        .await
        .unwrap_or_else(|error| panic!("{raw}: {error}"));
    (page.rows.iter().map(|row| row.id).collect(), page.total)
}

/// What PostgreSQL's `regexp_replace(value, pattern, '')` makes of each
/// value with its pattern, the two bound as values, as the list's `ORDER BY`
/// binds the pattern.
async fn replaced(db: &DatabaseConnection, cases: &[(String, String)]) -> Vec<String> {
    let mut results = Vec::with_capacity(cases.len());
    for (value, pattern) in cases {
        let row = db
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT regexp_replace($1, $2, '')",
                [value.clone().into(), pattern.clone().into()],
            ))
            .await
            .unwrap_or_else(|error| panic!("{value:?} with {pattern:?}: {error}"))
            .expect("one row");
        results.push(row.try_get_by_index(0).expect("text"));
    }
    results
}

#[tokio::test]
async fn the_live_finders_leave_trashed_colleagues_out() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        colleague(db, 1, "Alma Próba", Some("Igazgató")).await;
        colleague(db, 2, "Barack Próba", None).await;
        trash(db, 2).await;

        let live = Model::find_live().all(db).await.expect("live colleagues");
        assert_eq!(live.iter().map(|row| row.id).collect::<Vec<_>>(), [1]);
        let found = Model::find_live_by_id(db, 1).await.expect("live");
        assert_eq!(
            (found.name.as_str(), found.jobs.as_deref(), found.category),
            ("Alma Próba", Some("Igazgató"), 1)
        );
        for missing in [2, 3, 0, -1] {
            assert!(
                matches!(
                    Model::find_live_by_id(db, missing).await,
                    Err(ModelError::EntityNotFound)
                ),
                "{missing}"
            );
        }
        assert_eq!(page(db, "").await, (vec![1], 1));
        assert_eq!(page(db, "q=barack").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn names_sort_without_one_exact_leading_dr() {
    // ADR 0020 §4: `regexp_replace(name, '^Dr\. ', '') COLLATE hu_icu`. Only
    // the exact, case-sensitive prefix goes, once; each id is the name's
    // place in that order, inserted in neither that nor the byte order.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, name) in [
            (8, "Dr. Zsák Próba"),
            (2, "Dr. Ábra Próba"),
            (5, "dr. Alma Próba"),
            (1, "Ábel Próba"),
            (7, "Dr. Dr. Cukor Próba"),
            (4, "Csiga Próba"),
            (6, "DR. Alma Próba"),
            (3, "Dr.Cukor Próba"),
        ] {
            colleague(db, id, name, None).await;
        }
        // Left out: `Dr. ` (2, 8) and the first of `Dr. Dr. ` (7, which then
        // sorts under D). Kept: `Dr.` without its space (3, under D), and
        // `dr. ` and `DR. ` (5, 6, under D too, where the collation puts the
        // lower case first at the third level).
        let expected = [1, 2, 4, 5, 6, 7, 3, 8];
        let (ascending, total) = page(db, "").await;
        assert_eq!(total, 8);
        let names: Vec<String> = Model::find_live()
            .all(db)
            .await
            .expect("names")
            .into_iter()
            .map(|row| format!("{}: {}", row.id, row.name))
            .collect();
        assert_eq!(ascending, expected, "{names:?}");
        let descending: Vec<i64> = expected.into_iter().rev().collect();
        assert_eq!(page(db, "sort=name&order=DESC").await.0, descending);
    })
    .await;
}

#[tokio::test]
async fn the_ten_words_come_in_hungarian_order_with_and_without_dr() {
    // ADR 0020, the probe's ten words; each id is the word's place in the
    // Hungarian alphabet, and every other name carries the prefix.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for (id, name) in [
            (10, "Dr. zsák"),
            (2, "alma"),
            (6, "Dr. óra"),
            (4, "Dr. csiga"),
            (8, "őz"),
            (3, "cukor"),
            (9, "zúgó"),
            (5, "olló"),
            (1, "Dr. ábra"),
            (7, "öröm"),
        ] {
            colleague(db, id, name, None).await;
        }
        let ascending: Vec<i64> = (1..=10).collect();
        let descending: Vec<i64> = (1..=10).rev().collect();
        assert_eq!(page(db, "").await, (ascending, 10));
        assert_eq!(page(db, "sort=name&order=DESC").await, (descending, 10));
    })
    .await;
}

#[tokio::test]
async fn names_equal_without_dr_fall_back_to_the_id_descending() {
    // SHR-03, in both directions of the sort; the public list breaks this
    // tie by id ascending (ADR 0020 §4, D157; the next test).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        colleague(db, 1, "Dr. Próba Csiga", None).await;
        colleague(db, 2, "Próba Csiga", None).await;
        colleague(db, 3, "Alma Próba", None).await;
        assert_eq!(page(db, "").await.0, [3, 2, 1]);
        assert_eq!(page(db, "sort=name&order=DESC").await.0, [2, 1, 3]);
    })
    .await;
}

#[tokio::test]
async fn the_public_order_is_the_admin_lists_with_ties_by_id_ascending() {
    // public-api.md §7.13: one expression sorts both lists, so they put
    // names that differ in the same places, also those that ADR 0020 §4
    // tells apart by a hair, and only equal ones the other way round.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let names = [
            "Zsoldos Próba",
            "dr. Alma Próba",
            "Dr. Alma Próba",
            "Dr. Dr. Alma Próba",
            "DR. Alma Próba",
            "Dr.Alma Próba",
            "Dr.  Alma Próba",
            "Csiga Próba",
            "Cukor Próba",
            "Dr. Őszi Próba",
            "Ormos Próba",
            "Dr. Drága Próba",
        ];
        for (id, name) in (1..).zip(names) {
            colleague(db, id, name, None).await;
        }
        // The name of 3 once more, without the title and with it, and a
        // colleague in the trash.
        colleague(db, 21, "Alma Próba", None).await;
        colleague(db, 22, "Dr. Alma Próba", None).await;
        colleague(db, 23, "Alma Próba", None).await;
        trash(db, 23).await;

        let public: Vec<i64> = Model::live_in_public_order(db)
            .await
            .expect("the public list")
            .iter()
            .map(|row| row.id)
            .collect();
        let (admin, total) = page(db, "").await;
        assert_eq!((public.len(), total), (names.len() + 2, 14));
        let tied = |ids: &[i64]| -> Vec<i64> {
            let mut tied = ids.to_vec();
            tied.retain(|id| [3, 21, 22].contains(id));
            tied
        };
        assert_eq!(tied(&public), [3, 21, 22]);
        assert_eq!(tied(&admin), [22, 21, 3]);
        // With one id for the three equal names, the two lists are the same.
        let by_name = |ids: &[i64]| -> Vec<i64> {
            ids.iter()
                .map(|&id| if tied(&[id]).is_empty() { id } else { 3 })
                .collect()
        };
        assert_eq!(by_name(&public), by_name(&admin));
        // Where the names stand.
        let place = |id: i64| public.iter().position(|listed| *listed == id);
        assert!(place(3) < place(9), "Alma before Cukor");
        assert!(place(9) < place(8), "Cukor before Csiga");
        // Only the exact prefix goes, and once: a title in another case or
        // without the space, and a second one, count, so these stand among
        // the names with D.
        for with_d in [2, 4, 5, 6, 12] {
            assert!(
                place(8) < place(with_d) && place(with_d) < place(11),
                "colleague {with_d}"
            );
        }
        assert!(place(11) < place(10), "Ormos before Őszi");
        assert_eq!(public.last(), Some(&1));
    })
    .await;
}

#[tokio::test]
async fn the_order_leaves_out_what_the_domain_says_it_leaves_out() {
    // The SQL that `models::list_page` writes and `Collation::sort_text`
    // agree on the names that ADR 0020 §4 tells apart.
    with_app(|_router, ctx| async move {
        let collation = Collation::HungarianWithoutPrefix(NAME_ORDER_PREFIX);
        let names = [
            "Dr. Kovács",
            "dr. Kovács",
            "DR. Kovács",
            "Dr.Kovács",
            "Dr.  Kovács",
            " Dr. Kovács",
            "Dr. Dr. Kovács",
            "Kovács Dr. Anna",
            "Dr. ",
            "Dr.",
            "Dr\\. Kovács",
            "",
        ];
        let pattern = prefix_pattern(NAME_ORDER_PREFIX);
        let cases: Vec<(String, String)> = names
            .iter()
            .map(|name| ((*name).to_owned(), pattern.clone()))
            .collect();
        let expected: Vec<String> = names
            .iter()
            .map(|name| collation.sort_text(name).to_owned())
            .collect();
        assert_eq!(replaced(&ctx.db, &cases).await, expected);
    })
    .await;
}

#[tokio::test]
async fn a_prefix_pattern_matches_every_operator_letter_for_letter_in_postgresql() {
    // `prefix_pattern` escapes the operators of PostgreSQL's advanced
    // regular expressions; this holds it to the server's reading. Each
    // prefix is tried at the start, as the whole value, behind a letter, in
    // another case and doubled. Then each operator in it is replaced by `x`
    // in turn, where only the operator itself may match: an operator left
    // unescaped that matches more than itself, such as a `.`, which matches
    // the `x` as well as a `.`, leaves the `x` out and fails here.
    // `list_query`'s own unit test checks the pattern's exact text.
    with_app(|_router, ctx| async move {
        // The operators that `prefix_pattern` escapes.
        let operators = r"\^$.[]|()*+?{}";
        let mut prefixes: Vec<String> = operators
            .chars()
            .map(|operator| format!("{operator} "))
            .collect();
        prefixes.extend(
            [
                "Dr. ", "(a)*", "[x]", r"\d", "a|b", "^$", "x{2}", ".*", "ő. ", "***:", "(?i)dr. ",
            ]
            .map(str::to_owned),
        );
        let mut cases = Vec::new();
        let mut expected = Vec::new();
        for prefix in &prefixes {
            let pattern = prefix_pattern(prefix);
            let mut values = vec![
                format!("{prefix}Kovács"),
                prefix.clone(),
                format!("x{prefix}"),
                format!("{}y", prefix.to_uppercase()),
                format!("{prefix}{prefix}z"),
            ];
            values.extend(
                prefix
                    .char_indices()
                    .filter(|(_, letter)| operators.contains(*letter))
                    .map(|(at, letter)| {
                        let rest = &prefix[at + letter.len_utf8()..];
                        format!("{}x{rest}Kovács", &prefix[..at])
                    }),
            );
            for value in values {
                expected.push(
                    value
                        .strip_prefix(prefix.as_str())
                        .unwrap_or(&value)
                        .to_owned(),
                );
                cases.push((value, pattern.clone()));
            }
        }
        assert_eq!(replaced(&ctx.db, &cases).await, expected);
    })
    .await;
}

#[tokio::test]
async fn jobs_image_and_category_sort_with_the_id_tie_break() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO colleagues (id, name, jobs, image, category) VALUES \
             (1, 'Alma Próba', 'Tanár', NULL, 1), \
             (2, 'Barack Próba', NULL, 'b.png', 0), \
             (3, 'Citrom Próba', 'Csillagász', 'a.png', 4), \
             (4, 'Dió Próba', 'Tanár', NULL, 1)",
        )
        .await
        .expect("the colleagues");
        // A missing value sorts as PostgreSQL sorts NULL: last ascending,
        // first descending. Equal jobs and categories fall back to the id
        // descending in both directions (SHR-03).
        assert_eq!(page(db, "sort=jobs&order=ASC").await.0, [3, 4, 1, 2]);
        assert_eq!(page(db, "sort=jobs&order=DESC").await.0, [2, 4, 1, 3]);
        assert_eq!(page(db, "sort=image&order=ASC").await.0, [3, 2, 4, 1]);
        assert_eq!(page(db, "sort=category&order=ASC").await.0, [2, 4, 1, 3]);
        assert_eq!(page(db, "sort=category&order=DESC").await.0, [3, 4, 1, 2]);
        assert_eq!(page(db, "sort=id&order=ASC").await.0, [1, 2, 3, 4]);
    })
    .await;
}

#[tokio::test]
async fn a_search_matches_the_name_or_the_jobs() {
    // COL-01: the name and the jobs, without regard to case and accents
    // (ADR 0020 §3). The name is searched as stored, its `Dr. ` included.
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        colleague(db, 1, "Dr. Őszi Próba", None).await;
        colleague(db, 2, "Alma Próba", Some("ŐSZI igazgatóhelyettes")).await;
        colleague(db, 3, "Barack Próba", Some("Igazgató")).await;
        colleague(db, 4, "dr. Citrom Próba", Some("Tanár")).await;
        assert_eq!(page(db, "q=oszi").await, (vec![2, 1], 2));
        assert_eq!(page(db, "q=IGAZGATO").await, (vec![2, 3], 2));
        assert_eq!(page(db, "q=dr.").await, (vec![4, 1], 2));
        // One column must hold the whole term.
        assert_eq!(page(db, "q=alma+oszi").await, (vec![], 0));
        assert_eq!(page(db, "q=igazgato&id=3&id=4").await, (vec![3], 1));
        // The subjects, roles and awards are not searched.
        db.execute_unprepared(
            "UPDATE colleagues SET subjects = 'Csillagászat', roles = 'Csillagász', \
             awards = 'Csillag-díj' WHERE id = 4",
        )
        .await
        .expect("the other texts");
        assert_eq!(page(db, "q=csillag").await, (vec![], 0));
    })
    .await;
}

#[tokio::test]
async fn the_id_filter_reads_up_to_100_colleagues_on_one_page_of_100() {
    // ra-core's getMany (recipe 11 step 2 of the project skill).
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        db.execute_unprepared(
            "INSERT INTO colleagues (id, name, category) \
             SELECT id, 'Próba ' || lpad(id::text, 3, '0'), id % 5 \
             FROM generate_series(1, 101) AS id",
        )
        .await
        .expect("101 colleagues");
        let ids: Vec<String> = (2..=101).map(|id| format!("id={id}")).collect();
        assert_eq!(
            page(db, &format!("{}&perPage=100", ids.join("&"))).await,
            ((2..=101).collect(), 100)
        );
    })
    .await;
}

#[tokio::test]
async fn truncate_empties_the_colleagues() {
    with_app(|_router, ctx| async move {
        colleague(&ctx.db, 1, "Alma Próba", None).await;
        colleague(&ctx.db, 2, "Barack Próba", None).await;
        trash(&ctx.db, 2).await;
        App::truncate(&ctx).await.expect("truncate");
        assert_eq!(Entity::find().count(&ctx.db).await.expect("count"), 0);
    })
    .await;
}

#[tokio::test]
async fn seed_colleagues_creates_the_missing_names_once_and_counts_them() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        colleague(db, 900, "Alma Próba", Some("Marad")).await;
        colleague(db, 901, "Barack Próba", None).await;
        trash(db, 901).await;
        let seed = ["Alma Próba", "Barack Próba"].map(|name| SeedColleague {
            name,
            jobs: Some("Kitalált"),
            image: Some("00112233445566778899aabbccddeeff.png"),
            category: ColleagueCategory::Maintenance,
        });

        // The live name is taken, the trashed one is not.
        assert_eq!(Model::seed_colleagues(db, &seed).await.expect("first"), 1);
        assert_eq!(Model::seed_colleagues(db, &seed).await.expect("second"), 0);

        let kept = Model::find_live_by_id(db, 900).await.expect("still live");
        assert_eq!(kept.jobs.as_deref(), Some("Marad"));
        let created = Model::find_live()
            .all(db)
            .await
            .expect("live")
            .into_iter()
            .find(|row| row.id != 900)
            .expect("the new one");
        assert_eq!(
            (
                created.name.as_str(),
                created.jobs.as_deref(),
                created.image.as_deref(),
                created.category,
                created.created_by,
            ),
            (
                "Barack Próba",
                Some("Kitalált"),
                Some("00112233445566778899aabbccddeeff.png"),
                4,
                None,
            )
        );
        assert_eq!(Entity::find().count(db).await.expect("count"), 3);
    })
    .await;
}
