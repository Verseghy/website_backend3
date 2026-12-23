//! The pure part of the labels step (docs/design/data-migration.md §6.2):
//! from a row of the legacy `posts_labels` to a row of `labels`, and D8, the
//! merge of the labels with equal names (§8.1).
//!
//! `id`, `name` and `color` are copied verbatim (§5.3), and the step adds
//! `snapshot_at` as `created_at` and `updated_at`, because `posts_labels` has
//! no timestamps (§5.2). A copied value still has to meet the label rules of
//! [`crate::domain::labels`], which every admin save meets, with the two
//! differences that the specification makes for an imported row:
//!
//! - nothing is trimmed, so the colour must be `#rrggbb` as it stands;
//! - a name over the length limit is imported and reported, not refused
//!   (§4.3, §5.3: `Exemption::LengthLimit`). The next save in the admin
//!   asks for a shorter one.
//!
//! **D8.** Labels whose names are equal under the legacy collation become
//! one label ([`DuplicateNames`]): the one that the group's
//! `[[label_duplicate]]` entry keeps, by default the one with the most posts
//! and, on a tie, the lowest id. The kept label is imported like any other,
//! its name and colour as they are; the others are dropped, and
//! [`LabelMerges`] says which label the `post_labels` step links their posts
//! to (§6.3). [`PostLinks`] applies it to the legacy links.
//!
//! Which names are equal is MySQL's answer, read with the rows
//! (`super::source_session::label_groups_statement`). `utf8mb4_unicode_ci`
//! ignores case, accents and trailing spaces and has rules of its own for
//! many other characters (`ß` equals `ss`, and all characters above U+FFFF,
//! most emoji among them, equal each other), so a copy of it here could
//! disagree with the source. The rule therefore sees ids and counts only,
//! never a name.
//!
//! The target's own rule, unique `lower(name)` among the live labels
//! (`labels_live_lower_name_key`), tells accents apart and so asks for less.
//! It stays the database's to enforce: a pair of names that only it finds
//! equal, such as a letter whose case pair is younger than the legacy
//! collation, is refused there (§4.2).

use std::{
    cmp::Reverse,
    collections::{BTreeMap, BTreeSet},
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};

use super::{
    defects::{Decisions, DefectId, DefectRule, Instance, Proposal, PublicPath, Subject, Value},
    digests::{DigestColumn, DigestValue, DigestedTable, ExpectedCell, RowDetail},
    resolutions::LabelDuplicate,
    tables::ExemptedRow,
};
use crate::domain::{
    input::{self, FieldError, FieldRule},
    labels::{COLOR_FIELD, LabelRevision, NAME_FIELD, NAME_MAX_CHARS},
};

/// The legacy table of the labels.
pub const LEGACY_TABLE: &str = "posts_labels";

/// The legacy join table of posts and labels.
pub const LEGACY_LINK_TABLE: &str = "posts_pivot_labels_data";

/// How V4 compares `labels` ([`LegacyLabel::expected_cells`]). The rows are
/// listed in the report: the public label pages show every one.
pub const LABEL_DIGESTS: DigestedTable = DigestedTable {
    table: "labels",
    key: &["id"],
    columns: &[
        DigestColumn::source("id"),
        DigestColumn::source(NAME_FIELD),
        DigestColumn::source(COLOR_FIELD),
        DigestColumn::transform("created_at"),
        DigestColumn::transform("updated_at"),
        DigestColumn::transform("created_by"),
        DigestColumn::transform("updated_by"),
        DigestColumn::transform("deleted_at"),
        DigestColumn::transform("deleted_by"),
    ],
    detail: RowDetail::Listed,
};

/// How V4 compares `post_labels` ([`LegacyPostLabel::expected_cells`]). The
/// label is the import's, because D8 re-points it. The rows are listed: they
/// hold two ids, which their key shows anyway.
pub const POST_LABEL_DIGESTS: DigestedTable = DigestedTable {
    table: "post_labels",
    key: &["post_id", "label_id"],
    columns: &[
        DigestColumn::source("post_id"),
        DigestColumn::transform("label_id"),
    ],
    detail: RowDetail::Listed,
};

