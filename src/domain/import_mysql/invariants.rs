//! V8, the invariants of the imported data (docs/design/data-migration.md
//! §10): what each query asks the target after the last table, and what its
//! answer means.
//!
//! PostgreSQL holds every foreign key, unique index and CHECK of the written
//! tables as the rows go in, so a run that reaches V8 has met them all
//! (`tests/tasks/import_invariants.rs` proves from the catalogue that none of
//! them is unchecked, or put off to a commit that a dry run never reaches).
//! The queries say the most important ones again, by name, for two reasons: a
//! reader of the report sees what was established without knowing the schema,
//! and a migration that drops or weakens a constraint does not take the check
//! away with it. [`Invariant::held_by`] names the constraints behind each
//! query; [`Invariant::MenuDepth`] has none, because the schema knows no
//! levels: there the query is the only look at the stored rows.
//!
//! **Nothing is reported twice.** The queries read the target, where a row
//! that a dry run left out (a rule refused it, or an open D3 instance) does
//! not stand, and a defect that nobody signed has its proposed default. A post
//! without content (D4) breaks no invariant, so no query asks for one.
//!
//! A failure holds the table and the first ids, never a value of a row. It
//! fails either mode at its end, with every other problem of the run
//! ([`super::report::ReportParts::conclude`]).

use std::fmt;

use super::tables::{CheckOutcome, first_ids};

/// How many ids the query of an invariant returns.
pub const SHOWN_IDS: i64 = 10;

/// One invariant of V8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Invariant {
    /// Every published post has an author and a date.
    PublishedPostAuthorAndDate,
    /// Every published post has an index image.
    PublishedPostIndexImage,
    /// No two live canteen days have the same Budapest calendar day.
    LiveCanteenDates,
    /// No two live labels have the same name but for case.
    LiveLabelNames,
    /// No menu item stands deeper than two levels.
    MenuDepth,
    /// Every `page_link` item links a page that exists.
    PageLinkPage,
}

impl Invariant {
    /// Every invariant, in the order of the V8 row of data-migration.md §10.
    pub const ALL: [Self; 6] = [
        Self::PublishedPostAuthorAndDate,
        Self::PublishedPostIndexImage,
        Self::LiveCanteenDates,
        Self::LiveLabelNames,
        Self::MenuDepth,
        Self::PageLinkPage,
    ];

