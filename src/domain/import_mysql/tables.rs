//! What the import writes into a target table, decided and checked
//! (docs/design/data-migration.md §4.2, §5.1, §5.4, §10): the pure part of
//! the writer that every table step uses (`tasks::import_mysql::writer`).
//!
//! - **A row that a rule of the target refuses** ([`RowRefusal`]): a
//!   `NOT NULL`, CHECK, unique or foreign-key rule of the database, a field
//!   rule of `src/domain/` that the import keeps, or the documented form of
//!   a legacy value that the import copies ([`TargetRule`]).
//!   `apply` stops at the first; a dry run leaves the row out, lists it and
//!   fails at its end (ADR 0047 §2). A field rule's refusal is collected like
//!   a constraint's, because D49, which that ADR records, has a dry run "list
//!   every defect, refusal and constraint failure". A refusal names the
//!   table, the row's key and the rule, and never a value: PostgreSQL's own
//!   detail line quotes the whole row, which may be an account with its
//!   password hash.
//! - **A row exempted from a save-time rule** ([`ExemptedRow`]): imported as
//!   it is and listed in the report (§4.3). Each [`Exemption`] is one named
//!   flag.
//! - **The next id** of a table's identity sequence ([`next_id`], §5.1).
//! - **The activity entry** of a table ([`import_entry_details`], §5.4).
//! - **The checks V1, V2 and V3** of an entity table ([`verify_table`], §10),
//!   and V1 of a join table ([`verify_links`]), which has no id. V1 and V2
//!   of an entity table compare the target with what the source session
//!   read of its legacy table ([`SourceRows`]), minus the deltas that §10
//!   documents for the table ([`DOCUMENTED_DROPS`],
//!   [`DOCUMENTED_CREATIONS`]), never with what the table's step handed over,
//!   so a row that a step loses or invents fails them. V1 of a join table
//!   takes off only the link drops that §10 documents for it
//!   ([`DOCUMENTED_LINK_DROPS`]), so an undocumented one fails it too, by
//!   its defect's name.
//! - **V3 alone** ([`verify_sequence`]), for the identity sequence of
//!   `roles`, whose rows the import does not write (§6.13).
//! - **The table's part of the run report** ([`TableReport`], §11.3), with V4
//!   for every table ([`super::digests`]), V7 for a table whose rows name
//!   files ([`super::files`]), and V11 for a table whose step compares its
//!   stored times with the source ([`super::times`]).

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    num::NonZeroU32,
};

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};

use super::{
    defects::DefectId,
    digests::TableDigests,
    files::TableFiles,
    options::format_instant,
    resolutions::{AuthorChoice, FileDigest, GENERIC_AUTHOR},
    source_tables::SourceTable,
    values::RowKey,
};
use crate::domain::{
    content_normalize::Refusal,
    input::{FieldError, char_count, trim},
    posts::CONTENT_FIELD,
};

/// How many ids a failed check names; the rest are counted.
const SHOWN_IDS: usize = 10;

/// A rule of the target that refuses a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TargetRule {
    /// A `NOT NULL` column that the row has no value for.
    NotNull {
        /// The column.
        column: String,
    },
    /// A CHECK constraint.
    Check {
        /// The constraint's name.
        constraint: String,
    },
    /// A primary key, unique constraint or unique index.
    Unique {
        /// The constraint's or index's name.
        constraint: String,
    },
    /// A foreign key.
    ForeignKey {
        /// The constraint's name.
        constraint: String,
    },
    /// A field rule of `src/domain/`, which every admin save meets and no
    /// constraint repeats (data-migration.md §4.3: the importer calls the
    /// domain validators on every row).
    Field(FieldError),
    /// The form that data-migration.md §6 documents for a legacy value that
    /// is copied verbatim, which no admin save writes and no constraint
    /// checks, such as a legacy preview token (§6.1). A value of another form
    /// is no value the rules were written for, so the row is refused like
    /// one that a field rule refuses, and the message names the form, never
    /// the value.
    LegacyForm {
        /// The target column.
        column: &'static str,
        /// The documented form, as the end of a sentence that starts with
        /// "is not": `80 ASCII letters and digits`.
        form: &'static str,
    },
    /// A unique rule of the target that the step checks over all legacy rows
    /// before one is written, such as a page's slug (§6.10): the database
    /// names only the index and only the second row, and this refusal names
    /// the other rows, so that the editors know which ones to change. Every
    /// row of the group is refused, because the import cannot tell which of
    /// them should keep the value. The message never holds the value.
    Shared {
        /// The target column.
        column: &'static str,
        /// The other rows with the same value, by id.
        with: Vec<NonZeroU32>,
    },
    /// The normaliser and the sanitiser refuse a legacy body
    /// (`domain::content_normalize::renormalise`): it is over their size or
    /// depth limit, it breaks an invariant of the sanitiser, such as the
    /// bound of the attribute scan (editor.md §14, R27), or it is not at a
    /// fixed point after the last pass (data-migration.md §7.4, D140). Only
    /// their output may be stored (ADR 0013 §5), so the row has no body to
    /// write.
    Body(Refusal),
    /// The author that D2 chose for a published post is not imported
    /// (`super::published_posts`, data-migration.md §8.1). The foreign key is
    /// not enough: it names neither the entry nor what to write into it, and
    /// it would take the id of a generic author that this run adds, whom the
    /// source does not have.
    SetAuthor {
        /// The `set_author` of the post's entry, or the default.
        choice: AuthorChoice,
        /// Whether the source has the author and a rule refuses its row, which
        /// a dry run leaves out; `false` for an id that the source does not
        /// have.
        left_out: bool,
    },
    /// A CHECK that takes no row with a defect that is still open: a
    /// published post without an index image, for which D3 has no default. A
    /// dry run leaves the row out with this rule, before the database refuses
    /// it, so that the run counts one problem and not two: the defect's
    /// record says what to do ([`Self::is_open_defect`]).
    OpenDefect {
        /// The defect.
        defect: DefectId,
        /// The constraint that takes no such row.
        constraint: &'static str,
    },
}

impl TargetRule {
    /// The value for the `NOT NULL` target column `column`, from a legacy
    /// column that admits NULL. The database never sees such a NULL, because
    /// the entity's field cannot hold one, so the step refuses the row with
    /// the rule that the database would have named.
    ///
    /// - `column`: the target column.
    /// - `value`: the legacy value, `None` for NULL.
    ///
    /// # Errors
    ///
    /// [`Self::NotNull`] for NULL.
    pub fn not_null<T>(column: &str, value: Option<T>) -> Result<T, Self> {
        value.ok_or_else(|| Self::NotNull {
            column: column.to_owned(),
        })
    }

    /// The rule behind PostgreSQL's refusal of a row, or `None` for an error
    /// that is not one of the four constraint refusals of data-migration.md
    /// §4.2.
    ///
    /// - `sqlstate`: the error's SQLSTATE.
    /// - `constraint`: the constraint name that the server reports, if any.
    /// - `column`: the column name that the server reports, if any; it does
    ///   so for a `NOT NULL` violation, which names no constraint.
    #[must_use]
    pub fn from_sqlstate(
        sqlstate: &str,
        constraint: Option<&str>,
        column: Option<&str>,
    ) -> Option<Self> {
        let name = |name: Option<&str>| name.unwrap_or("(not named by the server)").to_owned();
        match sqlstate {
            "23502" => Some(Self::NotNull {
                column: name(column),
            }),
            "23503" => Some(Self::ForeignKey {
                constraint: name(constraint),
            }),
            "23505" => Some(Self::Unique {
                constraint: name(constraint),
            }),
            "23514" => Some(Self::Check {
                constraint: name(constraint),
            }),
            _ => None,
        }
    }

    /// Whether the row was left out only because of a defect that the
    /// report's Defects part has as a problem ([`Self::OpenDefect`]), so that
    /// the refusal is no further one.
    #[must_use]
    pub const fn is_open_defect(&self) -> bool {
        matches!(self, Self::OpenDefect { .. })
    }
}

impl fmt::Display for TargetRule {
    /// `CHECK labels_color_format`, `NOT NULL name`, `field rule: name is
    /// required, ...`, `legacy form rule: preview_token is not 80 ASCII
    /// letters and digits`, `unique rule: slug is also the slug of id 7`,
    /// `body rule: content cannot be normalised
    /// (content_too_deep): ...`, whose detail names limits and offsets and
    /// never quotes the body ([`Refusal::detail`]), `author rule: its
    /// post_author entry sets author 912, whom posts_authors does not have`,
    /// `CHECK posts_published_has_index_image: D3 is open (see Defects)`.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotNull { column } => write!(f, "NOT NULL {column}"),
            Self::Check { constraint } => write!(f, "CHECK {constraint}"),
            Self::Unique { constraint } => write!(f, "UNIQUE {constraint}"),
            Self::ForeignKey { constraint } => write!(f, "FOREIGN KEY {constraint}"),
            Self::Field(error) => write!(f, "field rule: {error}"),
            Self::LegacyForm { column, form } => {
                write!(f, "legacy form rule: {column} is not {form}")
            }
            Self::Shared { column, with } => {
                let ids = first_ids(with.iter());
                write!(f, "unique rule: {column} is also the {column} of id {ids}")
            }
            Self::Body(Refusal { reason, detail }) => write!(
                f,
                "body rule: {CONTENT_FIELD} cannot be normalised ({}): {detail}",
                reason.as_str()
            ),
            Self::SetAuthor { choice, left_out } => {
                f.write_str("author rule: ")?;
                match (choice, left_out) {
                    (AuthorChoice::Author(id), false) => write!(
                        f,
                        "its post_author entry sets author {id}, whom posts_authors does not have"
                    ),
                    (AuthorChoice::Author(id), true) => {
                        write!(f, "D2 gives it author {id}, whose own row is refused")
                    }
                    (AuthorChoice::Generic, true) => {
                        f.write_str("D2 gives it the generic author, whose own row is refused")
                    }
                    // The authors step adds the generic author whenever D2
                    // needs it, so only a mistake of the import comes here.
                    (AuthorChoice::Generic, false) => {
                        f.write_str("D2 gives it the generic author, whom no step added")
                    }
                }
            }
            Self::OpenDefect { defect, constraint } => {
                write!(f, "CHECK {constraint}: {defect} is open (see Defects)")
            }
        }
    }
}

/// A row that a rule of the target refuses. Its text names the table, the
/// row and the rule: `` `labels` id 5 is refused by CHECK
/// labels_color_format ``.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("`{table}` {key} is refused by {rule}")]
pub struct RowRefusal {
    /// The target table.
    pub table: &'static str,
    /// The key of the legacy row. An entity row keeps it as its id.
    pub key: RowKey,
    /// The rule.
    pub rule: TargetRule,
}