/// A row of the legacy `posts_labels`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyLabel {
    /// The label's id, which it keeps.
    pub id: NonZeroU32,
    /// The name, as stored.
    pub name: String,
    /// The colour, as stored.
    pub color: String,
}

impl LegacyLabel {
    /// Checks the label against the rules of a label save, as the module
    /// documentation says, and returns the rule it is exempted from, if any.
    ///
    /// # Errors
    ///
    /// The [`FieldError`] of the first field that breaks a rule the import
    /// keeps: a name that is empty or only white space, then a colour that
    /// is not `#rrggbb`.
    pub fn check(&self) -> Result<Option<ExemptedRow>, FieldError> {
        // No limit here: the length is the one rule that is only reported.
        input::required_text(NAME_FIELD, &self.name, usize::MAX)?;
        if !input::is_color(&self.color) {
            return Err(FieldError::new(COLOR_FIELD, FieldRule::InvalidColor));
        }
        Ok(ExemptedRow::over_length(
            self.id,
            NAME_FIELD,
            &self.name,
            NAME_MAX_CHARS,
        ))
    }

    /// The snapshot of the label's `import` revision: the imported state,
    /// which is the legacy one (data-migration.md §5.4).
    #[must_use]
    pub fn revision_snapshot(&self) -> LabelRevision {
        LabelRevision {
            name: self.name.clone(),
            color: self.color.clone(),
        }
    }

    /// What V4 expects the label's row to hold, in the order of
    /// [`LABEL_DIGESTS`].
    ///
    /// - `snapshot_at`: the run's argument, which stands for the timestamps
    ///   that the legacy table does not have.
    #[must_use]
    pub fn expected_cells(&self, snapshot_at: DateTime<Utc>) -> Vec<ExpectedCell> {
        let mut cells = vec![
            DigestValue::Integer(self.id.get().into()).into(),
            DigestValue::text(&self.name).into(),
            DigestValue::text(&self.color).into(),
            ExpectedCell::snapshot_at(snapshot_at),
            ExpectedCell::snapshot_at(snapshot_at),
        ];
        cells.extend(ExpectedCell::unset_audit());
        cells
    }
}

/// A row of the legacy `posts_pivot_labels_data`: a post carries a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LegacyPostLabel {
    /// The label (`labels_id`).
    pub label_id: i64,
    /// The post (`posts_id`).
    pub post_id: i64,
}

impl LegacyPostLabel {
    /// What V4 expects the link's row to hold, in the order of
    /// [`POST_LABEL_DIGESTS`]: the link as [`PostLinks::iter`] gives it, after
    /// D8.
    #[must_use]
    pub fn expected_cells(&self) -> Vec<ExpectedCell> {
        vec![
            DigestValue::Integer(self.post_id).into(),
            DigestValue::Integer(self.label_id).into(),
        ]
    }
}

/// The labels of the legacy posts after D8 (data-migration.md §6.3): every
/// link of `posts_pivot_labels_data`, re-pointed through the merge map. The
/// posts step takes each post's label ids from it for the revision
/// snapshots, which cannot be amended later, and the `post_labels` step its
/// rows, so the two cannot differ.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PostLinks {
    /// Each post's labels after the merges.
    labels: BTreeMap<i64, BTreeSet<i64>>,
    /// How many legacy links there are.
    source_rows: usize,
}

impl PostLinks {
    /// The links of `links` with every merged label replaced by the kept
    /// one.
    ///
    /// - `links`: every row of `posts_pivot_labels_data`.
    /// - `merges`: what D8 decided ([`LabelMerges`]).
    #[must_use]
    pub fn new(links: &[LegacyPostLabel], merges: &LabelMerges) -> Self {
        let mut labels: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        for link in links {
            labels
                .entry(link.post_id)
                .or_default()
                .insert(merges.label_for(link.label_id));
        }
        Self {
            labels,
            source_rows: links.len(),
        }
    }

