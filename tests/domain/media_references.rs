//! `domain::media_references::EntryFinder` against the same rule written as
//! SQL `LIKE` patterns (`crate::support::library_patterns`): for every text
//! and every entry both give one answer, whether the finder is asked about
//! the entry alone or together with others. That PostgreSQL's `LIKE` gives it
//! too is checked in `tests/models/media_library_references_each.rs`.

use std::collections::BTreeSet;

use backend3::domain::{
    media_paths::UploadsPath,
    media_references::{EntryFinder, Held, HexCase, Named, Spelling, address},
};
use proptest::prelude::*;

use crate::support::library_patterns::{entries, like, patterns, texts, written};

/// The entries that `text` names by the patterns.
fn by_patterns(patterns: &[Vec<String>], text: &str) -> BTreeSet<usize> {
    patterns
        .iter()
        .enumerate()
        .filter(|(_, patterns)| patterns.iter().any(|pattern| like(text, pattern)))
        .map(|(index, _)| index)
        .collect()
}

#[test]
fn every_spelling_with_every_end_is_found_as_the_patterns_find_it() {
    let entries = entries();
    for held in Held::ALL {
        let finder = EntryFinder::new(held, &entries);
        let patterns: Vec<Vec<String>> = entries
            .iter()
            .map(|(path, named)| patterns(held, path, *named))
            .collect();
        let texts = texts(held);
        let mut found = BTreeSet::new();
        let mut unnamed = 0;
        for text in &texts {
            let named = finder.named_in(text);
            assert_eq!(named, by_patterns(&patterns, text), "{held:?}: {text:?}");
            unnamed += usize::from(named.is_empty());
            found.extend(named);
        }
        // Each entry is named by some text, and some texts name none, so the
        // comparison is about both answers.
        assert_eq!(found.len(), entries.len(), "{held:?}");
        assert!(
            unnamed > 100 && unnamed < texts.len() / 2,
            "{held:?}: {unnamed} of {}",
            texts.len()
        );
    }
}

/// A segment of few letters, so that names start alike and one is often
/// another's encoded form.
fn segment() -> impl Strategy<Value = String> {
    "[ab2%0 &é\"?#._]{1,4}"
}

/// A path below `uploads/` of one to three segments, and what it is.
fn entry() -> impl Strategy<Value = (UploadsPath, Named)> {
    (
        proptest::collection::vec(
            prop_oneof![4 => segment(), 1 => Just("storage".to_owned()), 1 => Just("uploads".to_owned())],
            1..=3,
        ),
        proptest::sample::select(vec![Named::File, Named::Folder]),
    )
        .prop_filter_map("a path of the library", |(segments, named)| {
            let path = UploadsPath::parse(&format!("uploads/{}", segments.join("/"))).ok()?;
            Some((path, named))
        })
}

/// A piece of a text: the address of one of the entries, or what stands
/// around addresses, whole and broken off.
#[derive(Debug, Clone)]
enum Piece {
    /// An entry's address in a spelling.
    Address(proptest::sample::Index, Spelling, HexCase),
    /// Any other text.
    Other(String),
}

/// Any [`Piece`].
fn piece() -> impl Strategy<Value = Piece> {
    let address = (
        any::<proptest::sample::Index>(),
        proptest::sample::select(Spelling::ALL.to_vec()),
        proptest::sample::select(vec![HexCase::Upper, HexCase::Lower]),
    )
        .prop_map(|(entry, spelling, case)| Piece::Address(entry, spelling, case));
    let around = proptest::sample::select(vec![
        "/storage/uploads",
        "/storage/uploads/",
        "/storage",
        "uploads/a",
        "https://verseghy-gimnazium.net",
        "<a href=\"",
        "\">x</a>",
        "\"",
        "?",
        "#",
        "/",
        ".",
        "..",
        " ",
        "\u{a0}",
        "\n",
        ")",
        "”",
        "&amp;",
        "&quot;",
        "%20",
        "x",
    ])
    .prop_map(|text| Piece::Other(text.to_owned()));
    prop_oneof![
        3 => address,
        4 => around,
        1 => ".{0,3}".prop_map(Piece::Other),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    #[test]
    fn any_text_names_what_the_patterns_say(
        entries in proptest::collection::vec(entry(), 1..6),
        pieces in proptest::collection::vec(piece(), 0..8),
        held in proptest::sample::select(Held::ALL.to_vec()),
    ) {
        let text: String = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Address(entry, spelling, case) => {
                    let (path, _) = entry.get(&entries);
                    written(held, &address(path, *spelling, *case))
                }
                Piece::Other(text) => text.clone(),
            })
            .collect();
        let patterns: Vec<Vec<String>> = entries
            .iter()
            .map(|(path, named)| patterns(held, path, *named))
            .collect();
        let expected = by_patterns(&patterns, &text);
        prop_assert_eq!(EntryFinder::new(held, &entries).named_in(&text), expected.clone());
        // Each entry alone has the answer that it has among the others.
        for (index, entry) in entries.iter().enumerate() {
            let alone = EntryFinder::new(held, std::slice::from_ref(entry)).named_in(&text);
            prop_assert_eq!(!alone.is_empty(), expected.contains(&index));
        }
    }
}
