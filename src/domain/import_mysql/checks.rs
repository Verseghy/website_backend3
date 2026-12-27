//! The result of every check of a run in one place (docs/design/data-migration.md
//! §10, §11.3): the Summary part's list of V1 to V12 and V15.
//!
//! Every check keeps its details where they belong: V1 to V4, V7 and V11 with
//! their table, V5 and V6 with the body checks of their table, V7 of the
//! bodies' files with the files, V9 with the menu, V10 with the accounts, V15
//! with the columns that name a file. This module only sums them up, so that a
//! reader of the report, and the comparison of two reports, see one answer per
//! check.
//!
//! **A check that did not run never looks like one that passed.** So a result
//! passes only when each place that the check has to look at says so
//! (`Check::places` names them from closed lists, not from what the run
//! happened to report): a run that stopped after the third table has not
//! passed V1, and neither has one whose step forgot to hand over its times
//! passed V11. A result that is not a pass names those places. V5 also does not
//! pass while it could judge a body only in part, and says that in other words,
//! because such a run did not stop (`Check::judged_in_part`). And the checks
//! that this task does not run at all say so with the reason
//! ([`Check::not_run_here`]).
//!
//! **A row that a dry run left out keeps no check from passing.** It is a
//! problem of its own, which fails the run (ADR 0047), and the checks of its
//! table are about the rows that the target holds: V1 and V2 expect it to be
//! missing, V4 reads what is there, and so do V5 and V6. The report lists a row
//! that V5 did not see (`BodyChecksPart::not_stored`).

use super::{
    body_checks::BodyChecksPart,
    inline_images::v7_of_all,
    invariants::InvariantsPart,
    media_addresses::MediaAddressesPart,
    report::ReportParts,
    tables::{CheckOutcome, TableReport},
    target::IMPORT_TARGET_TABLES,
};
use crate::domain::{owned_files::FILE_OWNERS, rich_text::integrity::ContentEntity};

/// The tables of [`IMPORT_TARGET_TABLES`] that no table step writes: the
/// writer fills them beside every table.
const HISTORY_TABLES: [&str; 2] = ["revisions", "activity_log"];

/// The join tables, which have no ids of their own (data-migration.md §5.1),
/// and so neither V2 nor V3.
const JOIN_TABLES: [&str; 4] = [
    "user_roles",
    "user_permissions",
    "post_labels",
    "canteen_day_dishes",
];

/// The tables with a time in the legacy data, whose stored times V11 compares
/// with the source (data-migration.md §10). The other entity tables have only
/// `snapshot_at`, which V4 compares.
pub const TIMED_TABLES: [&str; 7] = [
    "users",
    "posts",
    "dishes",
    "canteen_days",
    "events",
    "pages",
    "menu_items",
];

/// What V3 and V10 look at beside the tables that the import writes: `roles`,
/// whose sequence V3 checks, belongs to the accounts step.
const ROLES: &str = "roles";

/// The place of V7 that is no table: the files of the bodies' inline images.
const INLINE_IMAGES: &str = "inline images";

/// The bodies that V5 judges only in part, in a dry run.
const OPEN_REMOVALS: &str = "the bodies with N7 removals that no entry accepts";

/// One check of data-migration.md §10 that belongs to a run or to two runs.
/// V13 and V14 look at the committed import and at the public API, and have
/// reports of their own.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Check {
    /// Row counts.
    V1,
    /// Id preservation.
    V2,
    /// Sequences.
    V3,
    /// Column digests.
    V4,
    /// Body checks.
    V5,
    /// Legacy markup gone.
    V6,
    /// Files exist.
    V7,
    /// Constraints and invariants.
    V8,
    /// Menu order.
    V9,
    /// Accounts.
    V10,
    /// Times.
    V11,
    /// Determinism.
    V12,
    /// Media addresses.
    V15,
}

impl Check {
    /// Every check, in the order of the table of §10.
    pub const ALL: [Self; 13] = [
        Self::V1,
        Self::V2,
        Self::V3,
        Self::V4,
        Self::V5,
        Self::V6,
        Self::V7,
        Self::V8,
        Self::V9,
        Self::V10,
        Self::V11,
        Self::V12,
        Self::V15,
    ];