    /// The ids of a post's labels, ascending, as its revision snapshot holds
    /// them; none for a post without labels.
    ///
    /// - `post`: the post's id.
    #[must_use]
    pub fn label_ids(&self, post: i64) -> Vec<i64> {
        self.labels
            .get(&post)
            .map(|labels| labels.iter().copied().collect())
            .unwrap_or_default()
    }

    /// Every link to write, each pair once, by post, then label.
    pub fn iter(&self) -> impl Iterator<Item = LegacyPostLabel> + '_ {
        self.labels.iter().flat_map(|(&post_id, labels)| {
            labels
                .iter()
                .map(move |&label_id| LegacyPostLabel { label_id, post_id })
        })
    }

    /// How many rows the legacy table has.
    #[must_use]
    pub const fn source_rows(&self) -> usize {
        self.source_rows
    }

    /// How many legacy links became equal to another one: a post that
    /// carried two labels of one D8 group keeps one link to the kept label.
    /// Only a merge makes two links equal, because the pair is the legacy
    /// table's primary key.
    #[must_use]
    pub fn collapsed(&self) -> usize {
        self.source_rows - self.labels.values().map(BTreeSet::len).sum::<usize>()
    }
}

/// What the D8 rule reads of a label: the group its name belongs to and how
/// many posts carry it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupedLabel {
    /// The label's id.
    pub id: NonZeroU32,
    /// The group of the labels whose names the legacy collation finds equal
    /// to this one's, named by its lowest id; a name of its own is a group
    /// of one.
    pub group: NonZeroU32,
    /// How many posts carry the label, drafts included.
    pub posts: usize,
}

/// The labels of `groups` with the number of their posts.
///
/// - `groups`: every label's id with its group's lowest id, as MySQL answers
///   `super::source_session::label_groups_statement`.
/// - `links`: every row of `posts_pivot_labels_data`, whose primary key
///   holds each post once per label.
#[must_use]
pub fn grouped_labels(
    groups: &[(NonZeroU32, NonZeroU32)],
    links: &[LegacyPostLabel],
) -> Vec<GroupedLabel> {
    let mut posts: BTreeMap<i64, usize> = BTreeMap::new();
    for link in links {
        *posts.entry(link.label_id).or_default() += 1;
    }
    groups
        .iter()
        .map(|&(id, group)| GroupedLabel {
            id,
            group,
            posts: posts.get(&id.get().into()).copied().unwrap_or(0),
        })
        .collect()
}

/// D8's resolution: the labels of a group become the one that is kept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LabelMerge {
    /// Every label of the group, the kept one included.
    pub labels: BTreeSet<NonZeroU32>,
    /// The label that is kept, with its name and colour.
    pub keep: NonZeroU32,
}

impl LabelMerge {
    /// The merge of `labels` into `keep`, as the report and the sign-off
    /// sheet show it: the id of the kept label.
    fn proposal(labels: BTreeSet<NonZeroU32>, keep: NonZeroU32) -> Proposal<Self> {
        Proposal {
            resolution: Self { labels, keep },
            shown: Value::Id(keep),
        }
    }
}

/// The D8 rule (data-migration.md §8.1): labels with equal names. A group is
/// named by its lowest id, as its entry is ([`LabelDuplicate`]), and its
/// precondition is the ids of all its labels, so a label that joined or left
/// the group since the sign-off stops `apply`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DuplicateNames;

impl DefectRule for DuplicateNames {
    type Row = GroupedLabel;
    type Entry = LabelDuplicate;
    type Resolution = LabelMerge;
    const DEFECT: DefectId = DefectId::D8;

