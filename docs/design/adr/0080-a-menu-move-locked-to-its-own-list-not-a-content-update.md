# 0080. A menu move locked to its own list, not a content update

- Status: Amended by [0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md) (2026-12-18)
- Decision questions: none: records the maintainer's answers of 2026-12-11 to items D261 and D262 of the third decision register (research: DECISIONS R57 (D261, D262)), on how a move of a menu item among its siblings locks the menu items, and on what it writes to the history. D261: "Keep it as built". D262: "Keep it as built". It amends the Move row of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3, and [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2 and §4 for that one step.

## Context

| Fact | Source |
|---|---|
| A move is "One transaction: lock the live menu rows (`SELECT … FOR UPDATE`; the table holds 23 rows), validate, remove the item from its old sibling list, insert it at `index` (clamped to the list), renumber both lists, write the activity log, return the whole tree." | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3 |
| A move of an item among its siblings changes only their `position`. The index that keeps the positions unique, `menu_items_live_sibling_position`, is partial (`WHERE deleted_at IS NULL`). | ADR 0018 §3.1, §3.3 |
| PostgreSQL takes `FOR UPDATE` for an `UPDATE` only when it changes a column that has "a unique index on them that can be used in a foreign key (so partial indexes and expressional indexes are not considered)". Every other `UPDATE` takes `FOR NO KEY UPDATE`. `FOR KEY SHARE` conflicts only with `FOR UPDATE`. | PostgreSQL 18 documentation, §13.3.2 "Row-Level Locks", Table 13.3 |
| A create of a menu item first takes `LOCK TABLE menu_items IN SHARE ROW EXCLUSIVE MODE`, which waits for the writes of menu items in progress. Its insert then takes the parent's row `FOR KEY SHARE` for the foreign key of `parent_id`. | `models::menu_items` (`Model::create`); Verseghy/website_backend3#453 |
| With `FOR UPDATE`, a move of a list and a create under one of the list's items can each wait for the other. The move holds the parent row that the create's foreign key needs, and the create holds the table lock that the move's `UPDATE` waits for. PostgreSQL then ends one of the two with a deadlock error. | found in the review of the move; research: third decision register D261 |
| `updated_at` is set "on every update, restore and relation change; not on the account-event writes of section 4", and `updated_by` names the acting user of the same writes. "Every create and update writes one revision in the same database transaction." | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4 |
| A menu item's revision holds its name, kind, page and link, the fields of its form and of its „Előzmények” panel. It holds no parent and no position: an edit never moves an item. | ADR 0011 §4; ADR 0018 §3.3; `domain::menu::MenuItemRevision` |
| An update, an image upload of an existing record and a single state step of a record state the version that they are based on, the record's `updated_at`, and one based on another version than the stored one is refused with `409 record_changed`. The steps of the trash and the bulk steps of a list state none: "no form prepares them, and their result does not depend on the values that a form shows". | [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1 to §4 |
| The precedent for a step that writes an activity entry but no revision, and leaves `updated_at` and `updated_by` alone, is a draft's new preview link. | [ADR 0068](0068-a-draft-s-new-preview-link-not-a-content-update.md) |

The move of a menu item among its siblings, „Fel” and „Le” on the tree screen (parity MENU-03), was built with a narrower lock than ADR 0018 §3.3 names, and with a history that ADR 0011 §2 does not state.

The maintainer answered on 2026-12-11, both times with the recommended option:

- **D261**, "ADR 0018 §3.3 says a move of a menu item locks the live menu rows with SELECT … FOR UPDATE. The move is built with a narrower lock. Keep it as built, with a short ADR amending ADR 0018 §3.3?": "Keep it as built" (research: DECISIONS R57 (D261)). The recommendation's reason: it keeps two moves of one list in order, which is what the lock is for, without the deadlock that the wider lock brings.
- **D262**, "A move of a menu item writes one „Átrendezés” (reorder) entry to the activity log, but no revision, and it leaves the item's last-changed time, editor and version as they were. ADR 0011 §2 says the last-changed time is set on every update. Keep it as built, with a short ADR for the exception?": "Keep it as built" (research: DECISIONS R57 (D262)). The recommendation's reason: a move changes no field that the form edits, so refusing an open form because of it would only cost the editor a re-read, and the activity log already shows who moved what and when.

## Decision

### 1. A move locks only the live items of its own list

- **The transaction.** A move of a menu item among its siblings, `POST /api/admin/menu-items/{id}/move` (ADR 0018 §3.3), runs in one transaction at `READ COMMITTED`, whatever the database's default (`models::menu_items::begin_move`).
- **The lock.** Before it reads the positions, the move locks the live items of the list that it reorders, the live children of the item's parent or the live top-level items, with `SELECT … FOR NO KEY UPDATE`, in the order of their ids. It locks no other menu item and takes no table lock.
- **Two moves of one list** wait for each other, so the positions stay `0..n-1` and both moves count. The second one reads the positions that the first one committed, because under `READ COMMITTED` a row lock that waited returns the row's newest version; under `REPEATABLE READ` it would fail with a serialization error instead. Both lock in the order of the ids, so they never wait in a cycle.
- **A create** under an item of the list goes through. `FOR NO KEY UPDATE` is the lock that the move's own `UPDATE` of `position` takes, because the sibling index is partial, and it does not conflict with the `FOR KEY SHARE` of the create's foreign key. A create that commits while a move waits adds its item after the move's list, at a position above it, so the positions stay unique.
- **An edit** locks only its own row (ADR 0064 §3), so it waits for a move or a move waits for it, never both. A table lock would break that: an edit that holds its row and then waits for the table lock with its `UPDATE` would wait for the move, and the move for the edit's row.
- **A move to another parent** is not built yet (`422 menu.parent_change_unsupported`), and this ADR does not decide it: it stays under ADR 0018 §3.3 and ADR 0011 §2 and §4 as they are written. It reorders two lists and checks the depth of ADR 0018 §3.2 across them, so the slice that builds it proposes its locks and its history in the light of this section and section 2, and asks the maintainer before it departs from those texts (ADR 0001 §6).