impl RowRefusal {
    /// The message with which this refusal, the first of an `apply` run,
    /// stops the import. A D2 entry that names no author is corrected in the
    /// resolution file, every other refused row in the source.
    #[must_use]
    pub fn stop_message(&self) -> String {
        if let TargetRule::SetAuthor {
            left_out: false, ..
        } = self.rule
        {
            return format!(
                "refusing to import: {self} (data-migration.md §4.2, §8.2). Set the entry's \
                 set_author to the id of an existing author, or to \"{GENERIC_AUTHOR}\", and have \
                 the editors sign it again"
            );
        }
        format!(
            "refusing to import: {self} (data-migration.md §4.2). The editors fix the row in the \
             current admin before the final dump, or the importer gets a rule or a resolution \
             entry for it (§8). Never edit the legacy database (ADR 0017 §4)"
        )
    }
}

/// A save-time rule that an imported row may break (data-migration.md §4.3).
/// Each variant is one named exemption; every row it applies to is listed in
/// the report.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exemption {
    /// The text is longer than the field's limit (§5.3: reported, never
    /// truncated).
    LengthLimit {
        /// The text's characters, once trimmed, as a save counts them.
        chars: usize,
        /// The most characters a save accepts.
        max: usize,
    },
    /// A gallery entry is no image: an upload takes images only (ADR 0015
    /// §6), but the legacy non-image entries stay and are still served
    /// (§6.1, parity POS-F02). The next save keeps them.
    ImagesOnly {
        /// The entry's place in the imported gallery, counted from 1. Its
        /// name is not shown: §11.3 shows no stored value.
        position: usize,
    },
    /// A draft without a date. Every save sets one (ADR 0018 §1.3), so the
    /// next save of the draft asks for it (parity POS-H14). A published post
    /// without one is the CHECK `posts_published_has_date`'s to refuse.
    DateRequired,
    /// A draft without an index image. A save may replace the image and
    /// never clear it, so the next save of the draft asks for one (parity
    /// POS-H13). A published post without one is a D3 defect
    /// (`super::published_posts`): `apply` stops at it, and a dry run leaves
    /// it out.
    IndexImageRequired,
    /// A canteen day with fewer than the two dishes that a save asks for
    /// (ADR 0018 §4.1): D7 imports it unchanged (data-migration.md §8.1), so
    /// its next save asks for two or three. A day with more than three
    /// dishes has no such exemption: the target has three slots, and the
    /// position CHECK refuses the fourth link.
    DishCount {
        /// How many dishes the day has: 0 or 1.
        dishes: usize,
    },
    /// A body with images that have no usable alternative text, missing or
    /// blank. The importer never invents one (data-migration.md §7.1). The
    /// next save that changes the body asks for it; one that changes only
    /// another field does not (ADR 0013 §2, as ADR 0129 amends it).
    ImageAltRequired {
        /// How many of the body's images it is, at least one.
        images: usize,
    },
}

impl Exemption {
    /// The exemption's name in `summary.json`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LengthLimit { .. } => "length_limit",
            Self::ImagesOnly { .. } => "images_only",
            Self::DateRequired => "date_required",
            Self::IndexImageRequired => "index_image_required",
            Self::DishCount { .. } => "dish_count",
            Self::ImageAltRequired { .. } => "image_alt_required",
        }
    }
}

impl fmt::Display for Exemption {
    /// `65 characters, over the limit of 64`, `entry 3 is no JPEG, PNG, GIF
    /// or WebP image`, and so on.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LengthLimit { chars, max } => {
                write!(f, "{chars} characters, over the limit of {max}")
            }
            Self::ImagesOnly { position } => {
                write!(f, "entry {position} is no JPEG, PNG, GIF or WebP image")
            }
            Self::DateRequired => f.write_str("a draft without a date; its next save sets one"),
            Self::IndexImageRequired => {
                f.write_str("a draft without an index image; its next save sets one")
            }
            Self::DishCount { dishes: 1 } => {
                f.write_str("a canteen day with 1 dish; its next save asks for 2 or 3")
            }
            Self::DishCount { dishes } => {
                write!(
                    f,
                    "a canteen day with {dishes} dishes; its next save asks for 2 or 3"
                )
            }
            Self::ImageAltRequired { images } => write!(
                f,
                "{images} image{} without alternative text; the next save that changes \
                 the body asks for it",
                if *images == 1 { "" } else { "s" }
            ),
        }
    }
}

/// An imported row that breaks a save-time rule, which a later save in the
/// admin will ask to meet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExemptedRow {
    /// The row's key.
    pub key: RowKey,
    /// The field that breaks the rule.
    pub field: &'static str,
    /// The exemption.
    pub exemption: Exemption,
}

impl ExemptedRow {
    /// The length exemption of row `id` for `text`, or `None` when the text
    /// is within the limit.
    ///
    /// - `id`: the row.
    /// - `field`: the field that holds the text.
    /// - `text`: the legacy text. It is counted once trimmed, as a save
    ///   counts it, although it is imported verbatim.
    /// - `max`: the most characters a save accepts.
    #[must_use]
    pub fn over_length(
        id: NonZeroU32,
        field: &'static str,
        text: &str,
        max: usize,
    ) -> Option<Self> {
        let chars = char_count(trim(text));
        (chars > max).then(|| Self {
            key: RowKey::id(id.get().into()),
            field,
            exemption: Exemption::LengthLimit { chars, max },
        })
    }
}

/// The ids of a table's rows that each resolution changed, by defect, for
/// the table's activity entry (data-migration.md §5.4).
pub type ResolvedIds = BTreeMap<DefectId, BTreeSet<i64>>;

/// The id that a table's identity sequence gives next after the import:
/// `greatest(max(id), AUTO_INCREMENT - 1) + 1` (data-migration.md §5.1, ADR
/// 0009), so that no id MySQL ever issued is issued again.
///
/// - `max_id`: the greatest id of the legacy table, the rows that a
///   resolution drops included; `None` for a table without rows.
/// - `auto_increment`: the legacy table's `AUTO_INCREMENT`, the next id
///   MySQL would have issued.
///
/// Returns `None` when the next id would not fit a `bigint`.
#[must_use]
pub fn next_id(max_id: Option<i64>, auto_increment: u64) -> Option<i64> {
    let after_max = max_id.unwrap_or(0).max(0).checked_add(1)?;
    Some(after_max.max(i64::try_from(auto_increment).ok()?))
}

/// What the `import` activity entry of a table records (data-migration.md
/// §5.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportEntry<'a> {
    /// The legacy table.
    pub source: SourceTable,
    /// How many rows it has.
    pub source_rows: usize,
    /// How many rows the import wrote.
    pub rows: usize,
    /// The run's `snapshot_at`.
    pub snapshot_at: DateTime<Utc>,
    /// The SHA-256 of the resolution file that the run validated.
    pub resolutions: FileDigest,
    /// The ids that each resolution changed.
    pub resolved: &'a ResolvedIds,
}

/// The `details` of a table's `import` activity entry: `source_table`,
/// `source_rows`, `rows`, `snapshot_at`, `resolutions_sha256`, and
/// `resolved`, the changed ids by defect (`{"D8": [4, 9]}`, empty when no
/// resolution changed a row). Ids and counts only, never a value of a row
/// (ADR 0011 §5).
///
/// - `entry`: what the import did with the table.
#[must_use]
pub fn import_entry_details(entry: &ImportEntry<'_>) -> Map<String, Value> {
    let resolved: Map<String, Value> = entry
        .resolved
        .iter()
        .map(|(defect, ids)| (defect.as_str().to_owned(), json!(ids)))
        .collect();
    Map::from_iter([
        ("source_table".to_owned(), json!(entry.source.name())),
        ("source_rows".to_owned(), json!(entry.source_rows)),
        ("rows".to_owned(), json!(entry.rows)),
        (
            "snapshot_at".to_owned(),
            json!(format_instant(entry.snapshot_at)),
        ),
        (
            "resolutions_sha256".to_owned(),
            json!(entry.resolutions.to_string()),
        ),
        ("resolved".to_owned(), Value::Object(resolved)),
    ])
}

/// How a check of data-migration.md §10 ended for a table.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum CheckOutcome {
    /// The run stopped before the check.
    #[default]
    NotRun,
    /// It passed.
    Passed,
    /// It failed, which stops the run.
    Failed,
}

impl CheckOutcome {
    /// The outcome in the report: `not_run`, `passed` or `failed`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::NotRun => "not_run",
            Self::Passed => "passed",
            Self::Failed => "failed",
        }
    }
}

/// The outcomes of a table's own checks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TableChecks {
    /// V1, the row count.
    pub v1: CheckOutcome,
    /// V2, the preserved ids.
    pub v2: CheckOutcome,
    /// V3, the identity sequence.
    pub v3: CheckOutcome,
}

/// The kind of a target table, which decides what its report holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TableKind {
    /// An entity table: its rows keep their ids.
    Entity,
    /// A join table. It has no id (data-migration.md §5.1), so no sequence
    /// and no V2 and V3, and its dropped rows are counted, not named.
    Join(JoinDrops),
}

/// The legacy rows that a join table's step does not write, counted, because
/// a join row has no id (data-migration.md §10).
///
/// A rule of §6 leaves rows out on its own ([`Self::left_out`]), and a
/// resolution drops the links of the rows it drops from an entity table
/// ([`Self::by_defect`]). V1 takes the first off the legacy rows, and of
/// the second only the drops that §10 documents for the table
/// ([`DOCUMENTED_LINK_DROPS`]): an undocumented one is still expected, so it
/// fails V1, whose message names its defect ([`verify_links`]). That is the
/// rule of an entity table's drops ([`DOCUMENTED_DROPS`]), which the
/// maintainer extended to the join tables on 2026-12-19 ("Name the defect
/// and check it against a list", research: DECISIONS R68 (D319)).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JoinDrops {
    /// How many legacy rows a rule of data-migration.md §6 leaves out, such
    /// as the role assignment of a deleted account (§6.14).
    pub left_out: usize,
    /// How many legacy rows each defect's resolution drops, by defect: the
    /// pairs that D8 collapses in `post_labels` (§6.3), the links of the
    /// days that D6 drops in `canteen_day_dishes` (§6.8). A defect is here
    /// only with at least one row.
    pub by_defect: BTreeMap<DefectId, usize>,
}

impl JoinDrops {
    /// Every legacy row that the step did not write by a rule or a
    /// resolution: the rows left out and every defect's drops, documented
    /// or not.
    #[must_use]
    pub fn total(&self) -> usize {
        self.left_out + self.by_defect.values().sum::<usize>()
    }

    /// The rows that V1 of `table` takes off the legacy rows: the rows left
    /// out, and the drops of the defects that data-migration.md §10
    /// documents for `table` ([`documents_link_drop`]).
    ///
    /// - `table`: the target join table.
    #[must_use]
    pub fn expected(&self, table: &str) -> usize {
        self.left_out
            + self
                .by_defect
                .iter()
                .filter(|(defect, _)| documents_link_drop(table, **defect))
                .map(|(_, rows)| rows)
                .sum::<usize>()
    }