    /// Every group of two or more labels, each with the public page of every
    /// label, so that the editors who read the sign-off sheet can see which
    /// label an id is (ADR 0052). The proposed default keeps the one with
    /// the most posts and, on a tie, the lowest id.
    fn detect(&self, rows: &[GroupedLabel]) -> Vec<Instance<LabelMerge>> {
        let mut groups: BTreeMap<NonZeroU32, Vec<&GroupedLabel>> = BTreeMap::new();
        for label in rows {
            groups.entry(label.group).or_default().push(label);
        }
        groups
            .into_iter()
            .filter(|(_, labels)| labels.len() > 1)
            .filter_map(|(group, labels)| {
                let keep = labels
                    .iter()
                    .max_by_key(|label| (label.posts, Reverse(label.id)))?
                    .id;
                let ids: BTreeSet<NonZeroU32> = labels.iter().map(|label| label.id).collect();
                let listed: Vec<NonZeroU32> = ids.iter().copied().collect();
                Some(
                    Instance::new(Subject::LabelGroup(group), Value::Ids(listed.clone()))
                        .with_paths(listed.iter().copied().map(PublicPath::Label).collect())
                        .with_rows(listed)
                        .with_proposed(LabelMerge::proposal(ids, keep)),
                )
            })
            .collect()
    }

    /// The labels that now share the name of the entry's lowest label: that
    /// label alone once the others were renamed or deleted, `None` when it
    /// is gone itself.
    fn found(&self, rows: &[GroupedLabel], subject: &Subject) -> Option<Value> {
        let Subject::LabelGroup(lowest) = subject else {
            return None;
        };
        let group = rows.iter().find(|label| label.id == *lowest)?.group;
        let ids: BTreeSet<NonZeroU32> = rows
            .iter()
            .filter(|label| label.group == group)
            .map(|label| label.id)
            .collect();
        Some(Value::Ids(ids.into_iter().collect()))
    }

    fn resolution(&self, entry: &LabelDuplicate) -> Proposal<LabelMerge> {
        LabelMerge::proposal(entry.expect_ids.iter().copied().collect(), entry.keep)
    }
}

/// The merge map of a run: for every label that D8 drops, the label that is
/// kept instead. The labels step returns it for the `post_labels` step,
/// which re-points the posts of a dropped label (data-migration.md §6.3).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LabelMerges(BTreeMap<i64, i64>);

impl LabelMerges {
    /// The label to import in place of `label`: the kept one for a label
    /// that a merge drops, otherwise `label` itself.
    ///
    /// - `label`: a legacy label id, such as [`LegacyPostLabel::label_id`].
    #[must_use]
    pub fn label_for(&self, label: i64) -> i64 {
        self.0.get(&label).copied().unwrap_or(label)
    }

    /// The ids that the merges change, dropped and kept ones alike, for the
    /// activity entry of `labels` (data-migration.md §5.4).
    #[must_use]
    pub fn changed_ids(&self) -> BTreeSet<i64> {
        self.0.iter().flat_map(|(from, to)| [*from, *to]).collect()
    }
}