    /// The invariant's name in the report, which says what a counted row is.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::PublishedPostAuthorAndDate => "published_post_without_author_or_date",
            Self::PublishedPostIndexImage => "published_post_without_index_image",
            Self::LiveCanteenDates => "duplicate_live_canteen_date",
            Self::LiveLabelNames => "duplicate_live_label_name",
            Self::MenuDepth => "menu_item_below_two_levels",
            Self::PageLinkPage => "page_link_without_page",
        }
    }

    /// The target table whose rows are counted.
    #[must_use]
    pub const fn table(self) -> &'static str {
        match self {
            Self::PublishedPostAuthorAndDate | Self::PublishedPostIndexImage => "posts",
            Self::LiveCanteenDates => "canteen_days",
            Self::LiveLabelNames => "labels",
            Self::MenuDepth | Self::PageLinkPage => "menu_items",
        }
    }

    /// The constraints and unique indexes of the schema that already make a
    /// counted row impossible; empty for an invariant that the schema does not
    /// hold.
    #[must_use]
    pub const fn held_by(self) -> &'static [&'static str] {
        match self {
            Self::PublishedPostAuthorAndDate => {
                &["posts_published_has_author", "posts_published_has_date"]
            }
            Self::PublishedPostIndexImage => &["posts_published_has_index_image"],
            Self::LiveCanteenDates => &["canteen_days_live_date"],
            Self::LiveLabelNames => &["labels_live_lower_name_key"],
            Self::MenuDepth => &[],
            Self::PageLinkPage => &["menu_items_page_link_has_page", "menu_items_page_id_fkey"],
        }
    }

    /// The `SELECT` of the ids of the rows that break the invariant.
    ///
    /// Rows in the trash count too where the constraint behind the invariant
    /// does not ask whether a row is live. The import writes none.
    const fn broken_rows(self) -> &'static str {
        match self {
            Self::PublishedPostAuthorAndDate => {
                "SELECT id FROM posts WHERE published AND (author_id IS NULL OR date IS NULL)"
            }
            Self::PublishedPostIndexImage => {
                "SELECT id FROM posts WHERE published AND index_image IS NULL"
            }
            Self::LiveCanteenDates => {
                "SELECT id FROM (SELECT id, count(*) OVER \
                 (PARTITION BY (date AT TIME ZONE 'Europe/Budapest')::date) AS days \
                 FROM canteen_days WHERE deleted_at IS NULL) AS dated WHERE days > 1"
            }
            Self::LiveLabelNames => {
                "SELECT id FROM (SELECT id, count(*) OVER (PARTITION BY lower(name)) AS labels \
                 FROM labels WHERE deleted_at IS NULL) AS named WHERE labels > 1"
            }
            // An item whose parent has a parent is on the third level or
            // below, also in a cycle. A unit test holds this to
            // `MENU_MAX_DEPTH`.
            Self::MenuDepth => {
                "SELECT item.id FROM menu_items AS item \
                 JOIN menu_items AS parent ON parent.id = item.parent_id \
                 WHERE parent.parent_id IS NOT NULL"
            }
            Self::PageLinkPage => {
                "SELECT item.id FROM menu_items AS item \
                 LEFT JOIN pages AS page ON page.id = item.page_id \
                 WHERE item.kind = 'page_link' AND page.id IS NULL"
            }
        }
    }

    /// The query of the invariant: one row with `found`, the number of the
    /// rows that break it, and `ids`, the first of them in id order. `$1` is
    /// how many ids, [`SHOWN_IDS`].
    #[must_use]
    pub fn query(self) -> String {
        format!(
            "WITH broken AS ({}) SELECT (SELECT count(*) FROM broken) AS found, \
             ARRAY(SELECT id FROM broken ORDER BY id LIMIT $1) AS ids",
            self.broken_rows()
        )
    }
}

/// What the query of an invariant found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantResult {
    /// The invariant.
    pub invariant: Invariant,
    /// How many rows break it.
    pub found: usize,
    /// The first of their ids, in id order.
    pub first: Vec<i64>,
}

impl InvariantResult {
    /// Whether the invariant holds.
    #[must_use]
    pub const fn outcome(&self) -> CheckOutcome {
        if self.found == 0 {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }
}

impl fmt::Display for InvariantResult {
    /// The line of a broken invariant: its table, its name, the count and the
    /// first ids.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}: {}: {} row{}: id {}",
            self.invariant.table(),
            self.invariant.name(),
            self.found,
            if self.found == 1 { "" } else { "s" },
            first_ids(&self.first),
        )?;
        match self.found.saturating_sub(self.first.len()) {
            0 => Ok(()),
            more => write!(f, " and {more} more"),
        }
    }
}

/// What V8 found: one result per invariant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvariantsPart {
    results: Vec<InvariantResult>,
}

impl InvariantsPart {
    /// The part of `results`.
    ///
    /// - `results`: what the queries found, in any order.
    ///
    /// Returns `None` unless every invariant has exactly one result, so that a
    /// query that was not sent can never look like one that found nothing.
    #[must_use]
    pub fn new(mut results: Vec<InvariantResult>) -> Option<Self> {
        results.sort_by_key(|result| result.invariant);
        results
            .iter()
            .map(|result| result.invariant)
            .eq(Invariant::ALL)
            .then_some(Self { results })
    }

    /// The result of every invariant, in the order of [`Invariant::ALL`].
    #[must_use]
    pub fn results(&self) -> &[InvariantResult] {
        &self.results
    }

    /// The results of the broken invariants.
    pub fn broken(&self) -> impl Iterator<Item = &InvariantResult> {
        self.results.iter().filter(|result| result.found > 0)
    }

    /// The outcome of V8 as a whole.
    #[must_use]
    pub fn outcome(&self) -> CheckOutcome {
        if self.broken().next().is_none() {
            CheckOutcome::Passed
        } else {
            CheckOutcome::Failed
        }
    }
}

