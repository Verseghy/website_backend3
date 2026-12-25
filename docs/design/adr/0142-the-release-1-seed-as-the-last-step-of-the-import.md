# 0142. The release-1 seed as the last step of the import

- Status: Accepted (2026-12-25)
- Decision questions: Q1 (end of the Context), on the rules of the task that writes the release-1 seed of [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5. The task was built as proposed here while the question was open. The maintainer answered it on 2026-12-25 with the recommended option, as item D423 of the third decision register (research: DECISIONS R91 (D423)); the answer stands under the question. What the task writes, and where that comes from, had been answered before: an agent prepares the seed files from a pinned commit of the public site and the maintainer reviews them, and the pictures of the partner banners are committed here, listed as other organisations' marks (research: DECISIONS R9 (D17, D18)). That review was on 2026-12-25 too (R91 (D420, D421)).

## Context

| Fact | Source |
|---|---|
| The cut-over writes the three current partner banners, the site settings and one Diáktoll issue, because the site must look unchanged on the day that it switches. No notice is written. | [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5 |
| The import does not write these four tables. | [data-migration.md](../data-migration.md) §1 |
| Several guards wait for `import` entries of the activity log: `create_account` and the media trash's clean-up for any of them, the sitemap's worker for those of `posts` and `pages`, the orphan sweep for those of a folder's tables. | `AGENTS.md`, "The pre-import invariant"; [ADR 0136](0136-no-sitemap-before-the-import-of-the-posts-and-pages.md) |
| Every write of an editor's save records its revision and its activity entry in the same transaction, and no activity entry is ever removed. | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5 |
| `compare_import_reports` compares everything in the `summary.json` of two import runs, but for what describes the run itself. | [data-migration.md](../data-migration.md) §11.4 |

**Q1. Are the five rules below right as built?** ADR 0019 §5 names the content, and neither it nor an answer says how the task tells that the import has run, that nobody has worked on the tables, and that it has run before. *Recommended: yes.* They refuse in every case of doubt, so a wrong refusal costs a look at the tables or a database recreated before the go-live, and never an editor's work.

The maintainer answered on 2026-12-25: "Yes, as built" (research: DECISIONS R91 (D423)).

## Decision

The task `seed_release1` writes the seed, right after the import, from the files of `data/seed/release1/`. `src/domain/release1_seed.rs` and `src/tasks/seed_release1.rs` say how it works; this ADR holds what a later change must not undo.

### 1. It runs only after the import, in every environment

The task asks the activity log for the `import` entry of **every** table that the import writes, and names the ones that have none. `create_account` is content with any `import` entry, and asks only outside the local environments. That would be too little here, because the seed writes `import` entries itself: an entry of its own could then pass for the import's. There is no argument to skip the check.

The seed's tables and the import's have none in common, so its entries open no guard that names tables. The guards that wait for any `import` entry are open already when it may run.

### 2. It writes over nobody's work

For each of its three tables it looks at the rows, the trashed ones included, and at the activity log, while no other session can write to them:

- no row and no entry: the table is untouched;
- the seed's rows alone, in its order, and the seed's own entry alone: the seed is there;
- anything else, and any row of `notices`: it refuses, names the table and changes nothing.

It writes when all three are untouched, and has nothing to do when the seed is in all three. The rows alone would not be enough: an editor who only moved the banners left the same texts, and one who deleted a banner for good must not find it again.

### 3. Its rows are the importer's

The rows go through the checks and the models of an editor's save, by the actor `Import`. A record's revision has the reason `import`, and the log gets one `import` entry per table and none per record, as after the import. So the models of the three kinds of record write the entry of a save only when the actor is not the import (`revisions::record_save_or_seed`). These records never were in the old admin, so the admin's text for the reason `import` says that they come from the old site („Importálás a régi honlapról”), which is true of the import's rows too.

### 4. The pictures are the reviewed files, byte for byte

The task stores them in a folder of their own of the media library, by a hard link that never replaces what is there. No optimiser touches them, so the committed SHA-256 describes the served file. The same bytes in that place are taken as they are; anything else there refuses the run. They are stored before the rows, so no committed row names a picture that is not there. A failed run rolls back every row and leaves its pictures, which the next run finds.

### 5. Its report is a file of its own

It writes `release1-seed.json` into the import's report directory, with counts and the digest of the seed file. The rehearsal has two such directories, so the task takes only one whose `summary.json` is the report of an `apply` run that ended well, and refuses any other before it writes anything. It does not touch the import's `summary.json`: that file is complete once it is written, and the comparison of two import runs must compare what the import wrote. The report is written only after the commit, so its presence says that the seed is in place.

## Consequences

**Positive**

- The nightly rehearsal and the window run the same command, and a run that was cut off is mended by running it again.
- The seed cannot store what the admin would refuse, because it passes the same checks.
- An editor's work after the go-live is safe from a run by mistake.

**Negative**

- A corrected seed file does not reach a database that has the seed already. Before the go-live the database is recreated and the import runs again; after it, an editor corrects the record in the admin. The uploads volume is not recreated with the database and keeps the pictures of every earlier run, so a changed picture needs a new file name: the task refuses other bytes under the old one (`data/seed/release1/README.md`, "When it changes").
- The repository holds three pictures that are not under its licence.
- The library may keep up to three pictures that no row names after a failed run that nobody repeats. They are ordinary files of the media library, and an editor can delete them there.
- The task builds on the importer's modules and reads its report, and it has no use after the go-live, but it is in every build and not behind the `import-mysql` feature. So the PR that removes the importer removes it by name, with what only it uses and with the seed files ([data-migration.md](../data-migration.md) §13 item 9).

**What must be true in code and tests**

- The public API answers after a run exactly what the site shows today, and a second run changes no row and no file (`tests/tasks/seed_release1.rs`).
- Every refusal leaves the whole database and every file as they were, and so does a run that fails at its last write, but for the pictures (the same file).
- The seed's tables are none that the import or the sitemap's guard names (`src/domain/release1_seed.rs`).
- The committed files pass the task's own reading, and the pictures are the reviewed ones (`tests/image_data/`).

## Alternatives considered

- **Let the import write the rows.** Rejected: the import carries the legacy data over and checks each row against its source, which these rows do not have.
- **Enter the content in the new admin before the promotion.** Rejected in [cutover.md](../cutover.md): it would cross the point of no return and break the rule of no hand edits.
- **A migration.** Rejected: it would run before the import, in every environment, and could store no picture.
- **Put the counts into the import's `summary.json`.** Rejected: section 5.
- **Write whatever is missing, record by record.** Rejected: the task could not tell a record that an editor deleted from one that was never written.

## References

- research: DECISIONS R9 (D17, D18), R91 (D420, D421, D423)
- [data-migration.md](../data-migration.md) §13; [cutover.md](../cutover.md) §4 (P14), §5.2, §6, §7 (G2)