    /// The check's id, `V1` to `V12` and `V15`.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::V1 => "V1",
            Self::V2 => "V2",
            Self::V3 => "V3",
            Self::V4 => "V4",
            Self::V5 => "V5",
            Self::V6 => "V6",
            Self::V7 => "V7",
            Self::V8 => "V8",
            Self::V9 => "V9",
            Self::V10 => "V10",
            Self::V11 => "V11",
            Self::V12 => "V12",
            Self::V15 => "V15",
        }
    }

    /// The check's name in the table of §10.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::V1 => "Row counts",
            Self::V2 => "Id preservation",
            Self::V3 => "Sequences",
            Self::V4 => "Column digests",
            Self::V5 => "Body checks",
            Self::V6 => "Legacy markup gone",
            Self::V7 => "Files exist",
            Self::V8 => "Constraints and invariants",
            Self::V9 => "Menu order",
            Self::V10 => "Accounts",
            Self::V11 => "Times",
            Self::V12 => "Determinism",
            Self::V15 => "Media addresses",
        }
    }

    /// Why no run of the import has a result of its own for the check, or
    /// `None` for one that every completed run has passed.
    #[must_use]
    pub const fn not_run_here(self) -> Option<&'static str> {
        match self {
            Self::V12 => Some("checked by compare_import_reports, over the reports of two runs"),
            Self::V1
            | Self::V2
            | Self::V3
            | Self::V4
            | Self::V5
            | Self::V6
            | Self::V7
            | Self::V8
            | Self::V9
            | Self::V10
            | Self::V11
            | Self::V15 => None,
        }
    }

    /// Every place that the check has to look at, with its outcome in `parts`.
    /// A place that the run did not reach has not run.
    fn places(self, parts: &ReportParts) -> Vec<(&'static str, CheckOutcome)> {
        let of_tables = |tables: Vec<&'static str>, outcome: fn(&TableReport) -> CheckOutcome| {
            tables
                .into_iter()
                .map(|table| {
                    let found = report_of(parts, table).map(outcome);
                    (table, found.unwrap_or_default())
                })
                .collect::<Vec<_>>()
        };
        let all = written_tables().collect::<Vec<_>>();
        let entities: Vec<_> = written_tables()
            .filter(|table| !JOIN_TABLES.contains(table))
            .collect();
        match self {
            Self::V1 => of_tables(all, |table| table.checks.v1),
            Self::V2 => of_tables(entities, |table| table.checks.v2),
            Self::V3 => {
                let mut places = of_tables(entities, |table| table.checks.v3);
                let roles = parts.accounts.as_ref();
                places.push((
                    ROLES,
                    roles.map_or(CheckOutcome::NotRun, |part| part.roles_sequence.v3),
                ));
                places
            }
            Self::V4 => of_tables(all, |table| table.digests.outcome()),
            Self::V5 => of_bodies(parts, BodyChecksPart::v5),
            Self::V6 => of_bodies(parts, BodyChecksPart::v6),
            Self::V7 => {
                let owners = written_tables()
                    .filter(|table| FILE_OWNERS.iter().any(|owner| owner.entity == *table))
                    .collect();
                let mut places = of_tables(owners, |table| {
                    table
                        .files
                        .as_ref()
                        .map_or(CheckOutcome::NotRun, |files| files.outcome)
                });
                places.push((INLINE_IMAGES, v7_of_all(&parts.inline_images)));
                places
            }
            Self::V8 => vec![(
                "the invariants",
                parts
                    .invariants
                    .as_ref()
                    .map_or(CheckOutcome::NotRun, InvariantsPart::outcome),
            )],
            Self::V9 => vec![(
                "menu_items",
                parts
                    .menu
                    .as_ref()
                    .map_or(CheckOutcome::NotRun, |part| part.v9),
            )],
            Self::V10 => vec![(
                "the accounts",
                parts
                    .accounts
                    .as_ref()
                    .map_or(CheckOutcome::NotRun, |part| part.v10),
            )],
            Self::V11 => of_tables(TIMED_TABLES.to_vec(), |table| {
                table.times.unwrap_or_default()
            }),
            Self::V12 => Vec::new(),
            Self::V15 => vec![(
                "the media addresses",
                parts
                    .media_addresses
                    .as_ref()
                    .map_or(CheckOutcome::NotRun, MediaAddressesPart::outcome),
            )],
        }
    }

    /// What the check looked at but could judge only in part, if anything, so
    /// that it has not passed, although the run did not stop before it.
    fn judged_in_part(self, parts: &ReportParts) -> Option<&'static str> {
        let has_open_removals = || {
            parts
                .body_checks
                .iter()
                .any(|part| !part.not_judged.is_empty())
        };
        (self == Self::V5 && has_open_removals()).then_some(OPEN_REMOVALS)
    }
}

