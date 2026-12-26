//! The dashboard's edits per user at the model level (ADR 0019 §6; parity
//! NEW-12): which entries of the activity log count, as how many edits, and
//! who is named.
//!
//! **What counts** is what a person did to the site's content, one edit for
//! each request, but the images of a record count with what else that person did
//! to it that day (`backend3::domain::dashboard`, "What an edit is"). Every row
//! of these tests that must not count is there for one reason alone, so a rule
//! that is dropped is a test that fails.
//!
//! **Whose** edits: a person is named whatever became of the account since, as
//! in the activity log; one without an edit is not. Ten are named, the most
//! edits in 90 days first, and the rest is counted.
//!
//! Now is 26 December 2026, 10:00 in Budapest: the 90 days begin on 28
//! September, in summer time, and the 30 days on 27 November. Every name is
//! invented.

use backend3::{
    domain::{
        activity::Action,
        dashboard::{EditsPerUser, UserEdits, counts_as_edit, days::EditPeriods},
    },
    models::activity_log::edits_per_user,
};
use sea_orm::{ConnectionTrait, DatabaseConnection};

use crate::support::with_app;

/// The periods of 26 December 2026.
fn periods() -> EditPeriods {
    EditPeriods::at("2026-12-26T09:00:00Z".parse().expect("an instant")).expect("the periods")
}

/// Runs `sql`.
async fn write(db: &DatabaseConnection, sql: &str) {
    db.execute_unprepared(sql)
        .await
        .unwrap_or_else(|error| panic!("{sql}: {error}"));
}

/// Adds an account with this id and name.
async fn person(db: &DatabaseConnection, id: i64, name: &str) {
    write(
        db,
        &format!(
            "INSERT INTO users (id, pid, name, email) \
             VALUES ({id}, gen_random_uuid(), '{name}', 'proba{id}@example.test')"
        ),
    )
    .await;
}

/// Adds an entry of the person `actor` about a post, at `when` (an SQL
/// timestamp with its zone), under the request `request`.
async fn entry(db: &DatabaseConnection, actor: i64, action: &str, when: &str, request: &str) {
    write(
        db,
        &format!(
            "INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
             occurred_at, request_id) \
             VALUES ('user', {actor}, '{action}', 'posts', 1, '{when}', '{request}')"
        ),
    )
    .await;
}

/// The figures of the periods of 26 December 2026.
async fn read(db: &DatabaseConnection) -> EditsPerUser {
    edits_per_user(db, periods()).await.expect("the edits")
}

/// Each named person with the edits of the 90 and of the 30 days.
fn named(edits: &EditsPerUser) -> Vec<(i64, i64, i64)> {
    edits
        .rows
        .iter()
        .map(|row| (row.id, row.long, row.short))
        .collect()
}

/// An instant of the last 30 days.
const DECEMBER: &str = "2026-12-10 10:00+01";

/// An instant of the last 90 days and not of the last 30.
const OCTOBER: &str = "2026-10-10 10:00+02";

#[tokio::test]
async fn each_action_counts_or_not_by_the_rule_of_the_domain() {
    with_app(|_router, ctx| async move {
        // One person for each action, whose only entry it is.
        for (id, action) in (1..).zip(Action::ALL) {
            person(&ctx.db, id, action.as_str()).await;
            entry(&ctx.db, id, action.as_str(), DECEMBER, action.as_str()).await;
        }
        let edits = read(&ctx.db).await;
        let mut names: Vec<&str> = edits.rows.iter().map(|row| row.name.as_str()).collect();
        names.sort_unstable();
        let mut expected: Vec<&str> = Action::ALL
            .iter()
            .filter(|action| counts_as_edit(**action))
            .map(|action| action.as_str())
            .collect();
        expected.sort_unstable();
        assert_eq!(names, expected);
        assert_eq!(edits.others, 0);
        assert!(edits.rows.iter().all(|row| (row.long, row.short) == (1, 1)));
    })
    .await;
}

