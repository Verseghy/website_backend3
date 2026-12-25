# 0139. A broken menu item listed in a dry run of the import

- Status: Accepted (2026-12-24)
- Decision questions: none: records the maintainer's answer of 2026-12-24 to item D402 of the third decision register (research: DECISIONS R89 (D402)), on what a dry run of the legacy import does with a menu item that points at nothing: "Skip the item, list it and go on". It amends, for a dry run only, point 5 of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6, and, for the menu items without a position (D9) alone, the first and second bullets of [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3. It also records the answer to item D403, which confirms a reading of the same section of ADR 0018.

## Context

| Fact | Source |
|---|---|
| "Pre-checks stop the import with a report on any dangling `parent_id`, any depth above 2, any `page_link` without an existing page, or a `link` on a `page_link`." | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6, point 5 |
| A dry run reports a row that a target rule refuses "with its table, row id and rule, and goes on without it", and fails at its end. | [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §2, which is newer and does not name ADR 0018 |
| Constraints of the target refuse a missing parent, a missing page and a `link` on a `page_link`. | `menu_items` in `migration/` |
| The sign-off sheet holds "per defect, the row ids, the paths to open on the live site […] and the proposed resolution of each instance". For D9 an instance is a level of the menu, and its resolution is the order of the items there that have no position. | ADR 0047 §3; [data-migration.md](../data-migration.md) §8.1 |
| As built, the import took ADR 0018 at its word in both modes and stopped before its first table. So one item whose page was gone left that night's report without a table, a defect or a line on the sign-off sheet. | [data-migration.md](../data-migration.md) §6.11 before this ADR |
| It also stopped in both modes at two items of one parent with the same `lft`, which ADR 0018 does not name: MySQL serves them in an order that no document pins. | data-migration.md §6.11 |

The maintainer answered both questions on 2026-12-24, each with the recommended option (research: DECISIONS R89 (D402, D403)). The register's questions, the answers, the consequences that it gave for those options, and their reasons:

- **D402**, "When a menu item of the old site points at a page or a parent that no longer exists, should the nightly rehearsal stop at once, or skip that item and go on?": "Skip the item, list it and go on". Its consequence: "One night shows every fault, as with all other tables. The rehearsal still ends as failed until the item is fixed in the old admin. A small change to the import and a short new ADR." The reason: "The weeks before the move are when the report matters most, and one deleted page should not cost a whole night's report." The question's context names three faults, "a missing page, a missing parent, or a page item that also has a link", and says that the real import stops at the first fault in both cases.
- **D403**, "May the import stop when two items of one menu group have the same place number in the old database?": "Yes, stop and name them, as built". Its consequence: "Nothing to do. If it ever happens, somebody moves one of the items in the old admin, which gives both a new number." The reason: "The case should never happen, and a wrong order that nobody notices is worse than a stop that names the items."

## Decision

1. **In a dry run, a missing parent, a missing page and a page item with a link refuse their row alone.** The run lists the item in the report with the table, its id and the rule, leaves it out, goes on with every other row and table, and fails at its end, as ADR 0047 §2 has it for every row that a target rule refuses. The rule is the constraint that would refuse the row:

   | Fault | Rule in the report |
   |---|---|
   | the parent does not exist | `FOREIGN KEY menu_items_parent_id_fkey` |
   | a `page_link` whose page the source does not have | `FOREIGN KEY menu_items_page_id_fkey` |
   | a `page_link` without a page | `CHECK menu_items_page_link_has_page` |
   | a `page_link` that also has a `link`, an empty one included | `CHECK menu_items_other_kinds_have_link` |

2. **The items under a refused item are refused with it,** each listed with its own id under the parent's foreign key, because their parent is not there. The same holds for an item whose page a dry run left out, under the page's foreign key. No item goes missing from the report.
3. **The other items keep their order.** The items that are written stand at `0..n-1` in their list, in the served order and without a gap. V9 compares them with the served order less the items that were left out.
4. **D9 stays as it is, but for what the editors are asked to sign.** A `[[menu_unpositioned]]` entry is still compared with every unpositioned item that the source has in its level, and the report still shows that whole list as the source value. The sign-off sheet names no refused item, whatever rule refused it, neither among the rows of a level nor in the proposed order, also where a valid entry covers the level. The order that the report proposes leaves these items out too. A level of which nothing is left has no row on the sheet.
5. **`apply` does not change.** It stops before its first table, as ADR 0018 has it, and names every item with one of the three faults, under the rule and with the constraint of point 1. It writes no row and no file.
6. **What stops both modes, before the first table, with every such item named:** a depth above 2, as ADR 0018 has it; a `deleted_at` that is not NULL and an item that is its own parent or stands under itself, as built; and two items of one parent with the same `lft`, which D403 confirms.

### What this amends

| Amended text | Change |
|---|---|
| [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6, point 5: "Pre-checks stop the import with a report on any dangling `parent_id`, any depth above 2, any `page_link` without an existing page, or a `link` on a `page_link`." | In a dry run, only the depth above 2 stops the import. The other three refuse their row alone: points 1 to 3. In `apply` all four stop it, as before: point 5. |
| [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3, the first bullet, on the report's Defects part: "the resolution the import proposes (the valid entry's, otherwise the defect's default, or none where the source value is kept)" | For D9, that order less the refused items: point 4. |
| ADR 0047 §3, the second bullet, on the sign-off sheet: "per defect, the row ids, the paths to open on the live site (`/posts/<id>`, `/information/<slug>`) and the proposed resolution of each instance (the entry's where a valid entry covers it, otherwise the default)" | For D9, the ids, the paths and the order less the refused items, and no row for a level of which nothing is left: point 4. |

Everything else in both ADRs holds.

## Consequences

- Positive: one night's report shows every fault of the menu beside those of all other tables, and the sign-off sheet of that night has the cases of all other defects.
- Negative: D9 can be signed only from the sheet of a run that refused no menu item without a position. While one is refused, for its own fault or for that of the page it links, the order of its level on the sheet is shorter than the source's list, and an entry made from it would not hold on the next run, which compares it with the whole list. The sheet does not say so, and where all such items of the menu are refused it says of D9 that the import found no case. The run has failed then, and its report lists the refused items.
- Follow-up work, in this ADR's PR: the Status lines of ADR 0018 and ADR 0047, both ADR indexes, the overview's ADR paragraph, [data-migration.md](../data-migration.md) §4.2, §6.11, §8.1, §8.2, §11.1 and §11.3, and `AGENTS.md`.
- What must be true in code and tests:
  - over a synthetic source, a dry run with each fault lists the item and the one under it, writes every other row and fails at its end, and `apply` stops before its first table and names the item (`tests/tasks/import_menu_items.rs`);
  - all faults of one night are in the report, and an item whose page the pages step refused leaves no gap in its level and is not on the sheet (the same file);
  - each stop of point 6 stops both modes before the first table (the same file);
  - whatever items are broken, the others keep their order without a gap, no item is lost between the written and the refused ones, and `apply` names exactly the items with one of the three faults (the property tests in `src/domain/import_mysql/menu_items.rs`);
  - the constraints that point 1 names exist in the database under those names (`tests/tasks/import_menu_items.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Stop at once, as built | ADR 0018 §3.6 as written; third decision register D402 | Not chosen: "Skip the item, list it and go on". That night's report would be empty, and other faults would show only after somebody had fixed the item and another night had passed. |
| Two items with the same `lft`: take the lower id first | third decision register D403 | Not chosen: "Yes, stop and name them, as built". The menu could then stand in an order that nobody chose or noticed. |

## References

- research: DECISIONS R89 (D402, D403), the answers of 2026-12-24; research: third decision register D402 and D403 (the questions, their context and the options)
- Amends: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.6; [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3, for D9
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); ADR 0047 §1, §2 (what each mode does with a refused row); [data-migration.md](../data-migration.md) §4.2, §6.11, §8.1 (D9), §8.2, §10 (V9)
