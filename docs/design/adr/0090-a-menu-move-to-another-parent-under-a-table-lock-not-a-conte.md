# 0090. A menu move to another parent under a table lock, not a content update

- Status: Proposed (2026-12-18)
- Decision questions: Q1, Q2 and Q3 (end of the Context), on what [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §1 leaves to the slice that builds the move of a menu item to another parent: its lock, its history, and where a move among siblings goes whose item such a move took meanwhile. Until the maintainer answers, it stays Proposed ([ADR 0001](0001-record-architecture-decisions.md) §6). Accepted, it would amend the Move row of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3, as ADR 0080 gives it, and [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2 and §4 for that one step.

## Context

| Fact | Source |
|---|---|
| A move is "One transaction: lock the live menu rows (`SELECT … FOR UPDATE`; the table holds 23 rows), validate, remove the item from its old sibling list, insert it at `index` (clamped to the list), renumber both lists, write the activity log, return the whole tree." | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3 |
| A new parent "exists, is not trashed, is not the item itself and not one of its descendants", and "`depth(new parent) + height(moved subtree) ≤ MENU_MAX_DEPTH`", with `MENU_MAX_DEPTH = 2`. | ADR 0018 §3.2 |
| "A move to another parent is not built yet (`422 menu.parent_change_unsupported`), and this ADR does not decide it: it stays under ADR 0018 §3.3 and ADR 0011 §2 and §4 as they are written. It reorders two lists and checks the depth of ADR 0018 §3.2 across them, so the slice that builds it proposes its locks and its history in the light of this section and section 2, and asks the maintainer before it departs from those texts (ADR 0001 §6)." | [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §1 |
| A move among the siblings locks only the live items of its own list, `FOR NO KEY UPDATE`, in the order of their ids, at `READ COMMITTED`, and writes one `reorder` entry, no revision, and leaves `updated_at`, `updated_by` and the version alone. | ADR 0080 §1, §2 |
| A create of a menu item first takes `LOCK TABLE menu_items IN SHARE ROW EXCLUSIVE MODE`, and its insert then takes the parent's row `FOR KEY SHARE` for the foreign key of `parent_id`. An edit locks its own row before its `UPDATE` (ADR 0064 §3). | `models::menu_items` (`Model::create`, `ActiveModel::edit`) |
| The depth rule reads more than the two lists that a move renumbers: the depth of the new parent, which its ancestors give, and the height of the moved item, which the items under it give. | ADR 0018 §3.2 |
| Two moves to other parents can each keep the cap on the menu as it was and leave a third level together, while the lists that they renumber do not meet: with Rólunk (Történet, Tablók), Hírek and Kapcsolat on the top level, Tablók under Hírek renumbers Rólunk's items and Hírek's, and Hírek under Kapcsolat the top level and Kapcsolat's items. Together they put Tablók on a third level. | `tests/models/menu_items_move.rs` (`two_moves_to_other_parents_cannot_together_go_deeper_than_the_menu`) |
| `EXCLUSIVE` "conflicts with the ROW SHARE, ROW EXCLUSIVE, SHARE UPDATE EXCLUSIVE, SHARE, SHARE ROW EXCLUSIVE, EXCLUSIVE, and ACCESS EXCLUSIVE lock modes. This mode allows only concurrent ACCESS SHARE locks, i.e., only reads from the table can proceed in parallel with a transaction holding this lock mode." | PostgreSQL 18 documentation, §13.3.1 "Table-Level Locks" |
| A process that must wait for a lock and already holds a lock on the same table that conflicts with the request of an earlier waiter goes into the wait queue just in front of the first such waiter, or gets its lock at once when nothing granted and no request before that waiter conflicts with it, so that the deadlock that the order would bring never forms. | `postgres@REL_18_7:src/backend/storage/lmgr/proc.c` (`JoinWaitQueue`; REL_18_7 is the minor of compose.yaml's image) |
| "If a lock is acquired after establishing a savepoint, the lock is released immediately if the savepoint is rolled back to." Row-level locks are released "during savepoint rollback" too. | PostgreSQL 18 documentation, §13.3 "Explicit Locking", §13.3.2 "Row-Level Locks" |
| `updated_at` is set "on every update, restore and relation change", and "Every create and update writes one revision in the same database transaction." A menu item's revision holds its name, kind, page and link, the fields of its form; it holds no parent and no position. | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4; `domain::menu::MenuItemRevision` |
| The menu has a few dozen items, and editors change it a few times a year. | ADR 0018 §3.3 ("the table holds 23 rows") |
| The body of a move names only where the item goes, `parentId` and `index`, and no version: "The move itself states no version", and "Two moves of one list wait for each other and both count". „Fel” and „Le” name the item's parent as the tree on the editor's screen shows it. | `dtos::admin::menu_items::MenuItemMoveRequest`; ADR 0080 §1, §2 |

The move to another parent, „Beljebb” and „Kijjebb” on the tree screen and the same endpoint as the move among siblings (parity MENU-03), is built as this ADR proposes: it departs from ADR 0018 §3.3 in its lock and from ADR 0011 §2 and §4 in its history, as ADR 0080 does for the move among siblings, and it settles one case that neither text names: a move among siblings whose item a move to another parent took meanwhile. Each part is in one place of `models::menu_items` and can be changed back there. The maintainer is asked:

- **Q1, the lock.** "A move of a menu item to another parent locks the table `menu_items` in `EXCLUSIVE` mode before it reads the menu, instead of ADR 0018 §3.3's `SELECT … FOR UPDATE` of the live rows. Reads go on; every other write of menu items waits a moment. Keep it as built?" Recommended: keep it. `FOR UPDATE` of every live row deadlocks with a create (ADR 0080's reason), and every row lock lets a create under the moved item through between the move's read and its write (Alternatives).
- **Q2, the history.** "A move to another parent writes one „Átrendezés” (`reorder`) entry and no revision, and leaves the item's last-changed time, editor and version as they were, as ADR 0080 §2 does for a move among siblings. Keep it as built, or should the entry also name the old and the new menücsoport?" Recommended: keep it. The revision holds no parent, so a revision for a move would repeat the one before it, and an open form of the item would be refused for a change that is not its content.
- **Q3, a „Fel” or „Le” that another editor's move overtook.** "When one editor moves a menu item out of a menücsoport or into one with „Kijjebb” or „Beljebb” while another still sees it in its old place and presses „Fel” or „Le”, the second move takes the item back to the list where that editor saw it, at the place that the button names: a move states where the item goes, not where it was, and the later move wins, as two moves of one list both count (ADR 0080 §2). Keep it as built, or refuse the second move, or leave the item where the first move put it?" Recommended: keep it. Every move answers the whole tree, so the second editor sees at once where the item went, and either other reading needs the move's body to state the parent that the editor's screen showed, a new member of the contract: without it, a move that arrives after the first one committed cannot tell a stale „Le” from a move to that parent on purpose.

## Decision

### 1. A move to another parent locks the table before it reads the menu

- **Which way.** `POST /api/admin/menu-items/{id}/move` (ADR 0018 §3.3) reads the item first without a lock. When the request names the item's own parent, the move is ADR 0080 §1's, among its siblings, after a savepoint. When it names another parent, or when the item is no longer in the list that the move among siblings locked (a move to another parent took it in between), the move rolls back to the savepoint, which gives the list's row locks back, and goes on as a move to another parent: the request says where the item goes, and that is where it goes (Q3).
- **The transaction** runs at `READ COMMITTED`, as ADR 0080 §1's does (`models::menu_items::begin_move`).
- **The lock.** The move first takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` (`PARENT_CHANGE_LOCK`), and only then reads every live menu item, the read that it plans with. Under `READ COMMITTED` that read sees every write that committed before the lock was granted.
- **What waits.** Plain reads go on: the tree, the list and the forms read as before. Every other writer of menu items waits until the move commits, and the move waits for those under way: another move to another parent, so that two of them never take two subtrees deeper than the cap together; a move among siblings, whose list the move may change; a create, whose parent's depth and next position must hold when it commits; an edit; a step of the menu's trash when it comes; and the foreign key check of a page's purge.
- **No deadlock.** Before the lock the move holds only the `ACCESS SHARE` lock of its first read, which no writer waits for. A writer that already holds a lock on the table (an edit its row, a create its own table lock, a move among siblings its rows) goes in front of the waiting move when it asks for its next lock (Context), runs to its commit, and then the move goes on. Under the lock no other transaction holds a row of the table, so the move's own writes never wait.
- **The rules and the writes.** The move checks the new parent with the generic tree functions of ADR 0018 §3.2 (`domain::tree::plan_tree_move`, with `max_depth: Option<u8>`): a parent that is not a live item is `422 field_unavailable_record`, the item itself or an item under it `422 menu.cycle`, and a depth over `MENU_MAX_DEPTH` `422 menu.max_depth`, each on the field `parentId`, and each writes nothing. Then it renumbers the list that the item leaves and the list that it joins, in the two steps of ADR 0018 §3.3, the item's new parent set in the second step, and answers the whole tree.

### 2. A move to another parent is no content update

As ADR 0080 §2 for a move among siblings:

- it changes `parent_id` of the moved item and `position` of the items of both lists, and no other column; the items under the moved item move with it, unchanged;
- it writes one `reorder` activity entry for the moved item, with the item's name as its label and the request id, and no `details` and no `revision_id`; the items of both lists get no entry of their own;
- it writes no revision, and `updated_at`, `updated_by` and the version of ADR 0064 stay as they were on every menu item, so no open form is refused because of it;
- a move that leaves every place as stored writes nothing.

### 3. `menu.parent_change_unsupported` is retired

The move takes another parent, so the code that refused one leaves the error codes (`ErrorCode`), the Hungarian messages of `hu.ts` and the bindings. The refusals of a parent are those of section 1, which a create already gives for its parent (`menu.max_depth`, `field_unavailable_record`) and the contract already had (`menu.cycle`).

### 4. What this would amend

| Text | Change |
|---|---|
| ADR 0018 §3.3, the Move row: "lock the live menu rows (`SELECT … FOR UPDATE`; the table holds 23 rows)", and the step "BEGIN, lock live menu rows" of the diagram under it, as ADR 0080 §3 leaves them for a move to another parent | A move to another parent runs at `READ COMMITTED` and takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` before it reads the menu (section 1). |
| ADR 0011 §2, the `updated_at` and `updated_by` rows, as ADR 0080 §3 gives them | Not on the move of a menu item to another parent either (section 2). |
| ADR 0011 §4, "When", as ADR 0080 §3 gives it | The move of a menu item to another parent writes no revision; its `reorder` entry records it (section 2). |
| ADR 0080 §1, the bullet "A move to another parent" | Decided by this ADR. |

## Consequences

- Positive: no move to another parent can leave a cycle or a third level, whatever else runs beside it, and no writer of the menu deadlocks with it. A move never makes an open form refuse its save, and „Beljebb”, „Kijjebb” and the form's parent picker show only the moves and parents that the server takes.
- Negative: while a move to another parent runs, every other write of menu items waits for it, a few milliseconds on a menu of a few dozen items. An item's „last changed” time and author do not show that it moved to another menücsoport, and its revisions do not show its menücsoport; the activity log names the move, its account and its instant.
- Follow-up work:
  - The menu's trash checks the depth on a restore: the parent of an item in the trash may have moved deeper meanwhile, since a move counts only the live items under it. The restore takes a lock that waits for a move to another parent before it reads the parent's depth, as a create does.
  - Drag and drop uses the same endpoint and the same client rules (ADR 0018 §3.4).
- What must be true in code and tests:
  - a move to another parent renumbers the list that the item leaves and the list that it joins to `0..n-1`, writes one `reorder` entry for the item, without `details` and `revision_id`, writes no revision, and leaves `updated_at` and `updated_by` of every menu item as they were;
  - a parent in the trash or missing, a cycle and a depth over the cap are refused on `parentId`, and write nothing;
  - two moves to other parents that would leave a third level together are not both committed; a move among siblings that waits for a move to another parent sees the list that it left; one whose item the other moved goes where its request names (Q3); a create under a moved item meets the depth that the move left; a move counts an item that a create added under it; and an edit that holds the item commits beside the move;
  - among the generic tree functions, the check of a new parent and the plan of a move to another parent take `max_depth: Option<u8>` (`None` for any depth), and the proptests show that no move yields a cycle or a depth over the cap; the admin's TypeScript copy of them runs the shared move cases (`tests/fixtures/menu_move_cases.json`, both tables).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| `SELECT … FOR UPDATE` of every live item, as ADR 0018 §3.3 says | ADR 0018 §3.3; ADR 0080 Context | A create under an item holds its table lock and waits for the parent's row, which the move holds, while the move's `UPDATE` waits for the create's table lock: PostgreSQL ends one of the two with a deadlock error. |
| `FOR NO KEY UPDATE` of every live item | ADR 0080 §1 | The `FOR KEY SHARE` of a create's foreign key goes through, so a create under the moved item can commit after the move counted the items under it: the move then takes a subtree one level deeper than it checked. |
| Lock only the two lists that the move renumbers | ADR 0080 §1 | Two moves to other parents whose lists do not meet can together leave a third level (Context). |
| `SHARE ROW EXCLUSIVE`, as a create takes | `models::menu_items` | It lets the row locks of a move among siblings through: that move then waits with its `UPDATE` for the table lock, and the move to another parent with its own `UPDATE` for that move's rows, a deadlock. |
| Write a revision and set `updated_at` and `updated_by`, as ADR 0011 §2 and §4 say | ADR 0011 §2, §4 | The revision holds no parent, so it would repeat the one before it; an open form of the item would be refused as changed. Adding the parent to the snapshot would put a field into the „Előzmények” panel that no form edits and no revert could restore, since an edit never moves an item. |
| Name the old and the new menücsoport in the entry's `details` | Q2 | Asked; not built while unanswered. The tree shows where the item is now, and the entry names the item, its account and its instant. |
| Refuse a „Fel” or „Le” whose item another move took to another parent meanwhile (`409`) | Q3 | Asked; not built while unanswered. The body would have to state the parent that the editor's screen showed, a new member of the contract, since a move that arrives after the other one committed looks like a move to that parent on purpose. |
| Leave the item where the other move put it, and answer the tree | Q3 | Asked; not built while unanswered. It needs the same new member; without it, it holds only while the two moves overlap, so the outcome would depend on their timing. |
| Keep refusing a move to another parent (`menu.parent_change_unsupported`) | ADR 0080 §1 | Parity MENU-03 and ADR 0018 §3.4 ask for „Beljebb”, „Kijjebb” and drag and drop. |

## References

- Would amend: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4; [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §1
- Related: [ADR 0001](0001-record-architecture-decisions.md) §4, §6; [ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md); [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md); [parity.md](../parity.md) MENU-03
- PostgreSQL 18 documentation, §13.3 "Explicit Locking"; `postgres@REL_18_7:src/backend/storage/lmgr/proc.c` (`JoinWaitQueue`, where a waiter joins the wait queue of a lock)