### 2. A move is no content update

- **What it writes.** A move changes the `position` of the items of its list and no other column. In the same transaction it writes one `reorder` activity entry for the moved item: the actor, the instant, the item's name as its label (ADR 0011 §5) and the request id, with no `details` and no `revision_id`. The siblings that move with it get no entry of their own.
- **No revision.** The place of an item is none of its fields: its revision holds what its form edits and its „Előzmények” panel shows (Context). A revision written for a move would repeat the one before it.
- **The audit columns stay.** `updated_at` and `updated_by` stay as they were, on the moved item and on every sibling, and so does the version of ADR 0064.
- **A move that changes no position** writes nothing, not even the entry, as when the item is moved to its own place or its index is clamped to it.
- **It makes no open form stale.** A form of the item or of a sibling that was read before the move saves on the version that it read; the move does not make it "changed by someone else". The move itself states no version. It changes no field that a form shows, and it is none of the writes that ADR 0064 §2 lists (an update, an image upload of an existing record, a single state step). Like the steps of ADR 0064 §4, no form prepares it, and its result does not depend on the values that a form shows. Two moves of one list wait for each other and both count (section 1).

### 3. What this amends

| Text | Change |
|---|---|
| ADR 0018 §3.3, the Move row: "lock the live menu rows (`SELECT … FOR UPDATE`; the table holds 23 rows)", and the step "BEGIN, lock live menu rows" of the diagram under it | A move among the siblings runs at `READ COMMITTED` and locks only the live items of its own list, `FOR NO KEY UPDATE`, in the order of their ids (section 1). |
| ADR 0011 §2, the `updated_at` row: "set on every update, restore and relation change; not on the account-event writes of section 4", and the `updated_by` row with it | Not on the move of a menu item among its siblings either (section 2). |
| ADR 0011 §4, "When": "Every create and update writes one revision in the same database transaction." | The move of a menu item among its siblings writes none; its `reorder` entry records it (section 2). |

Everything else in ADR 0011 and in ADR 0018 §3.3 holds: a move is one transaction that clamps the index, renumbers in two steps, writes the activity log and answers the whole tree, and every menu operation requires `edit menu`. A move to another parent stays under both as they are written (section 1). ADR 0064 needs no change: a move is none of the writes that its §2 lists.

## Consequences

- Positive: two moves of one list stay in order, without the deadlock that `FOR UPDATE` would bring with a create. A move never makes an open form refuse its save, and an item's revisions and its „last changed” time show only changes of its content.
- Negative: an item's „last changed” time and author do not show a move. The activity log does, with the account and the instant. A sibling that moved with the item has no entry of its own; its new place shows in the tree and through the moved item's entry.
- Follow-up work: a move to another parent stays under ADR 0018 §3.3 and ADR 0011 §2 and §4 as they are written. The slice that adds it proposes its locks and what it writes in the light of sections 1 and 2, and asks the maintainer before it departs from those texts.
- What must be true in code and tests:
  - the move's transaction is `READ COMMITTED` whatever the database's default, and it locks the live items of its list `FOR NO KEY UPDATE`, in the order of their ids, before it reads their positions;
  - two moves of one list at the same moment both commit, the second on the positions that the first committed; an edit that holds the moved item's row, and a create under an item of the moved list, each commit beside a move, without a deadlock;
  - a move changes no column but `position` and no row outside its list, writes no revision and exactly one `reorder` entry for the moved item, without `details` and `revision_id`, and a move that changes no position writes nothing;
  - `updated_at` and `updated_by` of every menu item are the same after a move as before it.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Lock with `FOR UPDATE`, as ADR 0018 §3.3 says | research: DECISIONS R57 (D261) | Not chosen: "Keep it as built". A create under an item of the moved list could deadlock with the move, and one of the two would fail, unless a retry or a refusal for that case were added. |
| Also set the last-changed time and editor | research: DECISIONS R57 (D262) | Not chosen: "Keep it as built". An open form of the item would be refused as changed when it is saved after a move, and would have to be read again, for a change that is not the item's content. |
| Also set them and write a revision | research: DECISIONS R57 (D262) | Not chosen: "Keep it as built". The „Előzmények” panel would show a version for every move, with the position as a field that no form edits. |

## References

- research: DECISIONS R57 (D261, D262)
- Amends: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1 to §4; [ADR 0068](0068-a-draft-s-new-preview-link-not-a-content-update.md); PostgreSQL 18 documentation, §13.3.2 "Row-Level Locks"; Verseghy/website_backend3#453, Verseghy/website_backend3#460; [parity.md](../parity.md) MENU-03