#[tokio::test]
async fn work_on_the_accounts_and_the_work_of_nobody_is_no_edit() {
    with_app(|_router, ctx| async move {
        person(&ctx.db, 1, "Minta Mária").await;
        // An author, a colleague and an entry about a whole table are content.
        // The accounts are not, whatever was done to them; and the system's
        // and the importer's entries have no person.
        write(
            &ctx.db,
            &format!(
                "INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
                 occurred_at, request_id) VALUES \
                 ('user', 1, 'update', 'authors', 1, '{DECEMBER}', 'a'), \
                 ('user', 1, 'update', 'colleagues', 1, '{DECEMBER}', 'b'), \
                 ('user', 1, 'reorder', 'menu_items', NULL, '{DECEMBER}', 'c'), \
                 ('user', 1, 'create', 'users', 2, '{DECEMBER}', 'd'), \
                 ('user', 1, 'update', 'users', 1, '{DECEMBER}', 'e'), \
                 ('user', 1, 'delete', 'users', 2, '{DECEMBER}', 'f'), \
                 ('user', 1, 'restore', 'users', 2, '{DECEMBER}', 'g'), \
                 ('user', 1, 'purge', 'users', 2, '{DECEMBER}', 'h'), \
                 ('system', NULL, 'update', 'posts', 1, '{DECEMBER}', 'i'), \
                 ('import', NULL, 'update', 'posts', 1, '{DECEMBER}', 'j')"
            ),
        )
        .await;
        assert_eq!(named(&read(&ctx.db).await), [(1, 3, 3)]);
    })
    .await;
}

#[tokio::test]
async fn the_periods_begin_and_end_at_midnight_in_budapest() {
    with_app(|_router, ctx| async move {
        // The last second before a period, its first, and the last of today,
        // each the only entry of a person. A row that is not named below does
        // not count at all.
        for (id, when) in (1..).zip([
            "2026-09-27 23:59:59+02",
            "2026-09-28 00:00:00+02",
            "2026-11-26 23:59:59+01",
            "2026-11-27 00:00:00+01",
            "2026-12-26 23:59:59+01",
            "2026-12-27 00:00:00+01",
        ]) {
            person(&ctx.db, id, &format!("Próba {id}")).await;
            entry(&ctx.db, id, "update", when, when).await;
        }
        assert_eq!(
            named(&read(&ctx.db).await),
            [(4, 1, 1), (5, 1, 1), (2, 1, 0), (3, 1, 0)]
        );
    })
    .await;
}

#[tokio::test]
async fn what_one_request_did_is_one_edit() {
    with_app(|_router, ctx| async move {
        person(&ctx.db, 1, "Minta Mária").await;
        person(&ctx.db, 2, "Próba Péter").await;
        // A week of the canteen writes an entry for each day, and a save that
        // publishes writes two.
        for _ in 0..5 {
            entry(&ctx.db, 1, "update", DECEMBER, "week").await;
        }
        entry(&ctx.db, 1, "update", DECEMBER, "publish").await;
        entry(&ctx.db, 1, "publish", DECEMBER, "publish").await;
        entry(&ctx.db, 1, "update", OCTOBER, "autumn").await;
        assert_eq!(named(&read(&ctx.db).await), [(1, 3, 2)]);

        // Without a request id, nothing says that two entries belong together.
        write(
            &ctx.db,
            &format!(
                "INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
                 occurred_at) SELECT 'user', 2, 'update', 'posts', 1, '{DECEMBER}' \
                 FROM generate_series(1, 4)"
            ),
        )
        .await;
        assert_eq!(named(&read(&ctx.db).await), [(2, 4, 4), (1, 3, 2)]);
    })
    .await;
}

/// One entry about a record: the action, the record's table and id, the changed
/// fields as the JSON array of the entry's details, and when.
type Change<'a> = (&'a str, &'a str, i64, &'a str, &'a str);

/// The changed fields of a save of the texts.
const TEXT: &str = r#"["body", "title"]"#;

/// The changed fields of an upload to a post's gallery.
const GALLERY: &str = r#"["images"]"#;

/// The changed fields of an upload of a post's index image.
const INDEX: &str = r#"["index_image"]"#;

/// The changed fields of an upload of an author's or a colleague's image.
const IMAGE: &str = r#"["image"]"#;

/// The last second of 9 December in Budapest, which is on 9 December in UTC.
const BEFORE_MIDNIGHT: &str = "2026-12-09 23:59:59+01";

