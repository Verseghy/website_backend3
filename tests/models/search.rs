//! The shared search match against PostgreSQL (`models::search`; parity
//! SHR-04; ADR 0020 §3): case and accents do not count, `%`, `_` and `\`
//! mean themselves, also when `unaccent` makes them from another code point,
//! and a type-ahead offers at most 20 rows. The labels serve as the text to
//! search. Every name is invented.

use backend3::{
    domain::search_term::SearchTerm,
    models::{
        labels::{ActiveModel, Column, Model},
        search,
    },
};
use sea_orm::{
    ActiveModelTrait, ActiveValue::Set, DatabaseConnection, IntoSimpleExpr, QueryFilter, QueryOrder,
};

use crate::support::with_app;

/// Creates a live label called `name`.
async fn label(db: &DatabaseConnection, name: &str) {
    let label = ActiveModel {
        name: Set(name.to_owned()),
        color: Set("#123456".to_owned()),
        ..Default::default()
    };
    label
        .insert(db)
        .await
        .unwrap_or_else(|error| panic!("{name}: {error}"));
}

/// The checked term of `raw`.
fn term(raw: &str) -> SearchTerm {
    SearchTerm::parse(raw)
        .unwrap_or_else(|error| panic!("{raw:?} {error}"))
        .unwrap_or_else(|| panic!("{raw:?} is empty"))
}

/// The names that contain the term of `raw`, in the order of their ids.
async fn found(db: &DatabaseConnection, raw: &str) -> Vec<String> {
    Model::find_live()
        .filter(search::contains(
            Column::Name.into_simple_expr(),
            &term(raw),
        ))
        .order_by_asc(Column::Id)
        .all(db)
        .await
        .unwrap_or_else(|error| panic!("{raw:?}: {error}"))
        .into_iter()
        .map(|label| label.name)
        .collect()
}

#[tokio::test]
async fn every_hungarian_vowel_matches_whatever_its_case_and_accent() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        let vowels = [
            ("a", "á"),
            ("e", "é"),
            ("i", "í"),
            ("o", "ó"),
            ("o", "ö"),
            ("o", "ő"),
            ("u", "ú"),
            ("u", "ü"),
            ("u", "ű"),
        ];
        for (index, (plain, accented)) in vowels.into_iter().enumerate() {
            // The index keeps the vowels that fold to one letter apart.
            let lower = format!("{index} k{accented}k");
            let upper = format!("{index} T{}T", accented.to_uppercase());
            label(db, &lower).await;
            label(db, &upper).await;
            for vowel in [plain, accented] {
                for typed in [vowel.to_owned(), vowel.to_uppercase()] {
                    let typed_k = format!("{index} k{typed}k");
                    assert_eq!(found(db, &typed_k).await, [lower.as_str()], "{typed_k}");
                    let typed_t = format!("{index} t{typed}t");
                    assert_eq!(found(db, &typed_t).await, [upper.as_str()], "{typed_t}");
                }
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_term_matches_inside_a_text_and_only_there() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for name in ["Iskolai Ünnepség", "Tanév nyitó", "Őszi kirándulás"] {
            label(db, name).await;
        }
        for typed in ["UNNEP", "ünnepség", "iskolai u", "  ség "] {
            assert_eq!(found(db, typed).await, ["Iskolai Ünnepség"], "{typed}");
        }
        assert_eq!(found(db, "oszi").await, ["Őszi kirándulás"]);
        // White space inside the term is part of it: no word splitting.
        assert_eq!(found(db, "tanev nyito").await, ["Tanév nyitó"]);
        for typed in ["nyitó tanév", "tanév  nyitó", "ünnepek"] {
            assert!(found(db, typed).await.is_empty(), "{typed}");
        }
        // A decomposed „ü”, as macOS writes file names.
        assert_eq!(found(db, "u\u{308}nnep").await, ["Iskolai Ünnepség"]);
    })
    .await;
}

#[tokio::test]
async fn wildcards_and_the_escape_character_mean_themselves() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        // Each literal beside a text that the wildcard would match.
        let names = [
            "100% siker",
            "1000 siker",
            "a_b",
            "axb",
            r"x\y",
            "xy",
            r"z\%_w",
            "zqw",
        ];
        for name in names {
            label(db, name).await;
        }
        for (typed, expected) in [
            ("0% s", vec!["100% siker"]),
            ("a_b", vec!["a_b"]),
            (r"x\", vec![r"x\y"]),
            (r"x\y", vec![r"x\y"]),
            (r"\%_", vec![r"z\%_w"]),
            ("%", vec!["100% siker", r"z\%_w"]),
            ("_", vec!["a_b", r"z\%_w"]),
            (r"\", vec![r"x\y", r"z\%_w"]),
            (r"\\", vec![]),
            ("%%", vec![]),
            // ADR 0020's six code points, which `unaccent` folds to `\`,
            // `%` or `_`: escaped after the folding, they match the
            // character they fold to, and nothing else.
            ("x\u{2216}", vec![r"x\y"]),
            ("x\u{fe68}", vec![r"x\y"]),
            ("x\u{ff3c}", vec![r"x\y"]),
            ("0\u{fe6a} s", vec!["100% siker"]),
            ("0\u{ff05} s", vec!["100% siker"]),
            ("a\u{ff3f}b", vec!["a_b"]),
        ] {
            assert_eq!(found(db, typed).await, expected, "{typed:?}");
        }
        // The same code points in a stored text are found by either spelling.
        label(db, "50\u{ff05} kedvezmény").await;
        for typed in ["50%", "50\u{ff05}", "50\u{fe6a} KEDVEZMENY"] {
            assert_eq!(found(db, typed).await, ["50\u{ff05} kedvezmény"]);
        }
        // SQL in a term is text.
        assert_eq!(
            found(db, "'; DROP TABLE labels; --").await,
            Vec::<String>::new()
        );
    })
    .await;
}

#[tokio::test]
async fn a_type_ahead_offers_at_most_20_rows_in_the_pickers_order() {
    with_app(|_router, ctx| async move {
        let db = &ctx.db;
        for number in 1..=25 {
            label(db, &format!("Étel {number:02}")).await;
        }
        label(db, "Ital").await;
        let offered = |typed: &'static str| async move {
            let term = SearchTerm::parse(typed).expect("a valid term");
            search::type_ahead(
                db,
                Model::find_live().order_by_desc(Column::Name),
                [Column::Name, Column::Color].map(IntoSimpleExpr::into_simple_expr),
                term.as_ref(),
            )
            .await
            .expect("rows")
            .into_iter()
            .map(|label| label.name)
            .collect::<Vec<_>>()
        };
        let newest: Vec<String> = (6..=25).rev().map(|n| format!("Étel {n:02}")).collect();
        assert_eq!(offered("etel").await, newest);
        assert_eq!(offered("ETEL 2").await.len(), 6);
        assert_eq!(offered("ital").await, ["Ital"]);
        assert_eq!(offered("leves").await, Vec::<String>::new());
        // Any of the columns, and no filter before anything is typed: the
        // limit holds all the same.
        assert_eq!(offered("#1234").await.len(), 20);
        assert_eq!(offered(" ").await.len(), 20);
    })
    .await;
}
