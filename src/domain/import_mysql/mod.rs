//! The pure parts of the legacy import, the `import_mysql` task
//! (ADR 0017, docs/design/data-migration.md).
//!
//! The task in `src/tasks/import_mysql/` is the only code that touches
//! `AppContext`, the environment, the clock, the file system and the two
//! databases. It turns what it reads into plain values and hands them to the
//! functions here (ADR 0008 rules 1-3, data-migration.md §4.1):
//!
//! - [`options`]: the task's arguments (`mode`, `snapshot_at`,
//!   `resolutions`, `storage_root`, `report`, `canteen_audit_local_before`),
//!   parsed and validated into [`options::ImportOptions`], with a message that
//!   names the argument for every refusal;
//! - [`source`]: the source setting, `settings.import.source_database_url`,
//!   whose empty and `disabled` values both mean unset, and the checks that
//!   never show its value, because it holds the source password;
//! - [`source_guard`]: the refusal of a source that is not local in the
//!   `test`, `development` and `e2e` environments (ADR 0024 §4, layer 3);
//! - [`source_tables`]: the source allow-list, the 17 legacy tables the
//!   import reads, and the checked `SELECT` that is the only statement
//!   form that names one; the newsletter's subscriber list is never read
//!   (NWS-01);
//! - [`source_session`]: the statements of the locked source session
//!   (session settings, `LOCK TABLES`, the fingerprint and `AUTO_INCREMENT`
//!   queries), the columns that hold the source's timestamps, and the
//!   refusal of a `snapshot_at` earlier than the latest of them (§3.3,
//!   §4.1);
//! - [`fingerprint`]: the comparison of the source's columns with the
//!   expected legacy DDL, naming every mismatch (§3.3);
//! - [`target`]: the checks on backend3's own database before the import:
//!   `roles` and the `user_permissions` CHECK agree with the code, and every
//!   table the import writes is empty (§4.2);
//! - [`resolutions`]: the defect resolution file of data-migration.md §8.2,
//!   `data/import/resolutions.toml`: its TOML schema, parsed and validated
//!   into [`resolutions::ResolutionFile`] with a message that names the
//!   entry and the field for every problem;
//! - [`defects`]: the generic defect detector (ADR 0017 §3, ADR 0047): every
//!   instance detected from its rule on every run and paired with the
//!   resolution file's entry, whose precondition must hold; `apply` stops at
//!   the first instance or entry it cannot resolve as signed, a dry run
//!   lists them all and fails at its end;
//! - [`n7_review`]: N7's review of the legacy bodies: a body from which the
//!   normaliser's sanitiser removed what no step planned is refused, naming
//!   the row and the rules, unless an `N7-accept` entry of the resolution
//!   file accepts it; a dry run collects every refusal, `apply` stops at the
//!   first (data-migration.md §7.1 N7, §8.2; ADR 0047). Its verdicts are
//!   N7's entry policy in [`defects`] (research: DECISIONS R38 (D161));
//! - [`values`]: the global rules for legacy values (§5.3): valid UTF-8, a
//!   `tinyint(1)` of 0 or 1, an id in the legacy range, each refusal naming
//!   table, row and column;
//! - [`tables`]: what the shared table writer decides and checks: the rows
//!   that a rule of the target refuses, the exemptions from save-time rules,
//!   the next id of a sequence, the activity entry's details and the checks
//!   V1 to V3 (§4.2, §4.3, §5.1, §5.4, §10);
//! - [`files`]: V7, the files that the rows of a table name and what the
//!   report says about a missing one (§10);
//! - [`digests`]: V4, the digests: what every step expected its table to hold,
//!   column by column, against what is read back from it, the digests of the
//!   rows for the report, and the closed list of the values that the run itself
//!   makes (§10, §11.2);
//! - [`times`]: V11, the stored times read back against the legacy values:
//!   an event's start and end, a post's date after D1 and D5, and a canteen
//!   day's date and its audit values before the cut-off, give back the
//!   Budapest wall time to the second, and the other compared times their UTC
//!   instant (§10);
//! - [`accounts`]: the accounts step: the rules that the legacy accounts,
//!   roles and permissions must meet, the accounts' rows, roles and grants,
//!   and V10 (§6.12-§6.15, §10);
//! - [`authors`]: the authors step's row (§6.4), and the generic author that
//!   D2 may add;
//! - [`bodies`]: the bodies of the posts and the pages (§7): D4 and N7 as
//!   rules of the detector, the refusal and the exemption of a body, and what
//!   the report and the sign-off sheet say about each;
//! - [`body_checks`]: V5, every stored body read back and compared with the
//!   legacy one by its bytes, its tree, its text, its character references and
//!   its no-break spaces, with the only differences that §10 allows, V6's
//!   counts over it, and what a failure says, never with a word of a body;
//! - [`legacy_markup`]: V6, the forms of legacy markup that no stored body may
//!   still hold, counted in the parsed body (§10);
//! - [`body_diffs`]: the files with the diffs of the changed bodies, the one
//!   part of a report that shows whole bodies, and the bound on each (§11.3);
//! - [`canteen`]: the canteen steps' rows: the dishes, with their course
//!   code (§6.6), the days, with the date as its Budapest midnight and the
//!   audit values read by `canteen_audit_local_before` (§5.2, §6.7), the
//!   days' dishes positioned by course, then id (§6.8), D7, the days with
//!   fewer than two dishes, imported unchanged and listed (§8.1), and the
//!   source's side of V11;
//! - [`checks`]: the result of every check V1 to V12 and V15 in one place, for
//!   the Summary part of the report (§10, §11.3);
//! - [`colleagues`]: the colleagues step's row and its category code (§6.5);
//! - [`compare`]: V12, the comparison of the reports of two runs, for the task
//!   `compare_import_reports`: the rows that differ, by table and id, and the
//!   other members that do, never a value (§10, §11.2, §11.3);
//! - [`events`]: the events step's row: the start and the end converted
//!   from Budapest wall time to instants, and the source's side of V11 (§6.9);
//! - [`inline_images`]: what the report says of the files that the bodies'
//!   inline images become, and what stops the run when something else is
//!   under one's path (§7.1 N4, §10 V7);
//! - [`invariants`]: V8, the invariants of the imported data that explicit
//!   queries ask the target after the last table (§10);
//! - [`labels`]: the labels step's row (§6.2), D8, and the labels on the
//!   posts after its merges (§6.3);
//! - [`media_addresses`]: V15, the address that the public API gives each
//!   picture and file, held to the one that backend2 made of the legacy row
//!   (§10, public-api.md §16.4);
//! - [`menu_items`]: the menu step's rules (§6.11): the checks of the whole
//!   menu, the served order with D9, the row, the report's Menu part, V9 and
//!   the source's side of V11;
//! - [`pages`]: the pages step's row (§6.10): the assertions on the columns
//!   that the import drops, the internal note, a slug that is no address or
//!   that two pages share, D10, the pages linked from nowhere, which the
//!   editors may import as hidden (§8.1), and the source's side of V11;
//! - [`posts`]: the posts step's row: the gallery, the date, the preview
//!   token, the title without a tag and the exemptions of a legacy post
//!   (§6.1);
//! - [`post_dates`]: D1 and D5, the defects of a legacy post's date (§8.1),
//!   as rules of the detector, and the day that the posts step writes once
//!   they are decided;
//! - [`published_posts`]: D2 and D3, the published posts without an author
//!   or an index image (§8.1), as rules of the detector, and the author that
//!   the posts step writes once D2 is decided;
//! - [`report`]: the run report's `summary.json` and its Markdown skeleton
//!   (data-migration.md §11.3), from the instants the task read from the app
//!   clock, with the source session's, the defect detectors' and the table
//!   steps' parts, and the end of a run that collected problems;
//! - [`shapes`]: the Shapes part of the report: how often each known data
//!   shape of ADR 0019 §2 occurs in the source, the rows that take a fallback
//!   branch of a transform, and those of a form that §6 does not describe
//!   (§11.3);
//! - [`signoff`]: the editors' sign-off sheet, `signoff.md`, an extract of
//!   the Defects part with ids, public paths and proposed resolutions only,
//!   and the two lists of the bodies, with ids, public paths and numbers
//!   (data-migration.md §8.2);
//! - [`not_migrated`]: the legacy tables that are not migrated, with their
//!   reasons (data-migration.md §9.1).
//!
//! These modules are compiled in every build, with or without the
//! `import-mysql` feature: they hold no MySQL code, and the typed settings
//! (`src/settings.rs`) read the source setting in every build. The PR that
//! removes the importer (data-migration.md §13 item 9) removes them with the
//! task.

pub mod accounts;
pub mod authors;
pub mod bodies;
pub mod body_checks;
pub mod body_diffs;
pub mod canteen;
pub mod checks;
pub mod colleagues;
pub mod compare;
pub mod defects;
pub mod digests;
pub mod events;
pub mod files;
pub mod fingerprint;
pub mod inline_images;
pub mod invariants;
pub mod labels;
pub mod legacy_markup;
pub mod media_addresses;
pub mod menu_items;
pub mod n7_review;
pub mod not_migrated;
pub mod options;
pub mod pages;
pub mod post_dates;
pub mod posts;
pub mod published_posts;
pub mod report;
pub mod resolutions;
pub mod shapes;
pub mod signoff;
pub mod source;
pub mod source_guard;
pub mod source_session;
pub mod source_tables;
pub mod tables;
pub mod target;
pub mod times;
pub mod values;