    /// The drops of the defects that data-migration.md §10 does not document
    /// for `table`, by defect: rows that V1 still expects.
    ///
    /// - `table`: the target join table.
    #[must_use]
    pub fn undocumented(&self, table: &str) -> BTreeMap<DefectId, usize> {
        self.by_defect
            .iter()
            .filter(|(defect, _)| !documents_link_drop(table, **defect))
            .map(|(defect, rows)| (*defect, *rows))
            .collect()
    }
}

/// What the import did with one target table, for the run report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TableReport {
    /// The target table.
    pub table: &'static str,
    /// Whether it is an entity table or a join table.
    pub kind: TableKind,
    /// The legacy table it comes from.
    pub source: SourceTable,
    /// How many rows the legacy table has.
    pub source_rows: usize,
    /// How many rows the import wrote, those that it created included; 0
    /// when it stopped before the table was written.
    pub rows: usize,
    /// The ids of the written rows that have no legacy row, because a
    /// resolution creates them (D2's generic author), each with its defect.
    pub created: BTreeMap<i64, DefectId>,
    /// The ids of the legacy rows that a resolution drops (D6, D8); empty for
    /// a join table, which counts them ([`TableKind::Join`], [`JoinDrops`]).
    pub dropped: BTreeSet<i64>,
    /// The dropped rows that a resolution merges into another row (D8), each
    /// with the id of the row that is kept instead.
    pub merged: BTreeMap<i64, i64>,
    /// The rows that a rule of the target refuses: every one in a dry run,
    /// the first in `apply`, which stops there.
    pub refused: Vec<RowRefusal>,
    /// The written rows that are exempted from a save-time rule. A row that
    /// is refused as well was not imported, so it is only in `refused`.
    pub exempted: Vec<ExemptedRow>,
    /// The id that the table's identity sequence gives next, or `None` when
    /// the run stopped before it was set.
    pub next_id: Option<i64>,
    /// The table's checks.
    pub checks: TableChecks,
    /// V7, the files that the written rows name, or `None` for a table whose
    /// rows name none.
    pub files: Option<TableFiles>,
    /// V4, the digests of every column and row ([`super::digests`]): not run
    /// until V1 has passed, and V2 and V3 for an entity table.
    pub digests: TableDigests,
    /// V11, the stored times read back against the source's, or `None` for
    /// a table whose step compares none ([`super::times`]): not run until V1
    /// to V3 have passed.
    pub times: Option<CheckOutcome>,
}

impl TableReport {
    /// The report of an entity table that nothing is written into yet.
    ///
    /// - `table`: the target table.
    /// - `source`: the legacy table.
    /// - `source_rows`: how many rows the legacy table has.
    #[must_use]
    pub const fn new(table: &'static str, source: SourceTable, source_rows: usize) -> Self {
        Self {
            table,
            kind: TableKind::Entity,
            source,
            source_rows,
            rows: 0,
            created: BTreeMap::new(),
            dropped: BTreeSet::new(),
            merged: BTreeMap::new(),
            refused: Vec::new(),
            exempted: Vec::new(),
            next_id: None,
            checks: TableChecks {
                v1: CheckOutcome::NotRun,
                v2: CheckOutcome::NotRun,
                v3: CheckOutcome::NotRun,
            },
            files: None,
            digests: TableDigests::not_run(),
            times: None,
        }
    }

    /// The report of a join table that nothing is written into yet.
    ///
    /// - `table`: the target table.
    /// - `source`: the legacy table.
    /// - `source_rows`: how many rows the legacy table has.
    /// - `dropped`: how many of them a rule leaves out and each defect's
    ///   resolution drops.
    #[must_use]
    pub fn join(
        table: &'static str,
        source: SourceTable,
        source_rows: usize,
        dropped: JoinDrops,
    ) -> Self {
        let mut report = Self::new(table, source, source_rows);
        report.kind = TableKind::Join(dropped);
        report
    }

    /// How many legacy rows were dropped: an entity table's dropped ids, or
    /// every row that a join table's step left out or dropped
    /// ([`JoinDrops::total`]); in either, also a drop that V1 still expects
    /// because data-migration.md §10 does not document it for the table.
    #[must_use]
    pub fn dropped_rows(&self) -> usize {
        match &self.kind {
            TableKind::Entity => self.dropped.len(),
            TableKind::Join(dropped) => dropped.total(),
        }
    }
}

/// What the source session read of one legacy table that is keyed by its own
/// `id`: how many rows it has, and their ids (data-migration.md §3.3, §10).
///
/// A table step takes it from the rows that the session read under its lock,
/// apart from the rows it decodes and hands over to be written, and V1 and V2
/// of the target table compare with it ([`verify_table`]). So a row that the
/// step loses between the read and the write, one that it neither adds nor
/// refuses nor drops by a documented resolution, fails both checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceRows {
    table: SourceTable,
    rows: usize,
    ids: BTreeSet<i64>,
}

impl SourceRows {
    /// The facts of `table`, from the id of every row that the session read
    /// of it.
    ///
    /// - `table`: the legacy table.
    /// - `ids`: the `id` of each row read, one per row. A primary key holds
    ///   each once; the row count is taken from the rows all the same, so V1
    ///   counts rows and V2 compares ids, as data-migration.md §10 has them.
    #[must_use]
    pub fn new(table: SourceTable, ids: impl IntoIterator<Item = i64>) -> Self {
        let mut rows = 0;
        let ids = ids.into_iter().inspect(|_| rows += 1).collect();
        Self { table, rows, ids }
    }

    /// The legacy table.
    #[must_use]
    pub const fn table(&self) -> SourceTable {
        self.table
    }

    /// How many rows the session read of it.
    #[must_use]
    pub const fn rows(&self) -> usize {
        self.rows
    }

    /// The ids of those rows.
    #[must_use]
    pub const fn ids(&self) -> &BTreeSet<i64> {
        &self.ids
    }
}

/// The deltas of data-migration.md §10's reference counts by which a
/// resolution leaves legacy rows out of an entity table: each target table
/// with the defect whose resolution drops them (§8.1). V1 and V2 take a
/// dropped row off the rows the source session read only when this list
/// names its table and defect; any other drop is still expected, so it fails
/// both checks.
///
/// §10's other deltas are not drops of an entity table's rows: those of the
/// join tables are counts that their step hands over with the table
/// ([`JoinDrops`]): `user_roles`' orphan row, which a rule of §6 leaves out,
/// and the links that a resolution drops ([`DOCUMENTED_LINK_DROPS`]). The
/// generic author that D2 may add to `authors` is a row more, not one less
/// ([`DOCUMENTED_CREATIONS`]).
pub const DOCUMENTED_DROPS: [(&str, DefectId); 2] = [
    // D8 merges the labels whose names are equal into one (93 rows, 90 kept).
    ("labels", DefectId::D8),
    // D6 drops the duplicate canteen days (1,187 rows, 1,179 kept).
    ("canteen_days", DefectId::D6),
];

/// Whether data-migration.md §10 documents a delta by which `defect`'s
/// resolution drops legacy rows of the target table `table`
/// ([`DOCUMENTED_DROPS`]).
///
/// - `table`: the target table.
/// - `defect`: the defect whose resolution drops the row.
#[must_use]
pub fn documents_drop(table: &str, defect: DefectId) -> bool {
    DOCUMENTED_DROPS.contains(&(table, defect))
}

/// The deltas of data-migration.md §10's reference counts by which a
/// resolution adds a row that the legacy table does not have: each target
/// table with the defect whose resolution creates it (§8.1). V1 and V2 expect
/// a created row only when this list names its table and defect; any other row
/// without a legacy one fails both checks.
pub const DOCUMENTED_CREATIONS: [(&str, DefectId); 1] = [
    // D2 adds the generic author when a post needs one and the source has no
    // author of that name (49 rows, 49 or 50 written).
    ("authors", DefectId::D2),
];

/// Whether data-migration.md §10 documents a delta by which `defect`'s
/// resolution creates a row of the target table `table`
/// ([`DOCUMENTED_CREATIONS`]).
///
/// - `table`: the target table.
/// - `defect`: the defect whose resolution creates the row.
#[must_use]
pub fn documents_creation(table: &str, defect: DefectId) -> bool {
    DOCUMENTED_CREATIONS.contains(&(table, defect))
}

/// The deltas of data-migration.md §10's reference counts by which a
/// resolution drops legacy rows of a join table: each target join table with
/// the defect whose resolution drops its links. V1 takes a join table's
/// dropped links off its legacy rows only when this list names its table and
/// defect ([`JoinDrops::expected`]); any other drop is still expected, so it
/// fails V1, and the message names its defect ([`verify_links`]).
///
/// A step names the defect of every link drop (`JoinTable::drop_rows`), as
/// it names the defect of every row drop of an entity table
/// ([`DOCUMENTED_DROPS`]), as the maintainer answered on 2026-12-19 ("Name
/// the defect and check it against a list", research: DECISIONS R68
/// (D319)).
pub const DOCUMENTED_LINK_DROPS: [(&str, DefectId); 2] = [
    // D8 re-points the posts of a merged label, and the pairs that become
    // identical collapse into one (§6.3).
    ("post_labels", DefectId::D8),
    // D6 drops the links of the duplicate days that it drops (§6.8).
    ("canteen_day_dishes", DefectId::D6),
];

/// Whether data-migration.md §10 documents a delta by which `defect`'s
/// resolution drops legacy rows of the target join table `table`
/// ([`DOCUMENTED_LINK_DROPS`]).
///
/// - `table`: the target join table.
/// - `defect`: the defect whose resolution drops the rows.
#[must_use]
pub fn documents_link_drop(table: &str, defect: DefectId) -> bool {
    DOCUMENTED_LINK_DROPS.contains(&(table, defect))
}

/// What [`verify_table`] compares: what the table must hold, and what was
/// read back from it.
#[derive(Debug, Clone, Copy)]
pub struct TableState<'a> {
    /// The target table, for the messages, [`DOCUMENTED_DROPS`] and
    /// [`DOCUMENTED_CREATIONS`].
    pub table: &'static str,
    /// What the source session read of the legacy table: the rows that the
    /// table must hold, but for the deltas below.
    pub source: &'a SourceRows,
    /// The ids that the step says a resolution drops (D6, D8), each with the
    /// defect that drops it. Only the drops that [`DOCUMENTED_DROPS`] lists
    /// for `table` are deltas.
    pub dropped: &'a BTreeMap<i64, DefectId>,
    /// The ids of the rows that the step says a resolution creates (D2), each
    /// with the defect that creates it. Only the creations that
    /// [`DOCUMENTED_CREATIONS`] lists for `table`, under an id that MySQL
    /// never issued (§5.1), are deltas.
    pub created: &'a BTreeMap<i64, DefectId>,
    /// The ids of the rows that a dry run left out, because a rule of the
    /// target refuses them. An `apply` run has none: it stops at the first.
    pub refused: &'a BTreeSet<i64>,
    /// The legacy table's `AUTO_INCREMENT`.
    pub auto_increment: u64,
    /// The ids read back from the target table.
    pub target_ids: &'a [i64],
    /// The id that the target's identity sequence gives next, read back.
    pub next_id: i64,
}

