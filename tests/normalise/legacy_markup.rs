//! V6 of data-migration.md §10 over the expected fixture outputs: none holds
//! any of the legacy markup that the check counts.
//!
//! The counting is the import's own
//! (`domain::import_mysql::legacy_markup`), which it runs over every body that
//! it stored. Here it says that no fixture pins a leftover, whatever rule it is
//! about; and since every form occurs in a fixture's input, a form that is
//! counted wrongly fails too.

use std::collections::BTreeSet;

use backend3::domain::import_mysql::legacy_markup::{LegacyCounts, LegacyMarkup};
use scraper::Html;

use super::fixtures::fixtures;

/// The forms of legacy markup that `html` holds, by their names.
fn legacy_markup(html: &str) -> BTreeSet<&'static str> {
    LegacyCounts::of(&Html::parse_fragment(html))
        .iter()
        .filter(|(_, count)| *count > 0)
        .map(|(form, _)| form.name())
        .collect()
}

#[test]
fn no_expected_output_holds_legacy_markup() {
    let mut met = BTreeSet::new();
    for (name, (input, expected)) in fixtures() {
        met.extend(legacy_markup(&input));
        assert_eq!(legacy_markup(&expected), BTreeSet::new(), "{name}");
    }
    let all: BTreeSet<_> = LegacyMarkup::ALL.map(LegacyMarkup::name).into();
    assert_eq!(met, all, "some form is in no input");
}