/// The outcome of a check of the stored bodies for each table that has any.
fn of_bodies(
    parts: &ReportParts,
    outcome: fn(&BodyChecksPart) -> CheckOutcome,
) -> Vec<(&'static str, CheckOutcome)> {
    ContentEntity::ALL
        .into_iter()
        .map(|table| {
            let part = parts.body_checks.iter().find(|part| part.table == table);
            (table.as_str(), part.map(outcome).unwrap_or_default())
        })
        .collect()
}

/// The tables that the table steps write.
fn written_tables() -> impl Iterator<Item = &'static str> {
    IMPORT_TARGET_TABLES
        .into_iter()
        .filter(|table| !HISTORY_TABLES.contains(table))
}

/// What the run reported of `table`.
fn report_of<'p>(parts: &'p ReportParts, table: &str) -> Option<&'p TableReport> {
    parts.tables.iter().find(|report| report.table == table)
}

/// The result of one check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    /// The check.
    pub check: Check,
    /// Whether it passed, failed or did not run.
    pub outcome: CheckOutcome,
    /// For a check that did not pass, the places where it failed or did not
    /// run, what it judged only in part, or why this task does not run it;
    /// fixed words only.
    pub detail: Option<String>,
}

/// The result of every check, V1 to V12 and V15.
///
/// - `parts`: what the run found, which holds each check's details.
#[must_use]
pub fn results(parts: &ReportParts) -> Vec<CheckResult> {
    Check::ALL
        .into_iter()
        .map(|check| {
            let (outcome, detail) = match check.not_run_here() {
                Some(reason) => (CheckOutcome::NotRun, Some(reason.to_owned())),
                None => sum_up(&check.places(parts), check.judged_in_part(parts)),
            };
            CheckResult {
                check,
                outcome,
                detail,
            }
        })
        .collect()
}

