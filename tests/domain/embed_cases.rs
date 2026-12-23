//! The embed case table, `tests/fixtures/embed_cases.json`, against the
//! import normaliser (N1 and N2 of data-migration.md §7.1).
//!
//! Why the table is a file: the normaliser writes the embeds that the
//! admin's editor writes, byte for byte, with a Rust copy of what the
//! editor's nodes read and store (`src/domain/normalise/embeds.rs`). The
//! admin's Vitest test (`admin/src/rich-text/embed-cases.test.ts`) makes the
//! same `stored` markup from the same iframes with the editor's own code, so
//! a rule that changes on one side and not on the other fails one of the two
//! tests.
//!
//! Every case's iframe goes through the normaliser three times: on its own,
//! in a paragraph, and in the oEmbed wrapper of `CKEditor` 4. A case with a
//! `stored` paragraph must become exactly that paragraph each time, with
//! nothing left for review. A case with a `null` is an iframe that the editor
//! does not embed: the normaliser must write no iframe for it, and leave a
//! removal that stops the import, except for the iframe or the wrapper of a
//! service that is no provider, which becomes a link. The file itself is checked
//! too: an unknown or a missing member (`stored` included, which may be
//! `null` but not left out) and a repeated name fail.

use std::collections::BTreeSet;

use backend3::domain::normalise::{Rule, normalise};
use backend3::domain::rich_text::{SanitizePolicy, Sanitizer};
use serde::Deserialize;

use crate::support::repository_root;

/// The case table's path below the repository root.
const CASES: &str = "tests/fixtures/embed_cases.json";

/// The case table: what it is, and its cases.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct CaseFile {
    /// What the file holds, for its readers.
    description: String,
    /// The embeds, in no particular order.
    cases: Vec<Case>,
}

/// One legacy iframe.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Case {
    /// What the case shows, unique in the file.
    name: String,
    /// The iframe as a legacy body holds it.
    iframe: String,
    /// The canonical paragraph of the same embed, or `null` when it is none.
    /// The member is required: `deserialize_with` keeps serde from reading a
    /// missing one as `null`.
    #[serde(deserialize_with = "Option::deserialize")]
    stored: Option<String>,
}

/// Reads and parses the case table; panics with what is wrong.
fn read_cases() -> Vec<Case> {
    let path = repository_root().join(CASES);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("{}: {error}", path.display()));
    let file: CaseFile = serde_json::from_str(&text).unwrap_or_else(|error| {
        panic!("{CASES} is not the case table its module documentation describes: {error}")
    });
    assert!(
        !file.description.trim().is_empty(),
        "{CASES} says what it holds"
    );
    file.cases
}

/// The bodies a case's iframe is tried in, with whether each is a wrapper.
fn bodies(iframe: &str) -> [(String, bool); 3] {
    [
        (iframe.to_owned(), false),
        (format!("<p>{iframe}</p>"), false),
        (
            format!(
                r#"<div data-oembed-url="https://video.example.org/1"><div style="max-width:320px;margin:auto;">{iframe}</div></div>"#
            ),
            true,
        ),
    ]
}

#[test]
fn the_case_table_is_well_formed() {
    let cases = read_cases();
    let mut names = BTreeSet::new();
    for case in &cases {
        assert!(!case.name.trim().is_empty(), "{CASES}: a case has no name");
        assert!(
            names.insert(case.name.as_str()),
            "{}: the name is repeated",
            case.name
        );
        assert_eq!(
            case.iframe.matches("<iframe").count(),
            1,
            "{}: the case is one iframe",
            case.name
        );
    }
    for marker in ["data-youtube-video", "data-padlet-embed"] {
        assert!(
            cases
                .iter()
                .filter_map(|case| case.stored.as_deref())
                .any(|stored| stored.contains(marker)),
            "{CASES} has a stored case with {marker}"
        );
    }
    assert!(
        cases.iter().any(|case| case.stored.is_none()),
        "{CASES} has a refused case"
    );
}

#[test]
fn every_case_is_what_the_normaliser_writes() {
    let sanitizer = Sanitizer::new(SanitizePolicy::content_v1()).expect("a valid policy");
    for case in read_cases() {
        for (body, wrapped) in bodies(&case.iframe) {
            let name = &case.name;
            let out = normalise(&body, &sanitizer)
                .unwrap_or_else(|error| panic!("{name}: {body} was refused: {error}"));
            if let Some(stored) = &case.stored {
                assert_eq!(&out.html, stored, "{name}: {body}");
                assert!(
                    !out.report.has_unplanned_removals(),
                    "{name}: {body}: {:?}",
                    out.report
                );
            } else {
                assert!(!out.html.contains("<iframe"), "{name}: {body}");
                let link = if wrapped {
                    Rule::OembedToLink
                } else {
                    Rule::IframeToLink
                };
                let linked = out.report.count(link) == 1;
                assert!(
                    out.report.has_unplanned_removals() || linked,
                    "{name}: {body}: the embed went without a word: {:?}",
                    out.report
                );
                // An editor looks for the provider's video or board; a link
                // would hide that the embed was lost.
                let of_a_provider = ["youtu", "padlet"]
                    .iter()
                    .any(|word| case.iframe.contains(word));
                assert!(
                    !(of_a_provider && linked),
                    "{name}: {body}: a provider's embed became a link"
                );
            }
        }
    }
}
