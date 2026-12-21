# 0099. The menu item trash keeps each list dense, not a content update

- Status: Accepted (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-19 to item D300 of the third decision register (research: DECISIONS R65 (D300)), on what the delete of a menu item writes for the items after it in its list, which it moves up one place (Q1, end of the Context). D300: "Yes, accept ADR 0099". It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2 and §4 for those items and §3 for one refusal of a restore (section 6), and the Trash and Restore rows of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3. It also records how the slice that builds the menu item trash (parity MENU-01) reads ADR 0011 §3 and §6, ADR 0018 §3.2 and §3.3, and the follow-up work of [ADR 0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md); those readings ask nothing new.

## Context

| Fact | Source |
|---|---|
| The live children of one parent hold the dense positions `0..n-1`, which the partial unique index `menu_items_live_sibling_position` (`WHERE deleted_at IS NULL`) keeps unique. `parent_id` is a foreign key `ON DELETE RESTRICT`. | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.1 |
| Trash: "refused while the item has live children; compacts the positions of the remaining siblings". Restore: "refused while the parent is trashed; appends the item last under its parent". A renumbering runs in two steps, through `-(position + 1)`, because the index is not deferrable. | ADR 0018 §3.3 |
| The example message of `menu.has_children` is „A menücsoport nem törölhető, amíg menüpontok vannak benne.” A `page_link` must reference a page that is not trashed, and the depth of an item is capped at `MENU_MAX_DEPTH = 2`. | ADR 0018 §3.2 |
| `updated_at` is "set on every update, restore and relation change", and "Every create and update writes one revision in the same database transaction. Delete and restore do not change content, so they write only an activity entry." | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4 |
| A delete of a menu item is refused while "it has live children", and "The refusal names the dependent rows." A restore is refused, naming the blocking row, when "a row it depends on is in the trash (… a menu item whose parent is trashed …)". | ADR 0011 §3 |
| A permanent delete of a menu item is "refused while it has children, live or trashed", needs the `admin` role, and "A refusal names the rows that block it." | ADR 0011 §6 |
| A move of a menu item, among its siblings or to another parent, writes one `reorder` entry and no revision, and leaves `updated_at`, `updated_by` and the version of every item alone; the items that move with it get no entry of their own. | [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §2, ADR 0090 §2 (research: DECISIONS R57 (D262), R61 (D277)) |
| A delete of a partner banner closes its gap, and "The banners after it move up without an entry of their own"; they keep `updated_at`, `updated_by` and the version. A banner in the trash keeps its last position, and a restore puts it last. | [ADR 0082](0082-the-partner-banners-order-kept-dense-not-a-content-update.md) §1, §3 (research: DECISIONS R59 (D269)) |
| A move to another parent takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` at `READ COMMITTED` before it reads the menu, and "Every other writer of menu items waits until the move commits", "a step of the menu's trash when it comes" among them. | ADR 0090 §1 |
| "The menu's trash checks the depth on a restore: the parent of an item in the trash may have moved deeper meanwhile, since a move counts only the live items under it. The restore takes a lock that waits for a move to another parent before it reads the parent's depth, as a create does." | ADR 0090, Follow-up work |
| The steps of the trash state no version: "no form prepares them, and their result does not depend on the values that a form shows". | [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §4 |
| A create of a menu item takes `LOCK TABLE menu_items IN SHARE ROW EXCLUSIVE MODE`, and its insert takes the parent's row `FOR KEY SHARE` for the foreign key. A save of a `page_link` item locks its page `FOR SHARE` until it commits, so a step of the page's trash waits for it or it for that step. | `models::menu_items` (`Model::create`, `check_page`) |
| `EXCLUSIVE` conflicts with every table lock mode but `ACCESS SHARE`, `SHARE ROW EXCLUSIVE` and the `ROW SHARE` of a row lock among them. Under `REPEATABLE READ`, a row lock that waited for a transaction that changed the row ends in a serialization error; under `READ COMMITTED` it returns the row's newest version. | PostgreSQL 18 documentation, §13.2 "Transaction Isolation", §13.3.1 "Table-Level Locks" |

The slice that builds the menu item trash builds its delete, its restore and its permanent delete (purge) under these texts. ADR 0018 §3.3 says that a delete compacts the positions of the remaining siblings, but not what that writes to the history. Read with ADR 0011 §2 and §4 as written, every item that moves up is updated, so it would get a new `updated_at` and `updated_by`, a new version and a revision. The slice builds it as ADR 0080, ADR 0090 and ADR 0082 build a change of place instead, which only a maintainer's answer may do (ADR 0001 §6). The maintainer was asked:

- **Q1, the items that a delete moves up.** "When a menu item goes to the trash, the live items after it in its list move up one place, so that the places stay 0 to n-1. As for a move (ADR 0080, ADR 0090) and the partner banners' delete (ADR 0082), they get no entry and no revision of their own, and keep their last-changed time, editor and version, so no open form of them is refused because of another item's delete. Keep it as built?" A position is none of an item's fields: its revision holds the name, the kind, the page and the link, the fields of its form (`domain::menu::MenuItemRevision`).

The maintainer answered on 2026-12-19, with the recommended option:

- **D300**, on Q1, "When a menu item goes to the trash, the items after it in the same list move up one place, so the places stay 0 to n-1 (ADR 0018 §3.3). Should those moved-up items keep their last-changed time, editor and version, with no entry and no revision of their own, as moves (ADR 0080, ADR 0090) and the partner banners' delete (ADR 0082) already do?": "Yes, accept ADR 0099" (research: DECISIONS R65 (D300)). The recommendation's reason: it is the reading already chosen for the menu's moves (D262, D277) and the partner banners' delete (D269), and a place in the list is not something an editor types into the item's form.

Everything else that the slice builds reads an Accepted text, and the Decision names the text for each part.

## Decision

### 1. A delete is refused under live items, and closes its gap

- **The refusal.** While live items are under the item, the delete is refused with `409 menu.has_children`, without a field. Its message starts with ADR 0018 §3.2's sentence and goes on with the number of those items and the names of the newest five (`domain::trash::MAX_NAMED_DEPENDENTS`), as ADR 0011 §3 asks of every refusal and as a page's or an author's delete names its dependents.
- **The gap.** In the same transaction, after its own `UPDATE`, the delete renumbers the other live items of the item's list `0..n-1` in their stored order, in the two steps of ADR 0018 §3.3. The item in the trash keeps its stored position, which the partial index does not count.

### 2. A restore puts the item last, and is refused where its place is gone

- **The place.** The item comes back under the parent that it kept, last among the live items there: one more than their largest position, 0 for the first, set in the restore's own statement. The place that it had may be another item's by then (ADR 0018 §3.3: "appends the item last under its parent").
- **The refusals**, each a `409` without a field that names the row in the way (ADR 0011 §3), and each writing nothing:
  - the parent is in the trash, `menu.restore_parent_trashed` (ADR 0011 §3, ADR 0018 §3.3);
  - the parent has moved under another item since the item went to the trash, so that the item would be on a third level, `menu.restore_max_depth`: the depth check that ADR 0090's follow-up asks for, with the generic tree rules of ADR 0018 §3.2 (`domain::menu::check_restore`). The item is not put somewhere else, such as the top level: the restore puts it under its parent or refuses, and the editor moves the parent back first;
  - the page that the item links is in the trash, `menu.restore_page_trashed`: the page is a row that the item depends on (ADR 0011 §3), and a live item links only a live page (ADR 0018 §3.2).
- **The history.** A restore sets the item's `updated_at` and `updated_by` and writes its `restore` entry, as every restore does (ADR 0011 §3); its new place is part of that step.

### 3. A purge is refused under any item

The permanent delete needs the `admin` role and is refused, with `409 menu.has_any_children`, while any item is under the item, one in the trash included: the foreign key of `parent_id` restricts it, and a restored child would hang under nothing (ADR 0011 §6, ADR 0018 §3.1). It names those items and their number as a delete does. It removes the row and its revisions; a menu item owns no file.

### 4. The locks of the trash

- **The lock.** Every step of the menu item trash runs at `READ COMMITTED`, whatever the database's default (`models::menu_items::begin_write`), and first takes `LOCK TABLE menu_items IN EXCLUSIVE MODE`, ADR 0090 §1's lock, and only then reads the menu and the item. A second step of the same item, which waited for the first, finds it on the other side of the trash and answers `404`.
- **Why the table lock.** A delete's count of the live items under the item must still hold at its commit, so a create under the item, which holds `SHARE ROW EXCLUSIVE`, must wait or be waited for; its renumbering must not run beside a move among the siblings, whose row locks take `ROW SHARE`, nor beside a move to another parent. A restore reads its parent's depth, which a move to another parent changes (ADR 0090, Follow-up work), and the last position of its new list. A purge must not run beside a restore of an item under it. `EXCLUSIVE` waits for each of them and keeps each of them waiting until the step commits; plain reads go on.
- **The page.** A restore locks the page that the item links `FOR SHARE`, as a save does, so that a delete of the page waits for the restore or the restore for the delete; under `READ COMMITTED` the restore then reads the page as that delete left it, and refuses it. A create and an edit of a menu item run at `READ COMMITTED` too, for the same wait on their page.
- **No deadlock.** As for a move to another parent (ADR 0090 §1): before the table lock a step holds nothing on the table but the lock of a plain read, and the only row lock that it takes under it, a restore's `FOR SHARE` of its page, waits for a step of the page's trash, which takes no lock on `menu_items` that conflicts with `EXCLUSIVE`: it reads the menu items with plain reads, and a page's purge is refused before its foreign key check while an item, the restored one included, links the page.

### 5. The items that a delete moves up: no content update (Q1)

ADR 0080 §2's reading, for the delete, as the maintainer accepted it (Q1, D300):

- the delete changes the `position` of the items after the deleted one in its list, and no other column of theirs;
- it writes its `delete` entry for the deleted item (ADR 0011 §4), and the items that move up get no entry of their own;
- it writes no revision for them, and leaves their `updated_at`, `updated_by` and version (ADR 0064) as they were, so an open form of one of them is not refused because another item went to the trash;
- the list's bulk delete (ADR 0056) runs each item's delete on its own, with the same effect.

### 6. What this amends

| Text | Change |
|---|---|
| ADR 0011 §2, the `updated_at` row and the `updated_by` row with it, as ADR 0080 §3 and ADR 0090 §4 give them | Not on the menu items that the delete of another menu item moves up (section 5). |
| ADR 0011 §4, "When", as ADR 0080 §3 and ADR 0090 §4 give it | The delete of a menu item writes no revision for the items that it moves up (section 5). |
| ADR 0011 §3, the restore's refusals | Also for a menu item whose parent has moved under another item since it went to the trash, so that it would be on a third level (section 2; ADR 0090, Follow-up work). |
| ADR 0018 §3.3, the Trash row | The delete runs at `READ COMMITTED` under `LOCK TABLE menu_items IN EXCLUSIVE MODE`, names the live items under the item in its refusal, keeps the item's stored position, and moves the items after it up without an entry, a revision or a change of their audit columns (sections 1, 4, 5). |
| ADR 0018 §3.3, the Restore row | Also refused while the parent is too deep for the item or the linked page is in the trash, under the same lock (sections 2, 4). |
| ADR 0090, Follow-up work, "The menu's trash checks the depth on a restore" | Done: the restore takes ADR 0090 §1's lock, which also waits for a create, before it reads the parent's depth (sections 2, 4). |

Everything else in ADR 0011 holds for the menu items: a create and an edit write a revision, a delete and a restore their entries, the trash filter and the global trash list them (§8), and only an admin deletes one for good (§6).

## Consequences

- Positive: the menu's lists stay `0..n-1` through every step of the trash, so „Fel” and „Le” always move an item by one place, as for the partner banners. A delete never makes an open form of another item refuse its save. No step of the trash interleaves with a move, a create, an edit or another step, so no restore puts an item on a third level or beside a trashed page, and no delete leaves a live item under a trashed one.
- Negative: an item's „last changed” time and author do not show that it moved up after a delete; the activity log shows the delete, its account and its instant. While a step of the trash runs, every other write of menu items waits for it, a few milliseconds on a menu of a few dozen items. A restored item does not get its old place back, and an editor moves it there with „Fel”. A restore whose parent moved deeper is refused, and the editor moves the parent back first.
- Follow-up work: when a page's delete is refused because live menu items link it (`page.has_live_menu_items`), its dialog could offer to delete those items; the refusal names them but carries no ids, so it is a slice of its own.
- What must be true in code and tests:
  - the live items of each list hold `0..n-1` after every delete and restore, and a deleted item keeps its stored position;
  - a delete changes no column of the items that it moves up but `position`, writes no revision and no entry for them, and one `delete` entry for the deleted item;
  - a delete under live items, a restore under a trashed parent, under a parent too deep, or of an item whose page is in the trash, and a purge under any item are refused with their `409`, name the row or rows in the way, and write nothing;
  - every step runs at `READ COMMITTED` whatever the default and takes `LOCK TABLE menu_items IN EXCLUSIVE MODE` before it reads the menu; a delete and a move among its siblings, a create under an item and its delete, a restore and a move of its parent, two restores of one item, and a restore and a delete of its page meet in either order without a deadlock or a broken rule;
  - a create, an edit and a restore that wait for a delete of their page are refused at `page_id` or with `menu.restore_page_trashed`, never with a `500`, also when the server's sessions start their transactions under `REPEATABLE READ`.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Write a revision and set the audit columns of every item that a delete moves up, the register's other option, "No, the moved-up items get a version" | ADR 0011 §2, §4 as written; research: DECISIONS R65 (D300) | Not chosen: "Yes, accept ADR 0099". An open form of a sibling would be refused after another item's delete, and its „Előzmények” panel would show a version with no field changed: the history that ADR 0080 §2 and ADR 0082 §3 left out for a move and for the banners' delete. |
| Leave gaps: a delete keeps the other places | — | ADR 0018 §3.1 and §3.3 ask for dense places, and with gaps „Fel” and „Le” would move an item by no visible place. |
| Lock the live items of the list `FOR NO KEY UPDATE`, as the banners' delete does | ADR 0082 §2 | A create under the item holds `SHARE ROW EXCLUSIVE`, and its foreign key takes `FOR KEY SHARE`, which `FOR NO KEY UPDATE` lets through: it could commit after the delete counted no live items under the item, and leave a live item under a trashed one. A restore also needs a lock that waits for a move to another parent (ADR 0090, Follow-up work). |
| `SHARE ROW EXCLUSIVE`, as a create takes | `models::menu_items` | It lets the row locks of a move among the siblings through, which then waits with its `UPDATE` for the step while the step waits with its own for the move's rows: a deadlock, as ADR 0090's Alternatives describe for a move to another parent. |
| Put an item whose parent moved deeper on the top level, or under its parent's parent | — | The item would come back somewhere other than where it was, which ADR 0018 §3.3's "appends the item last under its parent" does not allow, and the editor would not see it happen. |
| Restore an item whose page is in the trash, as the public menu leaves it out anyway | ADR 0018 §3.5 | A live item would link a trashed page, a state that a save (ADR 0018 §3.2) and the page's delete (ADR 0011 §3) both refuse to make. |

## References

- research: DECISIONS R65 (D300)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §3, §4; [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3; [ADR 0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md), the depth check on a restore of its Follow-up work, which section 6 marks done
- Reads: [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §2 and [ADR 0082](0082-the-partner-banners-order-kept-dense-not-a-content-update.md) §3 for the delete of a menu item; [ADR 0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md) §1 and its Follow-up work for the locks of the trash
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0056](0056-deleting-several-records-at-once-from-a-list.md); [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §4; [parity.md](../parity.md) MENU-01
- PostgreSQL 18 documentation, §13.2 "Transaction Isolation", §13.3 "Explicit Locking"