/// The outcome of a check over all its `places`: failed when it failed in
/// one, not run when it did not run in one (or has none) or left something
/// judged only in part, and passed otherwise; with the places that say so.
///
/// - `places`: every place of the check, with its outcome.
/// - `in_part`: what the check judged only in part.
fn sum_up(
    places: &[(&'static str, CheckOutcome)],
    in_part: Option<&'static str>,
) -> (CheckOutcome, Option<String>) {
    let of = |wanted: CheckOutcome| -> Vec<&str> {
        places
            .iter()
            .filter(|(_, outcome)| *outcome == wanted)
            .map(|(place, _)| *place)
            .collect()
    };
    let failed = of(CheckOutcome::Failed);
    if !failed.is_empty() {
        return (CheckOutcome::Failed, Some(failed.join(", ")));
    }
    let mut open = Vec::new();
    let not_run = of(CheckOutcome::NotRun);
    if !not_run.is_empty() || places.is_empty() {
        open.push(format!(
            "the run stopped before it had checked: {}",
            not_run.join(", ")
        ));
    }
    open.extend(in_part.map(|what| format!("judged only in part: {what}")));
    if open.is_empty() {
        (CheckOutcome::Passed, None)
    } else {
        (CheckOutcome::NotRun, Some(open.join("; ")))
    }
}

/// What the tests of the report and of the comparison share.
#[cfg(test)]
pub(super) mod testing {
    use super::{FILE_OWNERS, JOIN_TABLES, ReportParts, TIMED_TABLES, TableReport, written_tables};
    use crate::domain::{
        import_mysql::{
            accounts::{self, AccountCounts, per_role, verify_accounts},
            body_checks::BodyChecksPart,
            digests::{ColumnDigest, ColumnSource},
            files::TableFiles,
            inline_images::InlineImagesPart,
            invariants, media_addresses,
            menu_items::MenuPart,
            resolutions::FileDigest,
            shapes,
            source_tables::SOURCE_TABLES,
            tables::{CheckOutcome, JoinDrops, TableChecks, TableKind},
        },
        rich_text::integrity::ContentEntity,
    };

    /// The parts of a run without a row in which every check passed.
    pub(crate) fn passed_parts() -> ReportParts {
        let digest = FileDigest([7; 32]);
        let tables = written_tables()
            .map(|table| {
                let is_join = JOIN_TABLES.contains(&table);
                let mut report = TableReport::new(table, SOURCE_TABLES[0], 0);
                report.checks = TableChecks {
                    v1: CheckOutcome::Passed,
                    v2: CheckOutcome::Passed,
                    v3: CheckOutcome::Passed,
                };
                if is_join {
                    // As the writer leaves them.
                    report.kind = TableKind::Join(JoinDrops::default());
                    report.checks.v2 = CheckOutcome::NotRun;
                    report.checks.v3 = CheckOutcome::NotRun;
                }
                report.digests.columns = vec![ColumnDigest {
                    column: "id",
                    source: ColumnSource::Source,
                    rows: 0,
                    generated: 0,
                    run_value: None,
                    expected: digest,
                    found: digest,
                    differing: Vec::new(),
                    differing_rows: 0,
                }];
                report.files = FILE_OWNERS
                    .iter()
                    .any(|owner| owner.entity == table)
                    .then(|| TableFiles {
                        outcome: CheckOutcome::Passed,
                        checked: 0,
                        missing: Vec::new(),
                    });
                report.times = TIMED_TABLES
                    .contains(&table)
                    .then_some(CheckOutcome::Passed);
                report
            })
            .collect();
        let source = accounts::testing::no_accounts();
        let checked = source.check().expect("no rule is broken");
        let target = AccountCounts {
            users: 0,
            other_hashes: 0,
            roles: per_role([]),
            grants: 0,
        };
        let (mut accounts, verified) = verify_accounts(&source, &checked, &[], target);
        verified.expect("V10");
        accounts.roles_sequence.v3 = CheckOutcome::Passed;
        ReportParts {
            tables,
            accounts: Some(accounts),
            menu: Some(MenuPart {
                unpositioned: Vec::new(),
                cleared_page_ids: Vec::new(),
                null_instants: 0,
                v9: CheckOutcome::Passed,
            }),
            inline_images: ContentEntity::ALL
                .map(|table| InlineImagesPart {
                    table,
                    files: Vec::new(),
                    v7: CheckOutcome::Passed,
                })
                .to_vec(),
            body_checks: ContentEntity::ALL.map(BodyChecksPart::new).to_vec(),
            shapes: Some(shapes::testing::part(&[])),
            invariants: Some(invariants::testing::part(None)),
            media_addresses: Some(media_addresses::testing::part(None)),
            ..ReportParts::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use proptest::prelude::*;

    use super::{testing::passed_parts, *};
    use crate::domain::{
        content_normalize::Refusal,
        import_mysql::{
            invariants::{self, Invariant},
            media_addresses::{self, AddressColumn},
            tables::{RowRefusal, TargetRule},
            values::RowKey,
        },
        rich_text::{integrity::ContentEntity, serve::ReadRefusal},
    };

    /// The document whose section 10 lists the checks.
    const DOCUMENT: &str = include_str!("../../../docs/design/data-migration.md");

    /// The result of `check` in `parts`.
    fn result(parts: &ReportParts, check: Check) -> (CheckOutcome, Option<String>) {
        let found = results(parts)
            .into_iter()
            .find(|result| result.check == check)
            .expect("every check has a result");
        (found.outcome, found.detail)
    }

    /// The report of `table` in `parts`, to change it.
    fn table<'p>(parts: &'p mut ReportParts, table: &str) -> &'p mut TableReport {
        parts
            .tables
            .iter_mut()
            .find(|report| report.table == table)
            .expect("a written table")
    }

    /// The checks are the rows of the table of §10, in its order and with its
    /// names, but for the two that look at the committed import.
    #[test]
    fn the_checks_are_those_of_section_10() {
        let documented: Vec<(&str, &str)> = DOCUMENT
            .lines()
            .filter_map(|line| line.strip_prefix("| V"))
            .map(|row| {
                let mut cells = row.split('|').map(str::trim);
                (
                    cells.next().expect("a number"),
                    cells.next().expect("a name"),
                )
            })
            .filter(|(number, _)| !matches!(*number, "13" | "14"))
            .collect();
        let checks: Vec<(&str, &str)> = Check::ALL
            .into_iter()
            .map(|check| (&check.id()[1..], check.title()))
            .collect();
        assert_eq!(checks, documented);
    }

    #[test]
    fn a_run_that_passed_everything_says_so_and_names_what_it_did_not_run() {
        for found in results(&passed_parts()) {
            let expected = match found.check {
                Check::V12 => (
                    CheckOutcome::NotRun,
                    Some("checked by compare_import_reports, over the reports of two runs"),
                ),
                _ => (CheckOutcome::Passed, None),
            };
            assert_eq!(
                (found.outcome, found.detail.as_deref()),
                expected,
                "{:?}",
                found.check
            );
        }
    }

    /// A run that found nothing has passed nothing.
    #[test]
    fn a_run_that_stopped_at_once_has_no_passed_check() {
        for found in results(&ReportParts::default()) {
            assert_eq!(found.outcome, CheckOutcome::NotRun, "{:?}", found.check);
            assert!(found.detail.is_some(), "{:?}", found.check);
        }
    }

    /// A change of the parts of a passed run, a check, and the outcome and the
    /// detail that the check then has.
    type Case = (fn(&mut ReportParts), Check, CheckOutcome, &'static str);

    /// Holds every case to its outcome and its detail.
    fn assert_results(cases: &[Case]) {
        for (change, check, outcome, detail) in cases {
            let mut parts = passed_parts();
            change(&mut parts);
            assert_eq!(
                result(&parts, *check),
                (*outcome, Some((*detail).to_owned())),
                "{check:?}"
            );
        }
    }

    /// One table is enough to keep a check from passing, whether it is
    /// missing, was stopped before the check, or failed it.
    #[test]
    fn each_table_of_a_check_counts() {
        assert_results(&[
            (
                |parts| table(parts, "post_labels").checks.v1 = CheckOutcome::Failed,
                Check::V1,
                CheckOutcome::Failed,
                "post_labels",
            ),
            (
                |parts| table(parts, "pages").checks.v2 = CheckOutcome::NotRun,
                Check::V2,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: pages",
            ),
            (
                |parts| table(parts, "events").digests.columns.clear(),
                Check::V4,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: events",
            ),
            (
                |parts| table(parts, "events").digests.columns[0].differing_rows = 1,
                Check::V4,
                CheckOutcome::Failed,
                "events",
            ),
            (
                // The step forgot the check, which a table alone does not say.
                |parts| table(parts, "authors").files = None,
                Check::V7,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: authors",
            ),
            (
                // As for V7: a step without its times.
                |parts| table(parts, "users").times = None,
                Check::V11,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: users",
            ),
            (
                // A failure is not hidden by what did not run after it.
                |parts| {
                    table(parts, "dishes").times = Some(CheckOutcome::Failed);
                    parts.tables.truncate(8);
                },
                Check::V11,
                CheckOutcome::Failed,
                "dishes",
            ),
        ]);
    }

    /// V5 and V6 have a part of the report of their own for each table with
    /// bodies.
    #[test]
    fn each_table_with_bodies_counts() {
        assert_results(&[
            (
                |parts| {
                    parts.body_checks.pop();
                },
                Check::V5,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: pages",
            ),
            (
                |parts| parts.body_checks.clear(),
                Check::V6,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: posts, pages",
            ),
            (
                |parts| parts.body_checks[0].add_mismatch(5),
                Check::V5,
                CheckOutcome::Failed,
                "posts",
            ),
            (
                |parts| parts.body_checks[1].legacy[3].found = 1,
                Check::V6,
                CheckOutcome::Failed,
                "pages",
            ),
            (
                // A body that a dry run judged only in part has not passed,
                // and that run did not stop.
                |parts| parts.body_checks[0].not_judged.push(5),
                Check::V5,
                CheckOutcome::NotRun,
                "judged only in part: the bodies with N7 removals that no entry accepts",
            ),
            (
                // This one did, after the posts.
                |parts| {
                    parts.body_checks[0].not_judged.push(5);
                    parts.body_checks.pop();
                },
                Check::V5,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: pages; judged only in part: the bodies \
                 with N7 removals that no entry accepts",
            ),
            (
                // A failure is not hidden by what was not judged.
                |parts| {
                    parts.body_checks[0].not_judged.push(5);
                    parts.body_checks[1].add_mismatch(6);
                },
                Check::V5,
                CheckOutcome::Failed,
                "pages",
            ),
        ]);
        // The two checks do not answer for each other.
        let mut parts = passed_parts();
        parts.body_checks[0].add_mismatch(5);
        assert_eq!(result(&parts, Check::V6), (CheckOutcome::Passed, None));
        let mut parts = passed_parts();
        parts.body_checks[0].not_judged.push(5);
        assert_eq!(result(&parts, Check::V6), (CheckOutcome::Passed, None));
    }

    /// A body that the normaliser refused is not in the target, as V1 and V4
    /// have it for every row that a dry run left out: its own problem fails the
    /// run, and V5 and V6 pass over the bodies that are there.
    #[test]
    fn a_row_that_a_dry_run_left_out_keeps_no_check_from_passing() {
        let mut parts = passed_parts();
        table(&mut parts, "posts").refused.push(RowRefusal {
            table: "posts",
            key: RowKey::id(5),
            rule: TargetRule::Body(Refusal {
                reason: ReadRefusal::ContentTooLarge,
                detail: "over the limit".to_owned(),
            }),
        });
        parts.body_checks[0].not_stored.push(5);
        for check in [Check::V1, Check::V4, Check::V5, Check::V6] {
            assert_eq!(result(&parts, check), (CheckOutcome::Passed, None));
        }
        assert!(parts.conclude().is_err());
    }

    /// So is one of the places that are no table: the sequence of the roles,
    /// the inline images, the invariants, the menu, the accounts and the media
    /// addresses.
    #[test]
    fn each_other_place_of_a_check_counts() {
        assert_results(&[
            (
                |parts| {
                    parts.accounts.as_mut().expect("accounts").roles_sequence.v3 =
                        CheckOutcome::Failed;
                },
                Check::V3,
                CheckOutcome::Failed,
                "roles",
            ),
            (
                |parts| parts.accounts = None,
                Check::V3,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: roles",
            ),
            (
                |parts| {
                    parts.inline_images.pop();
                },
                Check::V7,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: inline images",
            ),
            (
                |parts| {
                    parts.invariants = Some(invariants::testing::part(Some((
                        Invariant::MenuDepth,
                        &[9],
                    ))));
                },
                Check::V8,
                CheckOutcome::Failed,
                "the invariants",
            ),
            (
                |parts| parts.invariants = None,
                Check::V8,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: the invariants",
            ),
            (
                |parts| parts.menu.as_mut().expect("the menu").v9 = CheckOutcome::Failed,
                Check::V9,
                CheckOutcome::Failed,
                "menu_items",
            ),
            (
                |parts| parts.accounts.as_mut().expect("accounts").v10 = CheckOutcome::Failed,
                Check::V10,
                CheckOutcome::Failed,
                "the accounts",
            ),
            (
                |parts| {
                    parts.media_addresses = Some(media_addresses::testing::part(Some((
                        AddressColumn::PostImages,
                        &[9],
                    ))));
                },
                Check::V15,
                CheckOutcome::Failed,
                "the media addresses",
            ),
            (
                |parts| parts.media_addresses = None,
                Check::V15,
                CheckOutcome::NotRun,
                "the run stopped before it had checked: the media addresses",
            ),
        ]);
    }

    /// The tables of the checks are written tables, and those with bodies have
    /// their inline images beside them.
    #[test]
    fn the_places_are_tables_that_the_import_writes() {
        let written: BTreeSet<&str> = written_tables().collect();
        assert_eq!(written.len(), IMPORT_TARGET_TABLES.len() - 2);
        for table in JOIN_TABLES.into_iter().chain(TIMED_TABLES) {
            assert!(written.contains(table), "{table}");
        }
        for owner in FILE_OWNERS {
            assert!(written.contains(owner.entity), "{}", owner.entity);
        }
        for entity in ContentEntity::ALL {
            assert!(written.contains(entity.as_str()), "{}", entity.as_str());
        }
    }

    proptest! {
        /// Whatever tables a run got to, a check passes only when none of its
        /// places is missing or has another outcome.
        #[test]
        fn a_check_passes_only_over_all_its_places(
            kept in proptest::collection::vec(any::<bool>(), 14),
            failed in proptest::option::of(0_usize..14),
        ) {
            let mut parts = passed_parts();
            prop_assert_eq!(parts.tables.len(), kept.len());
            if let Some(failed) = failed {
                parts.tables[failed].checks.v1 = CheckOutcome::Failed;
            }
            let mut kept_flags = kept.iter();
            parts.tables.retain(|_| *kept_flags.next().expect("a flag per table"));
            let expected = if parts.tables.iter().any(|table| table.checks.v1 == CheckOutcome::Failed) {
                CheckOutcome::Failed
            } else if kept.iter().all(|kept| *kept) {
                CheckOutcome::Passed
            } else {
                CheckOutcome::NotRun
            };
            let (outcome, detail) = result(&parts, Check::V1);
            prop_assert_eq!(outcome, expected);
            prop_assert_eq!(detail.is_none(), outcome == CheckOutcome::Passed);
        }
    }
}