impl From<&Decisions<LabelMerge>> for LabelMerges {
    /// The merges that a run of [`DuplicateNames`] decided.
    fn from(decisions: &Decisions<LabelMerge>) -> Self {
        Self(
            decisions
                .iter()
                .filter_map(|(_, decision)| decision.resolution())
                .flat_map(|merge| {
                    let keep = merge.keep;
                    merge
                        .labels
                        .iter()
                        .filter(move |label| **label != keep)
                        .map(move |label| (label.get().into(), keep.get().into()))
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{
        import_mysql::{
            defects::{DefectDetector, DefectOutcome, DefectsPart},
            digests::testing::row_by_column,
            options::Mode,
            resolutions::parse,
            tables::Exemption,
            values::RowKey,
        },
        labels::LabelInput,
    };

    fn link(post_id: i64, label_id: i64) -> LegacyPostLabel {
        LegacyPostLabel { label_id, post_id }
    }

    #[test]
    fn the_links_of_merged_labels_go_to_the_kept_one_and_equal_pairs_collapse() {
        // 4 and 40 became 9. Post 1 carried two of the three, post 2 only a
        // dropped one, post 3 none of them.
        let merges = LabelMerges([(4, 9), (40, 9)].into());
        let links = [link(1, 40), link(1, 9), link(1, 2), link(2, 4), link(3, 7)];
        let after = PostLinks::new(&links, &merges);
        assert_eq!(after.label_ids(1), [2, 9]);
        assert_eq!(after.label_ids(2), [9]);
        assert_eq!(after.label_ids(3), [7]);
        assert_eq!(after.label_ids(4), Vec::<i64>::new());
        assert_eq!(
            after.iter().collect::<Vec<_>>(),
            [link(1, 2), link(1, 9), link(2, 9), link(3, 7)]
        );
        assert_eq!((after.source_rows(), after.collapsed()), (5, 1));
        assert_eq!(PostLinks::new(&[], &merges), PostLinks::default());
    }

    proptest! {
        // Every legacy link is written or counted as collapsed, whatever
        // the merges; no written link names a merged label; and without a
        // merge the links are the legacy ones.
        #[test]
        fn every_legacy_link_is_written_or_collapsed(
            links in prop::collection::btree_set((1_i64..8, 1_i64..12), 0..40),
            merged in prop::collection::btree_map(6_i64..12, 1_i64..6, 0..5),
        ) {
            let links: Vec<LegacyPostLabel> =
                links.into_iter().map(|(post, label)| link(post, label)).collect();
            let merges = LabelMerges(merged);
            let after = PostLinks::new(&links, &merges);
            let written: Vec<LegacyPostLabel> = after.iter().collect();
            prop_assert_eq!(after.source_rows(), links.len());
            prop_assert_eq!(written.len() + after.collapsed(), links.len());
            for legacy in &links {
                prop_assert!(written.contains(&link(legacy.post_id, merges.label_for(legacy.label_id))));
            }
            for link in &written {
                prop_assert!(!merges.0.contains_key(&link.label_id));
                prop_assert!(after.label_ids(link.post_id).contains(&link.label_id));
            }
            let unmerged = PostLinks::new(&links, &LabelMerges::default());
            prop_assert_eq!(unmerged.iter().collect::<Vec<_>>(), links);
            prop_assert_eq!(unmerged.collapsed(), 0);
        }
    }

    fn label(name: &str, color: &str) -> LegacyLabel {
        LegacyLabel {
            id: NonZeroU32::new(7).expect("an id"),
            name: name.to_owned(),
            color: color.to_owned(),
        }
    }

    #[test]
    fn a_label_is_imported_verbatim() {
        let legacy = label(" Iskolai  élet ", "#1e88E5");
        assert_eq!(legacy.check(), Ok(None));
        assert_eq!(
            legacy.revision_snapshot(),
            LabelRevision {
                name: " Iskolai  élet ".to_owned(),
                color: "#1e88E5".to_owned(),
            }
        );
    }

    #[test]
    fn a_name_over_the_limit_is_exempted_and_counted() {
        assert_eq!(label(&"Ő".repeat(64), "#000000").check(), Ok(None));
        // Counted once trimmed, as a save counts it: 66 characters as stored.
        let padded = format!(" {} ", "Ő".repeat(64));
        assert_eq!(label(&padded, "#000000").check(), Ok(None));
        assert_eq!(
            label(&"Ő".repeat(65), "#000000").check(),
            Ok(Some(ExemptedRow {
                key: RowKey::id(7),
                field: "name",
                exemption: Exemption::LengthLimit { chars: 65, max: 64 },
            }))
        );
    }

    #[test]
    fn a_blank_name_and_a_colour_that_is_not_rrggbb_are_refused() {
        for name in ["", " \u{a0}\n"] {
            assert_eq!(
                label(name, "#000000").check(),
                Err(FieldError::new("name", FieldRule::Required)),
                "{name:?}"
            );
        }
        // The colour is not trimmed first: the column holds it verbatim.
        for color in ["", "red", "#fff", "#12345g", " #123456", "#123456\n"] {
            assert_eq!(
                label("Hírek", color).check(),
                Err(FieldError::new("color", FieldRule::InvalidColor)),
                "{color:?}"
            );
        }
    }

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("an id")
    }

    fn ids(numbers: &[u32]) -> Vec<NonZeroU32> {
        numbers.iter().copied().map(id).collect()
    }

    fn grouped(number: u32, group: u32, posts: usize) -> GroupedLabel {
        GroupedLabel {
            id: id(number),
            group: id(group),
            posts,
        }
    }

    /// Two groups and a label of its own: 9 has the most posts of the first
    /// group, 5 and 31 tie in the second.
    fn groups() -> [GroupedLabel; 6] {
        [
            grouped(4, 4, 2),
            grouped(5, 5, 3),
            grouped(9, 4, 7),
            grouped(20, 20, 40),
            grouped(22, 5, 1),
            grouped(31, 5, 3),
        ]
    }

    /// Runs the D8 rule over `rows` with the resolution file `entries`, and
    /// returns the merge map with the run's records and problems.
    fn merge(mode: Mode, entries: &str, rows: &[GroupedLabel]) -> (LabelMerges, DefectsPart) {
        let file = parse(&format!("version = 1\n{entries}")).expect("a valid file");
        let mut part = DefectsPart::default();
        let decisions = DefectDetector::new(mode, &file)
            .run(&DuplicateNames, rows, &mut part)
            .expect("no problem that stops the run");
        (LabelMerges::from(&decisions), part)
    }

    /// The outcomes, subjects, found values and proposals of `part`.
    fn records(part: &DefectsPart) -> Vec<(DefectOutcome, String, Option<String>, Option<String>)> {
        part.records()
            .iter()
            .map(|record| {
                assert_eq!(record.defect, DefectId::D8);
                (
                    record.outcome,
                    record.subject.to_string(),
                    record.found.as_ref().map(ToString::to_string),
                    record.proposed.as_ref().map(ToString::to_string),
                )
            })
            .collect()
    }

    const BOTH_SIGNED: &str = "[[label_duplicate]]\nexpect_ids = [9, 4]\nkeep = 4\n\
                               [[label_duplicate]]\nexpect_ids = [5, 22, 31]\nkeep = 22\n";

    #[test]
    fn the_posts_of_a_label_are_counted_from_its_links() {
        let link = |label_id, post_id| LegacyPostLabel { label_id, post_id };
        let links = [link(4, 1), link(9, 1), link(9, 2), link(77, 2)];
        assert_eq!(
            grouped_labels(&[(id(4), id(4)), (id(9), id(4)), (id(20), id(20))], &links),
            [grouped(4, 4, 1), grouped(9, 4, 2), grouped(20, 20, 0)]
        );
    }

    #[test]
    fn without_an_entry_the_label_with_most_posts_is_proposed_then_the_lowest_id() {
        let (merges, part) = merge(Mode::DryRun, "", &groups());
        assert_eq!(
            records(&part),
            [
                (
                    DefectOutcome::Uncovered,
                    "label group 4".to_owned(),
                    Some("[4, 9]".to_owned()),
                    Some("9".to_owned())
                ),
                (
                    DefectOutcome::Uncovered,
                    "label group 5".to_owned(),
                    Some("[5, 22, 31]".to_owned()),
                    Some("5".to_owned())
                ),
            ]
        );
        assert_eq!(part.records()[1].rows, ids(&[5, 22, 31]));
        assert_eq!(
            part.records()[1].paths,
            [5, 22, 31].map(|number| PublicPath::Label(id(number)))
        );
        assert_eq!(merges, LabelMerges([(4, 9), (22, 5), (31, 5)].into()));
        assert_eq!(merges.label_for(4), 9);
        assert_eq!(merges.label_for(9), 9);
        assert_eq!(merges.label_for(20), 20);
        assert_eq!(merges.label_for(1_000), 1_000, "a label that is not there");
        assert_eq!(merges.changed_ids(), [4, 5, 9, 22, 31].into());
    }

    #[test]
    fn a_signed_entry_decides_which_label_is_kept() {
        let (merges, mut part) = merge(Mode::Apply, BOTH_SIGNED, &groups());
        assert_eq!(merges, LabelMerges([(9, 4), (5, 22), (31, 22)].into()));
        assert_eq!(part.count(DefectOutcome::Covered), 2);
        assert_eq!(part.conclude(), Ok(()));
    }

    /// The group of 4 gained label 40, the group of 5 lost its lowest label
    /// and the one of 50 has no label left.
    #[test]
    fn a_group_that_changed_since_the_sign_off_is_a_problem() {
        let rows = [
            grouped(4, 4, 2),
            grouped(5, 5, 3),
            grouped(9, 4, 7),
            grouped(22, 22, 1),
            grouped(31, 22, 3),
            grouped(40, 4, 7),
        ];
        let entries =
            format!("{BOTH_SIGNED}[[label_duplicate]]\nexpect_ids = [50, 51]\nkeep = 50\n");
        let (merges, part) = merge(Mode::DryRun, &entries, &rows);
        let record = |outcome, subject: &str, found: Option<&str>, proposed: Option<&str>| {
            (
                outcome,
                subject.to_owned(),
                found.map(ToOwned::to_owned),
                proposed.map(ToOwned::to_owned),
            )
        };
        assert_eq!(
            records(&part),
            [
                record(
                    DefectOutcome::Changed,
                    "label group 4",
                    Some("[4, 9, 40]"),
                    Some("9")
                ),
                record(DefectOutcome::Stale, "label group 5", Some("[5]"), None),
                record(
                    DefectOutcome::Uncovered,
                    "label group 22",
                    Some("[22, 31]"),
                    Some("31")
                ),
                record(DefectOutcome::Stale, "label group 50", None, None),
            ]
        );
        assert_eq!(merges, LabelMerges([(4, 9), (40, 9), (22, 31)].into()));
        assert_eq!(DuplicateNames.found(&rows, &Subject::Post(id(4))), None);
    }

    /// Up to 12 labels in up to 4 groups, each group named by its lowest id.
    fn any_groups() -> impl Strategy<Value = Vec<GroupedLabel>> {
        proptest::collection::vec((0usize..4, 0usize..4), 0..12).prop_map(|labels| {
            let mut lowest = BTreeMap::new();
            (1u32..)
                .zip(labels)
                .map(|(number, (group, posts))| {
                    grouped(number, *lowest.entry(group).or_insert(number), posts)
                })
                .collect()
        })
    }

    proptest! {
        /// Whatever an admin save accepts unchanged, the import accepts
        /// without an exemption; and whatever the import accepts, a save
        /// accepts too, but for the length of an exempted name.
        #[test]
        fn the_import_keeps_the_rules_of_a_label_save(
            name in "[ a-zőű]{0,70}",
            color in prop_oneof!["#[0-9a-fA-F]{6}", "[# 0-9a-g]{0,8}"],
        ) {
            let saved = LabelInput::check(&name, &color);
            match label(&name, &color).check() {
                Ok(None) => prop_assert!(saved.is_ok()),
                Ok(Some(_)) => prop_assert_eq!(
                    saved,
                    Err(FieldError::new("name", FieldRule::TooLong { max: 64 }))
                ),
                Err(refused) => prop_assert!(
                    saved.is_err() || (refused.field == "color" && color.trim() != color),
                    "{:?}", refused
                ),
            }
        }

        /// D8's default leaves one label per group, the one no other label
        /// of the group beats, and maps every other label of it there.
        #[test]
        fn the_default_merges_every_group_into_its_best_label(rows in any_groups()) {
            let (merges, part) = merge(Mode::DryRun, "", &rows);
            let mut kept = BTreeMap::new();
            for label in &rows {
                let target = merges.label_for(label.id.get().into());
                prop_assert_eq!(merges.label_for(target), target, "one step leads to a kept label");
                prop_assert_eq!(*kept.entry(label.group).or_insert(target), target);
                let best = rows
                    .iter()
                    .find(|row| i64::from(row.id.get()) == target)
                    .expect("a label of the source");
                prop_assert_eq!(best.group, label.group);
                prop_assert!(
                    best.posts > label.posts || (best.posts == label.posts && best.id <= label.id)
                );
            }
            let in_groups: BTreeSet<i64> = rows
                .iter()
                .filter(|label| rows.iter().filter(|row| row.group == label.group).count() > 1)
                .map(|label| label.id.get().into())
                .collect();
            prop_assert_eq!(merges.changed_ids(), in_groups);
            // The sign-off sheet opens the page of every label it lists.
            for record in part.records() {
                let pages: Vec<_> = record.rows.iter().copied().map(PublicPath::Label).collect();
                prop_assert_eq!(&record.paths, &pages);
            }
            prop_assert_eq!(part.uncovered(), part.records().len());
        }

        /// The counts do not depend on the order of the links, and every link
        /// to a label of the source counts once.
        #[test]
        fn every_link_of_a_label_counts_once(
            links in proptest::collection::vec((1i64..8, 1i64..50), 0..40),
        ) {
            let links: Vec<LegacyPostLabel> = links
                .into_iter()
                .map(|(label_id, post_id)| LegacyPostLabel { label_id, post_id })
                .collect();
            let groups: Vec<_> = (1..6).map(|number| (id(number), id(1))).collect();
            let labels = grouped_labels(&groups, &links);
            let reversed: Vec<_> = links.iter().rev().copied().collect();
            prop_assert_eq!(&labels, &grouped_labels(&groups, &reversed));
            prop_assert_eq!(
                labels.iter().map(|label| label.posts).sum::<usize>(),
                links.iter().filter(|link| link.label_id < 6).count()
            );
        }
    }

    #[test]
    fn v4_expects_the_label_as_stored_with_the_runs_instants() {
        let at = "2026-10-23T17:01:02Z".parse().expect("an instant");
        assert_eq!(
            row_by_column(
                &LABEL_DIGESTS,
                label(" Hírek ", "#A0b1C2").expected_cells(at)
            ),
            [
                ("id", DigestValue::Integer(7).into()),
                ("name", DigestValue::text(" Hírek ").into()),
                ("color", DigestValue::text("#A0b1C2").into()),
                ("created_at", ExpectedCell::snapshot_at(at)),
                ("updated_at", ExpectedCell::snapshot_at(at)),
            ]
        );
    }

    proptest! {
        // Any stored text is expected byte for byte, and a link's cells are
        // its two ids, each in its own column.
        #[test]
        fn v4_expects_every_text_and_every_id_of_a_link_verbatim(
            name in any::<String>(),
            color in any::<String>(),
            post_id in any::<i64>(),
            label_id in any::<i64>(),
        ) {
            let row = row_by_column(
                &LABEL_DIGESTS,
                label(&name, &color).expected_cells(DateTime::default()),
            );
            prop_assert_eq!(&row[1].1, &DigestValue::Text(name).into());
            prop_assert_eq!(&row[2].1, &DigestValue::Text(color).into());
            prop_assert_eq!(
                row_by_column(&POST_LABEL_DIGESTS, link(post_id, label_id).expected_cells()),
                [
                    ("post_id", DigestValue::Integer(post_id).into()),
                    ("label_id", DigestValue::Integer(label_id).into()),
                ]
            );
        }
    }
}
