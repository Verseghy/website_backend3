# 0138. The pages on the two lists of the sign-off sheet

- Status: Accepted (2026-12-24)
- Decision questions: none: records the maintainer's answer of 2026-12-24 to item D400 of the third decision register (research: DECISIONS R88 (D400)), on whether the two lists at the end of the editors' sign-off sheet name the pages too: "Yes, list the pages too". It amends sections 1 and 2 of [ADR 0114](0114-two-lists-of-the-posts-bodies-on-the-sign-off-sheet.md).

## Context

| Fact | Source |
|---|---|
| The sheet, `signoff.md`, ends with two lists for the corrections that the editors make in the current admin before the final dump: the posts whose body still names the dead host, and the posts with images without alternative text. | [ADR 0114](0114-two-lists-of-the-posts-bodies-on-the-sign-off-sheet.md) §1 |
| "The bodies of the pages are not on the lists: the step that imports them brings its own question if it needs one." | ADR 0114 §1 |
| That step came later. It counts both cases for the pages as for the posts, but only in the run report, which stays private, so an editor never sees them. | [data-migration.md](../data-migration.md) §6.10, §7.2, §8.2 |

The maintainer answered on 2026-12-24, with the recommended option (research: DECISIONS R88 (D400)). The register's question, the answer, the consequence that it gave for that option, and its reason:

- **D400**, "Should the sign-off sheet also list the pages with dead addresses and with pictures that have no description?": "Yes, list the pages too". Its consequence: "The same two lists, each with a second table for pages. A small part to build, and a short new ADR." The reason: "Pages stay online for years, so a dead address there matters more than in an old post. There are only 39 of them, so the list is short."

## Decision

1. **Each of the two lists has a second table, for the pages,** after the one for the posts. A heading above each names it: „Bejegyzések” and „Oldalak”. The text above the tables speaks of both. The one above the images also says when the new admin asks for a missing text: at the next change of the body, as [ADR 0129](0129-an-old-picture-needs-its-alt-text-once-the-body-is-changed.md) decided for posts and pages, and no longer "at the next save".
2. **A page is on a list by the rule for a post** (ADR 0114 §1): its normalised body decides, the place of an image counts the images that the import keeps, no cell holds content, and nothing asks for an approval.
3. **The cells of a page** are its id, its path `/information/<slug>`, or `-` for a slug that is no address, and the numbers of the list. A page that a `[[page_hidden]]` entry hides (D10) shows its path like any other. The column says what to open on the live site, and that site serves every page until the cut-over; a draft of a post has `-` because the live site has no page for it.
4. **A table without a row says so,** and a run that stopped before it had normalised the pages' bodies has no table of the pages, as one that stopped before the posts' has no list. The sheet then says above the defects that the run stopped, and never that no page is on a list.

### What this amends

| Amended text of ADR 0114 | Change |
|---|---|
| §1: "one table row per post in the order of the ids, or a sentence that there is none. A run that stopped earlier has no list.", and the table's "A post is on it when" and "Its cells" | The same for the pages, in a table of their own: points 1 to 4. |
| §1, "No content": "The types behind the lists (`BodyLists`, `DeadHostPost` and `ImagesPost` in `src/domain/import_mysql/signoff.rs`) hold ids, a published flag and numbers only." | The types are `BodyLists`, `ListedBodies`, `DeadHostBody` and `ImagesBody`; they hold ids, public paths and numbers only. |
| §1: "The bodies of the pages are not on the lists: the step that imports them brings its own question if it needs one." | No longer holds: points 1 and 2. |
| §2, both rows, on ADR 0047 §3: "the two lists of the posts' bodies" | "the two lists of the posts' and the pages' bodies". |

Everything else in ADR 0114 holds.

## Consequences

- Positive: the editors see the pages' cases on the sheet that they already receive, and nobody has to pass them on from the private report.
- Negative: the sheet gets longer, by at most one row per page in each list.
- Follow-up work, in this ADR's PR: the Status line of ADR 0114, both ADR indexes, the overview's ADR paragraph, [data-migration.md](../data-migration.md) §7.2, §8.2 and §13 item 4, `AGENTS.md` and the project skill.
- What must be true in code and tests:
  - the property test of ADR 0114 holds the rows of both tables to an id, the row's own path or `-`, and numbers, and finds no table of the pages for a run that did not get to them (`the_lists_of_the_bodies_hold_ids_and_numbers_only` in `src/domain/import_mysql/signoff.rs`);
  - a whole run over synthetic rows shows the same numbers on the sheet as in the report, the path of a hidden page, and, when it stops between the posts and the pages, no table of the pages (`tests/tasks/import_pages.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Posts only | ADR 0114 §1 as written; third decision register D400 | Not chosen: "Yes, list the pages too". The maintainer would have to tell the editors about the pages from the private report, and after the move the new admin marks a picture without a description, but not a dead address. |

## References

- research: DECISIONS R88 (D400), the answer of 2026-12-24; research: third decision register D400 (the question, its context and the options)
- Amends: [ADR 0114](0114-two-lists-of-the-posts-bodies-on-the-sign-off-sheet.md) §1 and §2
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3 (the fields of the sheet); [ADR 0129](0129-an-old-picture-needs-its-alt-text-once-the-body-is-changed.md) (which saves wait for a missing alternative text); [data-migration.md](../data-migration.md) §7.1, §8.1 (D10), §8.2