/// The checks of a table that failed, each with its id and the first failing
/// rows.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to import: {} (data-migration.md §10)", .failures.join("; "))]
pub struct VerificationFailure {
    /// The outcome of every check.
    pub checks: TableChecks,
    /// One sentence per failed check.
    pub failures: Vec<String>,
}

/// Runs the checks V1, V2 and V3 of data-migration.md §10 on one entity
/// table.
///
/// - `state`: what the table must hold, and what was read back from it.
///
/// V1 compares the row counts and V2 the id sets with what the source
/// session read of the legacy table, without the ids that a resolution drops
/// by a delta that §10 documents for the table ([`DOCUMENTED_DROPS`]) and the
/// rows that a dry run left out, and with the rows that a resolution creates
/// by such a delta ([`DOCUMENTED_CREATIONS`]). The rows left out are problems
/// of their own, which fail the dry run at its end, so the checks describe
/// what it wrote (ADR 0047 §2). A row that the step lost, or dropped by a
/// delta that §10 does not document for the table, is still expected, so both
/// checks fail and V2 names it. They fail in the same way on a created row
/// that §10 does not document, or that has an id which MySQL may have issued.
/// V3 asks that the next id be above every id and not below the legacy
/// `AUTO_INCREMENT`.
///
/// # Errors
///
/// [`VerificationFailure`], with every failed check, when one fails.
pub fn verify_table(state: &TableState<'_>) -> Result<TableChecks, VerificationFailure> {
    let TableState {
        table,
        source,
        dropped,
        created,
        refused,
        auto_increment,
        target_ids,
        next_id,
    } = *state;
    let source_ids = source.ids();
    let (documented, undocumented): (BTreeMap<i64, DefectId>, BTreeMap<i64, DefectId>) = dropped
        .iter()
        .filter(|(id, _)| source_ids.contains(id))
        .partition(|(_, defect)| documents_drop(table, **defect));
    // A row that a dry run refused is never one that a resolution dropped,
    // but it is counted once all the same.
    let refused_rows = source_ids
        .iter()
        .filter(|id| refused.contains(id) && !documented.contains_key(id))
        .count();
    // MySQL issued every id up to its counter and the greatest that it holds.
    let is_new = |id: i64| {
        source_ids.last().is_none_or(|greatest| id > *greatest)
            && u64::try_from(id).is_ok_and(|id| id >= auto_increment)
    };
    let (added, undocumented_rows): (BTreeMap<i64, DefectId>, BTreeMap<i64, DefectId>) = created
        .iter()
        .filter(|(id, _)| !refused.contains(id))
        .partition(|(id, defect)| documents_creation(table, **defect) && is_new(**id));
    let expected: BTreeSet<i64> = source_ids
        .iter()
        .filter(|id| !documented.contains_key(id) && !refused.contains(id))
        .chain(added.keys())
        .copied()
        .collect();
    // From the rows read, not from the ids: §10's V1 counts rows.
    let expected_rows = source
        .rows()
        .saturating_sub(documented.len() + refused_rows)
        + added.len();
    let found: BTreeSet<i64> = target_ids.iter().copied().collect();
    let mut failures = Vec::new();
    let mut outcome = |passed: bool, failure: &dyn Fn() -> String| {
        if passed {
            CheckOutcome::Passed
        } else {
            failures.push(failure());
            CheckOutcome::Failed
        }
    };

    let v1 = outcome(target_ids.len() == expected_rows, &|| {
        format!(
            "V1 failed for `{table}`: it has {} rows, expected {expected_rows} ({} in the \
             source, {} dropped by a resolution, {refused_rows} refused{}{}{})",
            target_ids.len(),
            source.rows(),
            documented.len(),
            match added.len() {
                0 => String::new(),
                added => format!(", {added} created by a resolution"),
            },
            undocumented_drops(&undocumented),
            undocumented_creations(&undocumented_rows)
        )
    });
    let v2 = outcome(found == expected, &|| {
        format!(
            "V2 failed for `{table}`: ids missing from the target: {}; ids that should not be \
             there: {}",
            first_ids(expected.difference(&found)),
            first_ids(found.difference(&expected))
        )
    });
    let max_id = source_ids.last().max(found.last()).copied();
    let sequence = verify_sequence(table, max_id, auto_increment, next_id);
    let v3 = outcome(sequence.is_ok(), &|| {
        sequence.clone().err().unwrap_or_default()
    });

    let checks = TableChecks { v1, v2, v3 };
    if failures.is_empty() {
        Ok(checks)
    } else {
        Err(VerificationFailure { checks, failures })
    }
}

/// Runs V3 of data-migration.md §10 on one identity sequence: the id that it
/// gives next is above every id and not below the legacy `AUTO_INCREMENT`, so
/// that no id that MySQL ever issued is issued again (§5.1).
///
/// [`verify_table`] runs it for every entity table that the import writes.
/// The accounts step runs it for `roles`, which the migration fills with
/// backend1's ids and whose sequence it moves past them (ADR 0007 §3;
/// research: DECISIONS R27 (D126)): the import writes no row there, so nothing
/// else would see a legacy role id that the sequence could give again.
/// `revisions` and `activity_log` need no V3: the import writes their rows
/// without an id, so each id comes from the sequence itself, and MySQL has no
/// table of theirs.
///
/// - `table`: the target table, for the message.
/// - `max_id`: the greatest id of the table and its legacy table; `None` for
///   two tables without rows.
/// - `auto_increment`: the legacy table's `AUTO_INCREMENT`.
/// - `next_id`: the id that the target's sequence gives next, read back.
///
/// # Errors
///
/// The sentence that says what V3 found, for the report's failure message.
pub fn verify_sequence(
    table: &str,
    max_id: Option<i64>,
    auto_increment: u64,
    next_id: i64,
) -> Result<(), String> {
    let passed = max_id.is_none_or(|max_id| next_id > max_id)
        && u64::try_from(next_id).is_ok_and(|next_id| next_id >= auto_increment);
    if passed {
        return Ok(());
    }
    Err(format!(
        "V3 failed for `{table}`: its sequence gives {next_id} next, but the greatest id is {} \
         and the legacy AUTO_INCREMENT is {auto_increment}",
        max_id.map_or_else(|| "none".to_owned(), |id| id.to_string())
    ))
}

/// Runs V1 of data-migration.md §10 on one join table: it has the rows of its
/// legacy table, without those that a rule of §6 leaves out, those that a
/// resolution drops by a delta that §10 documents for the table
/// ([`DOCUMENTED_LINK_DROPS`]) and those that a dry run left out
/// ([`verify_table`]). A drop by a defect that §10 does not document for the
/// table is still expected, so the check fails, and its message names the
/// defect and the number of rows it dropped.
///
/// - `report`: the table's report, with its counts and refused rows. An
///   entity table's report has no join drops, so none is taken off.
/// - `target_rows`: how many rows were read back from the table.
///
/// # Errors
///
/// [`VerificationFailure`] when the counts differ.
pub fn verify_links(
    report: &TableReport,
    target_rows: usize,
) -> Result<TableChecks, VerificationFailure> {
    let no_drops = JoinDrops::default();
    let drops = match &report.kind {
        TableKind::Join(drops) => drops,
        TableKind::Entity => &no_drops,
    };
    let (dropped, refused) = (drops.expected(report.table), report.refused.len());
    let checks = |v1| TableChecks {
        v1,
        ..TableChecks::default()
    };
    if target_rows + dropped + refused == report.source_rows {
        return Ok(checks(CheckOutcome::Passed));
    }
    Err(VerificationFailure {
        checks: checks(CheckOutcome::Failed),
        failures: vec![format!(
            "V1 failed for `{}`: it has {target_rows} rows, but its legacy table has {}, of which \
             {dropped} are dropped and {refused} refused{}",
            report.table,
            report.source_rows,
            undocumented_link_drops(&drops.undocumented(report.table))
        )],
    })
}

/// The end of a join table's V1 failure for the link drops that
/// data-migration.md §10 documents for no delta of the table, which are still
/// expected: empty when there are none, otherwise `; still expected, because
/// data-migration.md §10 documents no such delta for the table: 3 rows
/// dropped by D6`, one clause per defect.
fn undocumented_link_drops(undocumented: &BTreeMap<DefectId, usize>) -> String {
    if undocumented.is_empty() {
        return String::new();
    }
    let clauses: Vec<String> = undocumented
        .iter()
        .map(|(defect, rows)| {
            format!(
                "{rows} {} dropped by {}",
                if *rows == 1 { "row" } else { "rows" },
                defect.as_str()
            )
        })
        .collect();
    format!(
        "; still expected, because data-migration.md §10 documents no such delta for the table: \
         {}",
        clauses.join("; ")
    )
}

/// The end of V1's failure for the drops that data-migration.md §10 documents
/// for no delta of the table, which are still expected: empty when there are
/// none, otherwise `; still expected, because data-migration.md §10 documents
/// no such delta for the table: 4, 9 dropped by D6`, one clause per defect.
fn undocumented_drops(undocumented: &BTreeMap<i64, DefectId>) -> String {
    if undocumented.is_empty() {
        return String::new();
    }
    format!(
        "; still expected, because data-migration.md §10 documents no such delta for the table: \
         {}",
        ids_by_defect(undocumented, "dropped")
    )
}

/// The end of V1's failure for the created rows that are no documented delta
/// of the table: empty when there are none, otherwise `; not expected, because
/// data-migration.md §10 documents no such row for the table, or MySQL may have
/// issued its id (§5.1): 12 created by D6`, one clause per defect.
fn undocumented_creations(undocumented: &BTreeMap<i64, DefectId>) -> String {
    if undocumented.is_empty() {
        return String::new();
    }
    format!(
        "; not expected, because data-migration.md §10 documents no such row for the table, or \
         MySQL may have issued its id (§5.1): {}",
        ids_by_defect(undocumented, "created")
    )
}

/// `4, 9 dropped by D6; 12 dropped by D8`: one clause per defect of `rows`.
///
/// - `rows`: the ids, each with its defect.
/// - `what`: what the defect's resolution did with them.
fn ids_by_defect(rows: &BTreeMap<i64, DefectId>, what: &str) -> String {
    let mut by_defect: BTreeMap<DefectId, Vec<i64>> = BTreeMap::new();
    for (id, defect) in rows {
        by_defect.entry(*defect).or_default().push(*id);
    }
    let clauses: Vec<String> = by_defect
        .iter()
        .map(|(defect, ids)| format!("{} {what} by {defect}", first_ids(ids.iter())))
        .collect();
    clauses.join("; ")
}