/// The first second of [`DECEMBER`]'s day in Budapest, still 9 December in UTC.
const MIDNIGHT: &str = "2026-12-10 00:00:00+01";

/// Adds the entry `change` of the person `actor`, under a request of its own.
async fn change(db: &DatabaseConnection, actor: i64, change: Change<'_>) {
    let (action, entity, id, fields, when) = change;
    write(
        db,
        &format!(
            "INSERT INTO activity_log (actor_kind, actor_id, action, entity_type, entity_id, \
             occurred_at, details, request_id) \
             VALUES ('user', {actor}, '{action}', '{entity}', {id}, '{when}', \
             jsonb_build_object('changed_fields', '{fields}'::jsonb), gen_random_uuid()::text)"
        ),
    )
    .await;
}

/// Writes the entries of each case for a person of its own, named after the
/// case, and checks that they are `expected` edits. At most ten cases, because
/// ten people are named.
async fn assert_edits(expected: i64, cases: &[(&str, &[Change<'_>])]) {
    with_app(|_router, ctx| async move {
        for (id, (name, changes)) in (1..).zip(cases) {
            person(&ctx.db, id, name).await;
            for one in *changes {
                change(&ctx.db, id, *one).await;
            }
        }
        let edits = read(&ctx.db).await;
        for (name, _) in cases {
            let row = edits.rows.iter().find(|row| row.name == *name);
            let counted = row.map(|row| (row.long, row.short));
            assert_eq!(counted, Some((expected, expected)), "{name}");
        }
    })
    .await;
}

#[tokio::test]
async fn the_images_of_a_record_count_with_what_else_was_done_to_it_that_day() {
    assert_edits(
        1,
        &[
            (
                "an index image and a gallery with the save of the texts",
                &[
                    ("update", "posts", 1, INDEX, DECEMBER),
                    ("update", "posts", 1, GALLERY, DECEMBER),
                    ("update", "posts", 1, GALLERY, DECEMBER),
                    ("update", "posts", 1, TEXT, DECEMBER),
                ],
            ),
            (
                "a gallery after the creation, a day later in UTC",
                &[
                    ("create", "posts", 1, "[]", MIDNIGHT),
                    ("update", "posts", 1, GALLERY, DECEMBER),
                ],
            ),
            (
                "images alone",
                &[
                    ("update", "posts", 1, INDEX, DECEMBER),
                    ("update", "posts", 1, GALLERY, DECEMBER),
                    ("update", "posts", 1, GALLERY, DECEMBER),
                ],
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn images_do_not_count_with_another_record_or_day_or_save() {
    assert_edits(
        2,
        &[
            (
                "the image of an author and of a colleague with the same id",
                &[
                    ("update", "authors", 1, IMAGE, DECEMBER),
                    ("update", "authors", 1, IMAGE, DECEMBER),
                    ("update", "colleagues", 1, IMAGE, DECEMBER),
                ],
            ),
            (
                "the images of one post and the texts of another",
                &[
                    ("update", "posts", 1, GALLERY, DECEMBER),
                    ("update", "posts", 2, TEXT, DECEMBER),
                ],
            ),
            (
                "images on two days",
                &[
                    ("update", "posts", 1, GALLERY, BEFORE_MIDNIGHT),
                    ("update", "posts", 1, GALLERY, MIDNIGHT),
                ],
            ),
            (
                "images on the day after the texts",
                &[
                    ("update", "posts", 1, TEXT, BEFORE_MIDNIGHT),
                    ("update", "posts", 1, GALLERY, MIDNIGHT),
                ],
            ),
            // No upload changes a text too, goes back to an earlier version, or
            // replaces the image of a partner banner, which is a file of the
            // media library: each of these is a save.
            (
                "two saves of a gallery and a title",
                &[
                    ("update", "posts", 1, r#"["images", "title"]"#, DECEMBER),
                    ("update", "posts", 1, r#"["images", "title"]"#, DECEMBER),
                ],
            ),
            (
                "two reverts of a gallery",
                &[
                    ("revert", "posts", 1, GALLERY, DECEMBER),
                    ("revert", "posts", 1, GALLERY, DECEMBER),
                ],
            ),
            (
                "two saves of the image of a banner",
                &[
                    ("update", "banners", 1, IMAGE, DECEMBER),
                    ("update", "banners", 1, IMAGE, DECEMBER),
                ],
            ),
        ],
    )
    .await;
}

#[tokio::test]
async fn the_images_of_a_record_count_in_the_period_of_their_day() {
    with_app(|_router, ctx| async move {
        person(&ctx.db, 1, "Minta Mária").await;
        for when in [OCTOBER, OCTOBER, DECEMBER, DECEMBER] {
            change(&ctx.db, 1, ("update", "posts", 1, GALLERY, when)).await;
        }
        assert_eq!(named(&read(&ctx.db).await), [(1, 2, 1)]);
    })
    .await;
}

#[tokio::test]
async fn a_person_is_named_whatever_became_of_the_account() {
    with_app(|_router, ctx| async move {
        for (id, name) in [
            (1, "Aktív Anna"),
            (2, "Inaktív Imre"),
            (3, "Törölt Tamás"),
            (4, "Törölt felhasználó #4"),
            (5, "Szerkesztés Nélküli"),
        ] {
            person(&ctx.db, id, name).await;
        }
        write(
            &ctx.db,
            "UPDATE users SET active = false WHERE id IN (2, 4); \
             UPDATE users SET deleted_at = '2026-12-20 08:00+00' WHERE id IN (3, 4); \
             UPDATE users SET anonymised_at = '2026-12-21 08:00+00', email = NULL, \
             password_hash = NULL WHERE id = 4",
        )
        .await;
        for id in 1..=4 {
            entry(&ctx.db, id, "update", DECEMBER, &format!("r{id}")).await;
        }
        let person = |id, name: &str, active| UserEdits {
            id,
            name: name.to_owned(),
            active,
            long: 1,
            short: 1,
        };
        assert_eq!(
            read(&ctx.db).await,
            EditsPerUser {
                rows: vec![
                    person(1, "Aktív Anna", true),
                    person(2, "Inaktív Imre", false),
                    person(4, "Törölt felhasználó #4", false),
                    person(3, "Törölt Tamás", false),
                ],
                others: 0,
            }
        );
    })
    .await;
}

#[tokio::test]
async fn ten_people_are_named_in_a_fixed_order_and_the_rest_is_counted() {
    with_app(|_router, ctx| async move {
        assert_eq!(read(&ctx.db).await, EditsPerUser::default(), "nobody yet");
        // The ids run against the order: thirteen people with the numbers of
        // their edits in October and in December.
        let people: [(&str, usize, usize); 13] = [
            // „Zs” is a letter after „Z”. The same name goes by id: the last
            // of the ten and the first that is left out.
            ("Zsolt", 1, 0),
            ("Zsolt", 1, 0),
            ("Zsuzsa", 1, 0),
            ("Zsuzsi", 1, 0),
            // One edit each in October: by the Hungarian alphabet.
            ("Ö", 1, 0),
            ("Csaba", 1, 0),
            ("Cz", 1, 0),
            ("Olga", 1, 0),
            ("Alma", 1, 0),
            // The same number in 90 days: the one who worked lately first.
            ("Zita", 3, 0),
            ("Zorán", 1, 2),
            // The most of the last 90 days, none of them lately.
            ("Zénó", 5, 0),
            ("Zelma", 0, 2),
        ];
        for (id, (name, october, december)) in (1..).zip(people) {
            person(&ctx.db, id, name).await;
            for (when, count) in [(OCTOBER, october), (DECEMBER, december)] {
                for n in 0..count {
                    entry(&ctx.db, id, "update", when, &format!("{id} {when} {n}")).await;
                }
            }
        }
        let edits = read(&ctx.db).await;
        let names: Vec<(&str, i64)> = edits
            .rows
            .iter()
            .map(|row| (row.name.as_str(), row.id))
            .collect();
        assert_eq!(
            names,
            [
                ("Zénó", 12),
                ("Zorán", 11),
                ("Zita", 10),
                ("Zelma", 13),
                ("Alma", 9),
                ("Cz", 7),
                ("Csaba", 6),
                ("Olga", 8),
                ("Ö", 5),
                ("Zsolt", 1),
            ]
        );
        assert_eq!(edits.others, 3);
    })
    .await;
}