#[cfg(test)]
pub(super) mod testing {
    use super::{Invariant, InvariantResult, InvariantsPart};

    /// V8 with the rows `broken` of one invariant, or with none.
    pub(crate) fn part(broken: Option<(Invariant, &[i64])>) -> InvariantsPart {
        let results = Invariant::ALL
            .map(|invariant| {
                let first = broken
                    .filter(|(of, _)| *of == invariant)
                    .map(|(_, ids)| ids.to_vec())
                    .unwrap_or_default();
                InvariantResult {
                    invariant,
                    found: first.len(),
                    first,
                }
            })
            .to_vec();
        InvariantsPart::new(results).expect("one result per invariant")
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::{testing::part, *};
    use crate::domain::menu::MENU_MAX_DEPTH;

    /// The V8 row of data-migration.md §10.
    const DOCUMENT: &str = include_str!("../../../docs/design/data-migration.md");

    #[test]
    fn every_invariant_of_the_document_has_one_query() {
        let row = DOCUMENT
            .lines()
            .find(|line| line.starts_with("| V8 |"))
            .expect("the V8 row");
        // Each query of the row ends in "= 0".
        assert_eq!(row.matches("= 0").count(), Invariant::ALL.len(), "{row}");
        let names: BTreeSet<&str> = Invariant::ALL.map(Invariant::name).into();
        assert_eq!(names.len(), Invariant::ALL.len());
        for invariant in Invariant::ALL {
            assert!(row.contains(invariant.name()), "{}", invariant.name());
            for constraint in invariant.held_by() {
                assert!(row.contains(constraint), "{constraint}");
            }
            let query = invariant.query();
            assert!(query.contains(invariant.table()), "{query}");
            assert!(query.contains("LIMIT $1"), "{query}");
        }
    }

    #[test]
    fn the_menus_query_is_written_for_the_depth_of_the_menu() {
        assert_eq!(MENU_MAX_DEPTH, 2);
        assert_eq!(Invariant::MenuDepth.held_by(), [] as [&str; 0]);
    }

    #[test]
    fn a_broken_invariant_names_its_table_the_count_and_the_first_ids() {
        let one = InvariantResult {
            invariant: Invariant::MenuDepth,
            found: 1,
            first: vec![7],
        };
        assert_eq!(
            one.to_string(),
            "menu_items: menu_item_below_two_levels: 1 row: id 7"
        );
        let many = InvariantResult {
            invariant: Invariant::LiveLabelNames,
            found: 12,
            first: vec![2, 5, 9],
        };
        assert_eq!(
            many.to_string(),
            "labels: duplicate_live_label_name: 12 rows: id 2, 5, 9 and 9 more"
        );
        assert_eq!(one.outcome(), CheckOutcome::Failed);
    }

    #[test]
    fn a_part_needs_a_result_of_every_invariant() {
        let whole = part(None);
        assert_eq!(whole.outcome(), CheckOutcome::Passed);
        assert_eq!(whole.broken().count(), 0);
        let mut results = whole.results().to_vec();
        results.reverse();
        assert_eq!(InvariantsPart::new(results.clone()), Some(whole));
        let last = results.pop().expect("a result");
        assert_eq!(InvariantsPart::new(results.clone()), None);
        results.push(results[0].clone());
        assert_eq!(InvariantsPart::new(results.clone()), None);
        results.push(last);
        assert_eq!(InvariantsPart::new(results), None);
    }

    proptest! {
        #[test]
        fn the_part_fails_exactly_when_a_row_breaks_an_invariant(
            found in proptest::array::uniform6(0_usize..4),
        ) {
            let results = Invariant::ALL
                .into_iter()
                .zip(found)
                .map(|(invariant, found)| InvariantResult {
                    invariant,
                    found,
                    first: (1..).take(found).collect(),
                })
                .collect();
            let part = InvariantsPart::new(results).expect("one result each");
            let broken = found.iter().filter(|&&found| found > 0).count();
            prop_assert_eq!(part.broken().count(), broken);
            prop_assert_eq!(part.outcome() == CheckOutcome::Passed, broken == 0);
            prop_assert!(part.broken().all(|result| result.outcome() == CheckOutcome::Failed));
        }
    }
}