/// The first [`SHOWN_IDS`] of `ids` and a count of the rest, or `none`: how
/// every message of the import that lists rows bounds its list.
///
/// - `ids`: the ids, in the order to show them.
pub(super) fn first_ids(ids: impl IntoIterator<Item = impl ToString>) -> String {
    let ids: Vec<String> = ids.into_iter().map(|id| id.to_string()).collect();
    if ids.is_empty() {
        return "none".to_owned();
    }
    let shown = ids[..ids.len().min(SHOWN_IDS)].join(", ");
    match ids.len().saturating_sub(SHOWN_IDS) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::domain::{input::FieldRule, rich_text::serve::ReadRefusal};

    fn labels() -> SourceTable {
        SourceTable::from_name("posts_labels").expect("allow-listed")
    }

    fn ids(ids: &[i64]) -> BTreeSet<i64> {
        ids.iter().copied().collect()
    }

    /// What the session read of `posts_labels`: a row for each of `ids`.
    fn read(ids: &[i64]) -> SourceRows {
        SourceRows::new(labels(), ids.iter().copied())
    }

    /// The drops of `ids`, each by `defect`.
    fn drops(ids: &[i64], defect: DefectId) -> BTreeMap<i64, DefectId> {
        ids.iter().map(|id| (*id, defect)).collect()
    }

    const ALL_PASSED: TableChecks = TableChecks {
        v1: CheckOutcome::Passed,
        v2: CheckOutcome::Passed,
        v3: CheckOutcome::Passed,
    };

    /// The drops of a join table: `left_out` rows that a rule of §6 leaves
    /// out, and `rows` dropped by each defect of `by_defect`.
    fn join_drops(left_out: usize, by_defect: &[(DefectId, usize)]) -> JoinDrops {
        JoinDrops {
            left_out,
            by_defect: by_defect.iter().copied().collect(),
        }
    }

    #[test]
    fn v1_of_a_join_table_counts_the_dropped_and_the_refused_rows() {
        let source = SourceTable::from_name("model_has_roles").expect("allow-listed");
        let mut report = TableReport::join("user_roles", source, 44, join_drops(1, &[]));
        assert_eq!(report.dropped_rows(), 1);
        report.refused = vec![RowRefusal {
            table: "user_roles",
            key: RowKey::new(vec![("role_id", 1), ("model_id", 5)]),
            rule: TargetRule::ForeignKey {
                constraint: "user_roles_user_id_fkey".to_owned(),
            },
        }];
        let checks = |v1| TableChecks {
            v1,
            ..TableChecks::default()
        };
        assert_eq!(verify_links(&report, 42), Ok(checks(CheckOutcome::Passed)));
        for target_rows in [0, 41, 43] {
            let failure = verify_links(&report, target_rows).expect_err("another count");
            assert_eq!(failure.checks, checks(CheckOutcome::Failed));
            assert_eq!(
                failure.to_string(),
                format!(
                    "refusing to import: V1 failed for `user_roles`: it has {target_rows} rows, \
                     but its legacy table has 44, of which 1 are dropped and 1 refused \
                     (data-migration.md §10)"
                )
            );
        }
    }

    #[test]
    fn only_d8_drops_post_labels_and_only_d6_drops_canteen_day_dishes() {
        assert_eq!(
            DOCUMENTED_LINK_DROPS,
            [
                ("post_labels", DefectId::D8),
                ("canteen_day_dishes", DefectId::D6)
            ]
        );
        for defect in DefectId::ALL {
            assert_eq!(
                documents_link_drop("post_labels", defect),
                defect == DefectId::D8
            );
            assert_eq!(
                documents_link_drop("canteen_day_dishes", defect),
                defect == DefectId::D6
            );
            // A join table's drops are never an entity table's delta, nor
            // the reverse.
            assert!(!documents_link_drop("user_roles", defect));
            assert!(!documents_link_drop("canteen_days", defect));
            assert!(!documents_drop("canteen_day_dishes", defect));
        }
    }

    #[test]
    fn v1_of_a_join_table_takes_off_only_the_documented_link_drops() {
        let checks = |v1| TableChecks {
            v1,
            ..TableChecks::default()
        };
        // The pairs that D8 collapses in `post_labels`, and the links of the
        // days that D6 drops in `canteen_day_dishes`: 3 of 12 rows.
        let pivot = SourceTable::from_name("posts_pivot_labels_data").expect("allow-listed");
        let links = SourceTable::from_name("canteen_pivot_menus_data").expect("allow-listed");
        for (table, source, defect) in [
            ("post_labels", pivot, DefectId::D8),
            ("canteen_day_dishes", links, DefectId::D6),
        ] {
            let report = TableReport::join(table, source, 12, join_drops(0, &[(defect, 3)]));
            assert_eq!(report.dropped_rows(), 3, "{table}");
            assert_eq!(
                verify_links(&report, 9),
                Ok(checks(CheckOutcome::Passed)),
                "{table}"
            );
        }

        // D6's links in `post_labels`, D8's pairs in `canteen_day_dishes`
        // and either in `user_roles`: still expected, so V1 fails and names
        // the defect, while the report still counts the drop.
        for (table, source, defect) in [
            ("post_labels", pivot, DefectId::D6),
            ("canteen_day_dishes", links, DefectId::D8),
            (
                "user_roles",
                SourceTable::from_name("model_has_roles").expect("allow-listed"),
                DefectId::D8,
            ),
        ] {
            let report = TableReport::join(table, source, 12, join_drops(1, &[(defect, 3)]));
            assert_eq!(report.dropped_rows(), 4, "{table}");
            let failure = verify_links(&report, 8).expect_err("an undocumented drop");
            assert_eq!(failure.checks, checks(CheckOutcome::Failed), "{table}");
            assert_eq!(
                failure.to_string(),
                format!(
                    "refusing to import: V1 failed for `{table}`: it has 8 rows, but its legacy \
                     table has 12, of which 1 are dropped and 0 refused; still expected, \
                     because data-migration.md §10 documents no such delta for the table: 3 \
                     rows dropped by {defect} (data-migration.md §10)"
                )
            );
            // The rows are still expected: a table that holds them passes.
            assert_eq!(
                verify_links(&report, 11),
                Ok(checks(CheckOutcome::Passed)),
                "{table}"
            );
        }

        // One clause per defect, a single row in the singular.
        let report = TableReport::join(
            "user_roles",
            SourceTable::from_name("model_has_roles").expect("allow-listed"),
            5,
            join_drops(0, &[(DefectId::D8, 1), (DefectId::D6, 2)]),
        );
        assert!(
            verify_links(&report, 2)
                .expect_err("undocumented")
                .to_string()
                .ends_with(
                    "of which 0 are dropped and 0 refused; still expected, because \
                     data-migration.md §10 documents no such delta for the table: 2 rows dropped \
                     by D6; 1 row dropped by D8 (data-migration.md §10)"
                )
        );
        // An entity table's report has no join drops to take off.
        let mut entity = TableReport::new("labels", labels(), 3);
        entity.dropped = ids(&[2]);
        assert_eq!(verify_links(&entity, 3), Ok(checks(CheckOutcome::Passed)));
    }

    #[test]
    fn join_drops_add_up_and_split_by_whether_section_10_documents_them() {
        let drops = join_drops(2, &[(DefectId::D6, 5), (DefectId::D8, 7)]);
        assert_eq!(drops.total(), 14);
        assert_eq!(drops.expected("canteen_day_dishes"), 7);
        assert_eq!(drops.expected("post_labels"), 9);
        assert_eq!(drops.expected("user_roles"), 2);
        assert_eq!(
            drops.undocumented("canteen_day_dishes"),
            BTreeMap::from([(DefectId::D8, 7)])
        );
        assert_eq!(
            drops.undocumented("user_roles"),
            BTreeMap::from([(DefectId::D6, 5), (DefectId::D8, 7)])
        );
        assert_eq!(JoinDrops::default().total(), 0);
        assert_eq!(undocumented_link_drops(&BTreeMap::new()), "");
    }

    #[test]
    fn the_four_constraint_refusals_name_their_rule() {
        for (sqlstate, constraint, column, text) in [
            ("23502", None, Some("name"), "NOT NULL name"),
            (
                "23503",
                Some("labels_created_by_fkey"),
                None,
                "FOREIGN KEY labels_created_by_fkey",
            ),
            (
                "23505",
                Some("labels_live_lower_name_key"),
                None,
                "UNIQUE labels_live_lower_name_key",
            ),
            (
                "23514",
                Some("labels_color_format"),
                None,
                "CHECK labels_color_format",
            ),
            ("23514", None, None, "CHECK (not named by the server)"),
        ] {
            let rule =
                TargetRule::from_sqlstate(sqlstate, constraint, column).expect("a constraint");
            assert_eq!(rule.to_string(), text);
        }
        // A restrict or exclusion violation, a serialization failure, a
        // value out of range, a closed connection.
        for sqlstate in ["23001", "23P01", "40001", "22003", "08006", ""] {
            assert_eq!(
                TargetRule::from_sqlstate(sqlstate, Some("labels_pkey"), Some("id")),
                None,
                "{sqlstate}"
            );
        }
    }

    #[test]
    fn a_null_for_a_not_null_column_is_the_rule_the_database_would_name() {
        assert_eq!(TargetRule::not_null("category", Some(4)), Ok(4));
        assert_eq!(
            TargetRule::not_null("category", None::<i16>).err(),
            TargetRule::from_sqlstate("23502", None, Some("category"))
        );
    }

    #[test]
    fn a_post_whose_d2_entry_names_no_author_says_what_to_write_into_it() {
        let refused = |choice, left_out| RowRefusal {
            table: "posts",
            key: RowKey::id(55),
            rule: TargetRule::SetAuthor { choice, left_out },
        };
        let nobody = AuthorChoice::Author(NonZeroU32::new(912).expect("an id"));
        assert_eq!(
            refused(nobody, false).stop_message(),
            "refusing to import: `posts` id 55 is refused by author rule: its post_author entry \
             sets author 912, whom posts_authors does not have (data-migration.md §4.2, §8.2). \
             Set the entry's set_author to the id of an existing author, or to \"generic\", and \
             have the editors sign it again"
        );
        // An author whose own row is refused: that row is what to fix.
        let message = refused(nobody, true).stop_message();
        assert!(
            message.contains("The editors fix the row in the current admin"),
            "{message}"
        );
        assert_eq!(
            refused(AuthorChoice::Generic, false).to_string(),
            "`posts` id 55 is refused by author rule: D2 gives it the generic author, whom no \
             step added"
        );
        assert!(!refused(nobody, false).rule.is_open_defect());
    }

    #[test]
    fn a_row_that_an_open_defect_leaves_out_names_the_check_and_the_defect() {
        let rule = TargetRule::OpenDefect {
            defect: DefectId::D3,
            constraint: "posts_published_has_index_image",
        };
        assert!(rule.is_open_defect());
        assert_eq!(
            rule.to_string(),
            "CHECK posts_published_has_index_image: D3 is open (see Defects)"
        );
        let by_the_database = TargetRule::Check {
            constraint: "posts_published_has_index_image".to_owned(),
        };
        assert!(!by_the_database.is_open_defect());
    }

    #[test]
    fn a_refusal_names_the_table_the_row_and_the_rule() {
        let refusal = RowRefusal {
            table: "labels",
            key: RowKey::id(5),
            rule: TargetRule::Field(FieldError::new("color", FieldRule::InvalidColor)),
        };
        assert_eq!(
            refusal.stop_message(),
            "refusing to import: `labels` id 5 is refused by field rule: color is not a colour of \
             the form #rrggbb (data-migration.md §4.2). The editors fix the row in the current \
             admin before the final dump, or the importer gets a rule or a resolution entry for it \
             (§8). Never edit the legacy database (ADR 0017 §4)"
        );
        // The form is named, never the value.
        let refusal = RowRefusal {
            table: "posts",
            key: RowKey::id(92),
            rule: TargetRule::LegacyForm {
                column: "preview_token",
                form: "80 ASCII letters and digits",
            },
        };
        assert_eq!(
            refusal.to_string(),
            "`posts` id 92 is refused by legacy form rule: preview_token is not 80 ASCII letters \
             and digits"
        );
        // A shared value names the other rows, never the value, and at most
        // ten of them.
        let shared = |others: std::ops::Range<u32>| RowRefusal {
            table: "pages",
            key: RowKey::id(1),
            rule: TargetRule::Shared {
                column: "slug",
                with: others.filter_map(NonZeroU32::new).collect(),
            },
        };
        assert_eq!(
            shared(7..8).to_string(),
            "`pages` id 1 is refused by unique rule: slug is also the slug of id 7"
        );
        assert_eq!(
            shared(2..14).to_string(),
            "`pages` id 1 is refused by unique rule: slug is also the slug of id 2, 3, 4, 5, 6, \
             7, 8, 9, 10, 11 and 2 more"
        );
    }

    #[test]
    fn a_body_that_cannot_be_normalised_is_refused_with_its_code_and_limits() {
        // Every reason has its code in the message, with the normaliser's
        // own detail, which names limits and offsets only.
        for reason in ReadRefusal::ALL {
            let refusal = RowRefusal {
                table: "posts",
                key: RowKey::id(92),
                rule: TargetRule::Body(Refusal {
                    reason,
                    detail: "nested 101 deep, over the limit of 100".to_owned(),
                }),
            };
            assert_eq!(
                refusal.to_string(),
                format!(
                    "`posts` id 92 is refused by body rule: content cannot be normalised ({}): \
                     nested 101 deep, over the limit of 100",
                    reason.as_str()
                )
            );
        }
    }

    #[test]
    fn the_alt_text_exemption_has_a_name_and_counts_the_images() {
        for (images, detail) in [
            (
                1,
                "1 image without alternative text; the next save that changes the body asks for it",
            ),
            (
                3,
                "3 images without alternative text; the next save that changes the body asks for it",
            ),
        ] {
            let exemption = Exemption::ImageAltRequired { images };
            assert_eq!(exemption.as_str(), "image_alt_required");
            assert_eq!(exemption.to_string(), detail);
        }
    }

    #[test]
    fn the_length_exemption_has_a_name_and_shows_both_lengths() {
        let exemption = Exemption::LengthLimit { chars: 65, max: 64 };
        assert_eq!(exemption.as_str(), "length_limit");
        assert_eq!(exemption.to_string(), "65 characters, over the limit of 64");
    }

    #[test]
    fn the_post_exemptions_have_names_and_show_no_stored_value() {
        for (exemption, name, detail) in [
            (
                Exemption::ImagesOnly { position: 3 },
                "images_only",
                "entry 3 is no JPEG, PNG, GIF or WebP image",
            ),
            (
                Exemption::DateRequired,
                "date_required",
                "a draft without a date; its next save sets one",
            ),
            (
                Exemption::IndexImageRequired,
                "index_image_required",
                "a draft without an index image; its next save sets one",
            ),
        ] {
            assert_eq!(exemption.as_str(), name);
            assert_eq!(exemption.to_string(), detail);
        }
    }

    #[test]
    fn the_dish_count_exemption_has_a_name_and_shows_the_count() {
        for (dishes, detail) in [
            (
                0,
                "a canteen day with 0 dishes; its next save asks for 2 or 3",
            ),
            (
                1,
                "a canteen day with 1 dish; its next save asks for 2 or 3",
            ),
        ] {
            let exemption = Exemption::DishCount { dishes };
            assert_eq!(exemption.as_str(), "dish_count");
            assert_eq!(exemption.to_string(), detail);
        }
        // The rule it exempts from is the canteen day save's.
        assert_eq!(
            (
                crate::domain::canteen::MIN_DISHES,
                crate::domain::canteen::MAX_DISHES
            ),
            (2, 3)
        );
    }

    #[test]
    fn the_next_id_is_above_every_id_that_mysql_issued() {
        // data-migration.md §5.1: 620 posts issued, 576 rows.
        assert_eq!(next_id(Some(618), 621), Some(621));
        // A dump whose AUTO_INCREMENT lags behind its rows.
        assert_eq!(next_id(Some(93), 90), Some(94));
        assert_eq!(next_id(Some(93), 94), Some(94));
        // An empty table: what MySQL would have issued, 1 at the least.
        assert_eq!(next_id(None, 1), Some(1));
        assert_eq!(next_id(None, 0), Some(1));
        assert_eq!(next_id(None, 8), Some(8));
        assert_eq!(next_id(Some(i64::MAX), 1), None);
        assert_eq!(next_id(Some(1), u64::MAX), None);
    }

    #[test]
    fn the_activity_entry_holds_counts_the_digest_and_the_resolved_ids() {
        let resolved = ResolvedIds::from([(DefectId::D8, ids(&[9, 4]))]);
        let mut entry = ImportEntry {
            source: labels(),
            source_rows: 93,
            rows: 90,
            snapshot_at: "2026-10-23T17:01:02Z".parse().expect("RFC 3339"),
            resolutions: FileDigest::of(b"version = 1\n"),
            resolved: &resolved,
        };
        assert_eq!(
            Value::Object(import_entry_details(&entry)),
            json!({
                "source_table": "posts_labels",
                "source_rows": 93,
                "rows": 90,
                "snapshot_at": "2026-10-23T17:01:02Z",
                "resolutions_sha256": FileDigest::of(b"version = 1\n").to_string(),
                "resolved": { "D8": [4, 9] },
            })
        );
        let none = ResolvedIds::new();
        entry.resolved = &none;
        assert_eq!(import_entry_details(&entry)["resolved"], json!({}));
    }

    #[test]
    fn the_checks_pass_on_what_the_import_should_have_written() {
        // Label 9 is merged away by D8, the delta that §10 documents for
        // `labels`, and a dry run left label 12 out.
        let state = TableState {
            table: "labels",
            source: &read(&[1, 2, 4, 9, 12]),
            dropped: &drops(&[9], DefectId::D8),
            created: &BTreeMap::new(),
            refused: &ids(&[12]),
            auto_increment: 15,
            target_ids: &[1, 2, 4],
            next_id: 15,
        };
        assert_eq!(verify_table(&state), Ok(ALL_PASSED));
        let empty = TableState {
            source: &read(&[]),
            dropped: &BTreeMap::new(),
            refused: &ids(&[]),
            auto_increment: 1,
            target_ids: &[],
            next_id: 1,
            ..state
        };
        assert_eq!(verify_table(&empty), Ok(ALL_PASSED));
        // D6's duplicate canteen days are the other documented drop.
        let canteen_data = SourceTable::from_name("canteen_data").expect("allow-listed");
        let canteen_days = TableState {
            table: "canteen_days",
            source: &SourceRows::new(canteen_data, [1, 2, 4, 9, 12]),
            dropped: &drops(&[9, 12], DefectId::D6),
            refused: &ids(&[]),
            ..state
        };
        assert_eq!(verify_table(&canteen_days), Ok(ALL_PASSED));
    }

    /// The gap that the checks close: a step that leaves a row out without
    /// adding, refusing or dropping it hands the writer fewer rows than the
    /// session read, and the target is compared with the read.
    #[test]
    fn a_row_that_the_step_lost_fails_v1_and_v2() {
        let none = ids(&[]);
        let failure = verify_table(&TableState {
            table: "colleagues",
            source: &read(&[3, 5, 8]),
            dropped: &BTreeMap::new(),
            created: &BTreeMap::new(),
            refused: &none,
            auto_increment: 9,
            target_ids: &[3, 8],
            next_id: 9,
        })
        .expect_err("colleague 5 is missing");
        assert_eq!(
            failure.to_string(),
            "refusing to import: V1 failed for `colleagues`: it has 2 rows, expected 3 (3 in the \
             source, 0 dropped by a resolution, 0 refused); V2 failed for `colleagues`: ids \
             missing from the target: 5; ids that should not be there: none (data-migration.md \
             §10)"
        );
        assert_eq!(
            failure.checks,
            TableChecks {
                v1: CheckOutcome::Failed,
                v2: CheckOutcome::Failed,
                v3: CheckOutcome::Passed,
            }
        );

        // A row that the session never read fails them the other way.
        let failure = verify_table(&TableState {
            table: "colleagues",
            source: &read(&[3, 5]),
            dropped: &BTreeMap::new(),
            created: &BTreeMap::new(),
            refused: &none,
            auto_increment: 9,
            target_ids: &[3, 5, 8],
            next_id: 9,
        })
        .expect_err("colleague 8 was never read");
        assert_eq!(
            failure.failures,
            [
                "V1 failed for `colleagues`: it has 3 rows, expected 2 (2 in the source, 0 \
                 dropped by a resolution, 0 refused)",
                "V2 failed for `colleagues`: ids missing from the target: none; ids that should \
                 not be there: 8",
            ]
        );
    }

    /// A drop by a resolution that §10 documents for no delta of the table is
    /// still expected, and V1 says which.
    #[test]
    fn a_drop_that_section_10_does_not_document_for_the_table_fails_v1_and_v2() {
        let mut dropped = drops(&[2, 7], DefectId::D8);
        dropped.insert(4, DefectId::D6);
        let failure = verify_table(&TableState {
            table: "colleagues",
            source: &read(&[1, 2, 3, 4, 7]),
            dropped: &dropped,
            created: &BTreeMap::new(),
            refused: &ids(&[]),
            auto_increment: 8,
            target_ids: &[1, 3],
            next_id: 8,
        })
        .expect_err("colleagues have no documented drop");
        assert_eq!(
            failure.failures,
            [
                "V1 failed for `colleagues`: it has 2 rows, expected 5 (5 in the source, 0 \
                 dropped by a resolution, 0 refused; still expected, because data-migration.md \
                 §10 documents no such delta for the table: 4 dropped by D6; 2, 7 dropped by D8)",
                "V2 failed for `colleagues`: ids missing from the target: 2, 4, 7; ids that \
                 should not be there: none",
            ]
        );
        assert_eq!(failure.checks.v3, CheckOutcome::Passed);

        // On `labels`, D8's merges are a delta and D6's drop is not.
        let failure = verify_table(&TableState {
            table: "labels",
            source: &read(&[1, 2, 3, 4, 7]),
            dropped: &dropped,
            created: &BTreeMap::new(),
            refused: &ids(&[]),
            auto_increment: 8,
            target_ids: &[1, 3],
            next_id: 8,
        })
        .expect_err("D6 drops no label");
        assert_eq!(
            failure.failures,
            [
                "V1 failed for `labels`: it has 2 rows, expected 3 (5 in the source, 2 dropped by \
                 a resolution, 0 refused; still expected, because data-migration.md §10 \
                 documents no such delta for the table: 4 dropped by D6)",
                "V2 failed for `labels`: ids missing from the target: 4; ids that should not be \
                 there: none",
            ]
        );
    }

    /// D2's generic author is the one row that the import may add to what the
    /// session read, under the id that the sequence gives first (§5.1).
    #[test]
    fn a_created_author_is_expected_and_every_other_new_row_fails_v1_and_v2() {
        let authors = SourceTable::from_name("posts_authors").expect("allow-listed");
        let source = SourceRows::new(authors, [2, 7]);
        let state = TableState {
            table: "authors",
            source: &source,
            dropped: &BTreeMap::new(),
            created: &BTreeMap::from([(12, DefectId::D2)]),
            refused: &ids(&[]),
            auto_increment: 12,
            target_ids: &[2, 7, 12],
            next_id: 13,
        };
        assert_eq!(verify_table(&state), Ok(ALL_PASSED));
        // In a table without a legacy row, the first id is 1.
        assert_eq!(
            verify_table(&TableState {
                source: &SourceRows::new(authors, []),
                created: &BTreeMap::from([(1, DefectId::D2)]),
                auto_increment: 1,
                target_ids: &[1],
                next_id: 2,
                ..state
            }),
            Ok(ALL_PASSED)
        );

        // The step says that it created the author, and the table lacks it.
        let failure = verify_table(&TableState {
            target_ids: &[2, 7],
            ..state
        })
        .expect_err("author 12 is missing");
        assert_eq!(
            failure.failures,
            [
                "V1 failed for `authors`: it has 2 rows, expected 3 (2 in the source, 0 dropped \
                 by a resolution, 0 refused, 1 created by a resolution)",
                "V2 failed for `authors`: ids missing from the target: 12; ids that should not \
                 be there: none",
            ]
        );

        // Another defect's row, another table's, and an id that MySQL may
        // have issued: below its counter, or not above its greatest row.
        let undocumented = |created: i64, defect, table, auto_increment| {
            verify_table(&TableState {
                table,
                created: &BTreeMap::from([(created, defect)]),
                auto_increment,
                target_ids: &[2, 7, created],
                ..state
            })
            .expect_err("no such delta")
        };
        for (created, defect, table, auto_increment) in [
            (12, DefectId::D6, "authors", 12),
            (12, DefectId::D2, "posts", 12),
            (11, DefectId::D2, "authors", 12),
            (5, DefectId::D2, "authors", 1),
        ] {
            let failure = undocumented(created, defect, table, auto_increment);
            assert_eq!(
                failure.failures,
                [
                    format!(
                        "V1 failed for `{table}`: it has 3 rows, expected 2 (2 in the source, 0 \
                         dropped by a resolution, 0 refused; not expected, because \
                         data-migration.md §10 documents no such row for the table, or MySQL may \
                         have issued its id (§5.1): {created} created by {defect})"
                    ),
                    format!(
                        "V2 failed for `{table}`: ids missing from the target: none; ids that \
                         should not be there: {created}"
                    ),
                ]
            );
        }
    }

    #[test]
    fn only_d2_creates_a_row_and_only_an_author() {
        for defect in DefectId::ALL {
            assert_eq!(
                documents_creation("authors", defect),
                defect == DefectId::D2,
                "{defect:?}"
            );
            for table in ["posts", "labels", "canteen_days", "users", "Authors"] {
                assert!(!documents_creation(table, defect), "{table} {defect:?}");
            }
        }
    }

    /// Only the rows that the session read count: a drop or a refusal of an
    /// id it never read takes nothing off, and V1 counts the rows read, so a
    /// repeated id, which a primary key never has, would fail it.
    #[test]
    fn the_checks_count_only_the_rows_that_the_session_read() {
        let state = TableState {
            table: "labels",
            source: &read(&[1, 2]),
            dropped: &drops(&[7], DefectId::D8),
            created: &BTreeMap::new(),
            refused: &ids(&[8]),
            auto_increment: 3,
            target_ids: &[1, 2],
            next_id: 9,
        };
        assert_eq!(verify_table(&state), Ok(ALL_PASSED));
        let repeated = SourceRows::new(labels(), [1, 2, 2]);
        let failure = verify_table(&TableState {
            source: &repeated,
            ..state
        })
        .expect_err("three rows read, two written");
        assert_eq!(
            failure.failures,
            [
                "V1 failed for `labels`: it has 2 rows, expected 3 (3 in the source, 0 dropped by \
              a resolution, 0 refused)"
            ]
        );
        assert_eq!(failure.checks.v2, CheckOutcome::Passed);
    }

    #[test]
    fn the_documented_drops_are_d8_on_labels_and_d6_on_canteen_days() {
        for defect in DefectId::ALL {
            assert_eq!(
                documents_drop("labels", defect),
                defect == DefectId::D8,
                "{defect:?}"
            );
            assert_eq!(
                documents_drop("canteen_days", defect),
                defect == DefectId::D6,
                "{defect:?}"
            );
            // §10's reference counts: "none" for these, and D2 adds an
            // author rather than dropping one.
            for table in [
                "posts",
                "authors",
                "colleagues",
                "events",
                "users",
                "Labels",
            ] {
                assert!(!documents_drop(table, defect), "{table} {defect:?}");
            }
        }
    }

    #[test]
    fn the_source_rows_keep_the_table_the_count_and_the_ids() {
        let rows = read(&[9, 2, 5]);
        assert_eq!(rows.table(), labels());
        assert_eq!(rows.rows(), 3);
        assert_eq!(rows.ids(), &ids(&[2, 5, 9]));
        assert_eq!(read(&[]).rows(), 0);
    }

    #[test]
    fn a_failed_check_names_itself_and_the_first_failing_ids() {
        let none = ids(&[]);
        let failure = verify_table(&TableState {
            table: "labels",
            source: &SourceRows::new(labels(), 1..=15),
            dropped: &BTreeMap::new(),
            created: &BTreeMap::new(),
            refused: &none,
            auto_increment: 20,
            target_ids: &[1, 2, 3, 40],
            next_id: 19,
        })
        .expect_err("every check fails");
        assert_eq!(
            failure.to_string(),
            "refusing to import: V1 failed for `labels`: it has 4 rows, expected 15 (15 in the \
             source, 0 dropped by a resolution, 0 refused); V2 failed for `labels`: ids missing \
             from the target: 4, 5, 6, 7, 8, 9, 10, 11, 12, 13 and 2 more; ids that should not be \
             there: 40; V3 failed for `labels`: its sequence gives 19 next, but the greatest id \
             is 40 and the legacy AUTO_INCREMENT is 20 (data-migration.md §10)"
        );
        assert_eq!(
            failure.checks,
            TableChecks {
                v1: CheckOutcome::Failed,
                v2: CheckOutcome::Failed,
                v3: CheckOutcome::Failed,
            }
        );

        // One failed check leaves the others as they ended: here the
        // sequence lies above AUTO_INCREMENT but not above a dropped row.
        let failure = verify_table(&TableState {
            table: "labels",
            source: &read(&[1, 30]),
            dropped: &drops(&[30], DefectId::D8),
            created: &BTreeMap::new(),
            refused: &none,
            auto_increment: 20,
            target_ids: &[1],
            next_id: 30,
        })
        .expect_err("the next id was issued before");
        assert_eq!(
            failure.checks,
            TableChecks {
                v1: CheckOutcome::Passed,
                v2: CheckOutcome::Passed,
                v3: CheckOutcome::Failed,
            }
        );
        for (outcome, text) in [
            (CheckOutcome::NotRun, "not_run"),
            (CheckOutcome::Passed, "passed"),
            (CheckOutcome::Failed, "failed"),
        ] {
            assert_eq!(outcome.as_str(), text);
        }
    }

    proptest! {
        /// A text is exempted exactly when a save would refuse it for its
        /// length.
        #[test]
        fn a_text_is_exempted_exactly_above_its_limit(text in "[ őa😀]{0,12}", max in 0usize..12) {
            let id = NonZeroU32::new(9).expect("an id");
            let chars = text.trim().chars().count();
            prop_assert_eq!(
                ExemptedRow::over_length(id, "name", &text, max),
                (chars > max).then(|| ExemptedRow {
                    key: RowKey::id(9),
                    field: "name",
                    exemption: Exemption::LengthLimit { chars, max },
                })
            );
        }

        /// The formula of data-migration.md §5.1, in arithmetic that cannot
        /// overflow.
        #[test]
        fn the_next_id_is_the_formula_of_the_specification(
            max_id in proptest::option::of(prop_oneof![1i64..2000, any::<i64>()]),
            auto_increment in prop_oneof![0u64..2000, any::<u64>()],
        ) {
            let formula = i128::from(max_id.unwrap_or(0).max(0))
                .max(i128::from(auto_increment) - 1) + 1;
            prop_assert_eq!(next_id(max_id, auto_increment).map(i128::from),
                i64::try_from(formula).ok().map(i128::from));
        }

        /// With the sequence that [`next_id`] gives, the checks pass exactly
        /// when the target holds the ids that the session read without the
        /// documented drops and the refused ones: a row that the step lost,
        /// or dropped by a resolution that §10 does not document for the
        /// table (D6 on `labels`), fails them, and so does a row too many.
        #[test]
        fn the_checks_pass_exactly_on_the_expected_ids(
            source in proptest::collection::btree_set(1i64..30, 0..20),
            dropped in proptest::collection::btree_map(
                1i64..30,
                prop_oneof![Just(DefectId::D6), Just(DefectId::D8)],
                0..5,
            ),
            refused in proptest::collection::btree_set(1i64..30, 0..5),
            auto_increment in 1u64..40,
            writes_undocumented_drops in any::<bool>(),
            change in proptest::option::of(1i64..30),
        ) {
            // `labels` documents D8's drops only.
            let documented: BTreeSet<i64> = dropped
                .iter()
                .filter(|(_, defect)| **defect == DefectId::D8)
                .map(|(id, _)| *id)
                .collect();
            let expected = &(&source - &documented) - &refused;
            // A step leaves out every row that it drops, documented or not;
            // the other target is the one the checks expect.
            let every_drop: BTreeSet<i64> = dropped.keys().copied().collect();
            let mut target = if writes_undocumented_drops {
                expected.clone()
            } else {
                &(&source - &every_drop) - &refused
            };
            // One id more or one less.
            if let Some(id) = change && !target.remove(&id) {
                target.insert(id);
            }
            let next_id = next_id(
                source.union(&target).max().copied(),
                auto_increment,
            ).expect("small");
            let target_ids: Vec<i64> = target.iter().copied().collect();
            let result = verify_table(&TableState {
                table: "labels",
                source: &SourceRows::new(labels(), source.iter().copied()),
                dropped: &dropped,
                created: &BTreeMap::new(),
                refused: &refused,
                auto_increment,
                target_ids: &target_ids,
                next_id,
            });
            prop_assert_eq!(result.is_ok(), target == expected);
            let checks = match &result {
                Ok(checks) => *checks,
                Err(failure) => failure.checks,
            };
            let outcome = |passed: bool| if passed {
                CheckOutcome::Passed
            } else {
                CheckOutcome::Failed
            };
            prop_assert_eq!(checks, TableChecks {
                v1: outcome(target.len() == expected.len()),
                v2: outcome(target == expected),
                v3: CheckOutcome::Passed,
            });
        }

        /// Beside the legacy rows, the checks expect a created row exactly
        /// when it is D2's in `authors`, under an id that MySQL never issued:
        /// above every id of the source and not below its counter (§5.1). A
        /// created row that a dry run left out is expected nowhere. A created
        /// row never has the id of a legacy one, which the primary key would
        /// refuse.
        #[test]
        fn a_created_row_is_expected_exactly_when_documented_and_new(
            source in proptest::collection::btree_set(1i64..20, 0..8),
            created in proptest::collection::btree_map(
                1i64..30,
                prop_oneof![4 => Just(DefectId::D2), 1 => Just(DefectId::D6)],
                0..3,
            ),
            refused in proptest::collection::btree_set(1i64..30, 0..4),
            auto_increment in 1u64..30,
            table in prop_oneof![4 => Just("authors"), 1 => Just("posts")],
        ) {
            let created: BTreeMap<i64, DefectId> = created
                .into_iter()
                .filter(|(id, _)| !source.contains(id))
                .collect();
            let target_ids: Vec<i64> = source
                .iter()
                .chain(created.keys())
                .filter(|id| !refused.contains(id))
                .copied()
                .collect();
            let every_one_expected = created
                .iter()
                .filter(|(id, _)| !refused.contains(id))
                .all(|(id, defect)| {
                    table == "authors"
                        && *defect == DefectId::D2
                        && source.iter().all(|legacy| legacy < id)
                        && *id >= i64::try_from(auto_increment).expect("small")
                });
            let next_id = next_id(
                source.iter().chain(created.keys()).max().copied(),
                auto_increment,
            ).expect("small");
            let authors = SourceTable::from_name("posts_authors").expect("allow-listed");
            let result = verify_table(&TableState {
                table,
                source: &SourceRows::new(authors, source.iter().copied()),
                dropped: &BTreeMap::new(),
                created: &created,
                refused: &refused,
                auto_increment,
                target_ids: &target_ids,
                next_id,
            });
            let rows = if every_one_expected {
                CheckOutcome::Passed
            } else {
                CheckOutcome::Failed
            };
            prop_assert_eq!(result.is_ok(), every_one_expected);
            prop_assert_eq!(
                result.unwrap_or_else(|failure| failure.checks),
                TableChecks { v1: rows, v2: rows, v3: CheckOutcome::Passed }
            );
        }

        /// The facts of a read hold one row per id given, and each id once.
        #[test]
        fn the_source_rows_count_every_row_read(
            ids in proptest::collection::vec(1i64..50, 0..30),
        ) {
            let rows = SourceRows::new(labels(), ids.iter().copied());
            prop_assert_eq!(rows.rows(), ids.len());
            prop_assert_eq!(rows.ids(), &ids.iter().copied().collect::<BTreeSet<i64>>());
            prop_assert_eq!(rows.table(), labels());
        }

        /// No table but the two of §10's reference counts has a drop, and
        /// each of them only its defect's.
        #[test]
        fn no_other_table_documents_a_drop(
            table in "[a-z_]{0,16}",
            // Sampled from the list itself, so a defect added to it is drawn
            // too.
            defect in proptest::sample::select(DefectId::ALL.to_vec()),
        ) {
            let listed = (table == "labels" && defect == DefectId::D8)
                || (table == "canteen_days" && defect == DefectId::D6);
            prop_assert_eq!(documents_drop(&table, defect), listed);
        }

        /// No table but `authors` has a row that a resolution creates, and it
        /// only D2's (§10's reference counts).
        #[test]
        fn no_other_table_documents_a_created_row(
            table in prop_oneof![Just("authors".to_owned()), "[a-z_]{0,16}"],
            defect in proptest::sample::select(DefectId::ALL.to_vec()),
        ) {
            let listed = table == "authors" && defect == DefectId::D2;
            prop_assert_eq!(documents_creation(&table, defect), listed);
        }

        /// V1 of a join table passes exactly when the target holds every
        /// legacy row that no rule dropped and no dry run refused, and its
        /// outcome says so either way.
        #[test]
        fn v1_of_a_join_table_passes_exactly_on_the_expected_count(
            kept in 0usize..40,
            dropped in 0usize..5,
            refused in 0usize..5,
            other in proptest::option::of(0usize..50),
        ) {
            let source = SourceTable::from_name("model_has_roles").expect("allow-listed");
            let source_rows = kept + dropped + refused;
            let mut report =
                TableReport::join("user_roles", source, source_rows, join_drops(dropped, &[]));
            report.refused = (0..refused)
                .map(|at| RowRefusal {
                    table: "user_roles",
                    key: RowKey::new(vec![
                        ("role_id", 1),
                        ("model_id", i64::try_from(at).expect("small")),
                    ]),
                    rule: TargetRule::ForeignKey {
                        constraint: "user_roles_user_id_fkey".to_owned(),
                    },
                })
                .collect();
            let target_rows = other.unwrap_or(kept);
            let result = verify_links(&report, target_rows);
            prop_assert_eq!(result.is_ok(), target_rows == kept);
            let checks = match &result {
                Ok(checks) => *checks,
                Err(failure) => failure.checks,
            };
            let outcome = if target_rows == kept {
                CheckOutcome::Passed
            } else {
                CheckOutcome::Failed
            };
            // A join table has no id, so V2 and V3 never run.
            prop_assert_eq!(checks, TableChecks { v1: outcome, ..TableChecks::default() });
        }

        /// No join table but the two of §10's reference counts has a link
        /// drop, and each of them only its defect's.
        #[test]
        fn no_other_join_table_documents_a_link_drop(
            table in prop_oneof![
                Just("post_labels".to_owned()),
                Just("canteen_day_dishes".to_owned()),
                "[a-z_]{0,20}",
            ],
            defect in proptest::sample::select(DefectId::ALL.to_vec()),
        ) {
            let listed = (table == "post_labels" && defect == DefectId::D8)
                || (table == "canteen_day_dishes" && defect == DefectId::D6);
            prop_assert_eq!(documents_link_drop(&table, defect), listed);
        }

        /// V1 of a join table with link drops passes exactly when the target
        /// holds every legacy row that no rule left out, no documented drop
        /// dropped and no dry run refused: an undocumented drop is still
        /// expected, and its failure names every undocumented defect.
        #[test]
        fn v1_of_a_join_table_takes_off_exactly_the_documented_drops(
            table in prop_oneof![
                Just("post_labels"),
                Just("canteen_day_dishes"),
                Just("user_roles"),
            ],
            left_out in 0usize..4,
            by_defect in proptest::collection::btree_map(
                proptest::sample::select(DefectId::ALL.to_vec()),
                1usize..6,
                0..3,
            ),
            kept in 0usize..30,
            other in proptest::option::of(0usize..50),
        ) {
            let drops = JoinDrops { left_out, by_defect: by_defect.clone() };
            let source_rows = kept + drops.total();
            let report = TableReport::join(table, labels(), source_rows, drops);
            prop_assert_eq!(report.dropped_rows(), source_rows - kept);
            let undocumented: usize = by_defect
                .iter()
                .filter(|(defect, _)| !documents_link_drop(table, **defect))
                .map(|(_, rows)| rows)
                .sum();
            // The rows that V1 still expects: those written, and those that
            // an undocumented drop names.
            let expected = kept + undocumented;
            let target_rows = other.unwrap_or(kept);
            match verify_links(&report, target_rows) {
                Ok(checks) => {
                    prop_assert_eq!(target_rows, expected);
                    prop_assert_eq!(checks.v1, CheckOutcome::Passed);
                }
                Err(failure) => {
                    prop_assert_ne!(target_rows, expected);
                    prop_assert_eq!(failure.checks.v1, CheckOutcome::Failed);
                    let message = failure.to_string();
                    for (defect, rows) in &by_defect {
                        let named = format!(
                            "{rows} {} dropped by {defect}",
                            if *rows == 1 { "row" } else { "rows" }
                        );
                        prop_assert_eq!(
                            message.contains(&named),
                            !documents_link_drop(table, *defect),
                            "{} in {}", named, message
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn v3_alone_says_what_it_found() {
        for (max_id, auto_increment, next_id) in
            [(Some(4), 5, 5), (Some(4), 1, 9), (None, 1, 1), (None, 7, 7)]
        {
            assert_eq!(
                verify_sequence("roles", max_id, auto_increment, next_id),
                Ok(())
            );
        }
        for (max_id, auto_increment, next_id, greatest) in [
            (Some(4), 5, 4, "4"),
            (Some(4), 1, 4, "4"),
            (Some(4), 9, 8, "4"),
            (None, 2, 1, "none"),
            (None, 0, -1, "none"),
        ] {
            assert_eq!(
                verify_sequence("roles", max_id, auto_increment, next_id),
                Err(format!(
                    "V3 failed for `roles`: its sequence gives {next_id} next, but the greatest \
                     id is {greatest} and the legacy AUTO_INCREMENT is {auto_increment}"
                ))
            );
        }
    }

    proptest! {
        // V3 passes exactly when the next id is new to both databases.
        #[test]
        fn v3_passes_exactly_for_an_id_that_neither_database_gave(
            max_id in proptest::option::of(1_i64..50),
            auto_increment in 1_u32..60,
            next_id in 1_i64..60,
        ) {
            let given = max_id.unwrap_or(0).max(i64::from(auto_increment) - 1);
            prop_assert_eq!(
                verify_sequence("roles", max_id, auto_increment.into(), next_id).is_ok(),
                next_id > given
            );
        }
    }
}
