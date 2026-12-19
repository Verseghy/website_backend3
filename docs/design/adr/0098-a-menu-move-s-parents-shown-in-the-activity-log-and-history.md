# 0098. A menu move's parents shown in the activity log and history

- Status: Accepted (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-18 to item D285 of the third decision register (research: DECISIONS R63 (D285)), on the bullet of [ADR 0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md)'s Follow-up work that left open whether the admin's „Tevékenységnapló” and „Előzmények” show the old and the new parent of a menu item's move to another parent. D285: "Show them in both views". It amends the History and Activity log rows of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8, and ADR 0090's negative consequence and that bullet of its Follow-up work. The name that a purged parent is shown with (section 2) follows ADR 0011 §5, which keeps an entry's label so that the log stays readable after a purge.

## Context

| Fact | Source |
|---|---|
| The `reorder` entry of a menu item's move to another parent stores `{"old_parent_id": <id>, "new_parent_id": <id>}` in `details`, where `null` is the top level; a move among the siblings stores no `details`. | ADR 0090 §2; `domain::menu::move_entry_details` |
| "the parents are named by id, not by name: the label already names the item, it is the one free text that the log keeps for good (ADR 0011 §5), and an id stays a fact of the log when a parent is renamed or purged later" | ADR 0090 §2 |
| An entry's `label` is "a display label for content records (... menu item name), so the log stays readable after a purge". The delete, restore and purge that every entity with a trash shares write it with the record's name (`Trashable::entry_label`), so the `purge` entry of a menu item names it after its row is gone. | ADR 0011 §5; `models::trash` |
| The log shows an entry whose record has no label by its id, `#12`. | ADR 0011 §8; the admin's `EntrySubject` (`src/resources/activity/entry-links.tsx`) |
| The history's wire types send no entry's `details`, but the old and the new path of a media entry, which the log's entry carries as `old_path` and `new_path`. That list lives in the documentation of the wire types, not in an ADR. | `dtos::admin::history`; [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) |
| "Open, and not decided by D277 or by this ADR: whether the admin's „Tevékenységnapló” and „Előzmények” show the old and the new parent of a move to another parent. [...] showing them needs new members of the history wire types (ADR 0005), Hungarian strings (ADR 0021) and their tests, and the maintainer's answer first (ADR 0001 §6)." | ADR 0090, Follow-up work |

The maintainer answered that bullet with D285: "Show them in both views" (research: DECISIONS R63 (D285)). The answer leaves open how a parent that is no longer in the menu is named: one in the trash still has its row, and a purged one has none.

## Decision

### 1. The wire member

- Every activity entry of a record's history (`ActivityEntryResponse`), and so every entry of the activity log (`LogEntryResponse`, which carries the same members), has the member `parent_change`.
- For the `reorder` entry of a menu item (`entity_type` `menu_items`) whose `details` name both parents in the form of ADR 0090 §2, it is `{"old_parent": <parent>, "new_parent": <parent>}`. A parent is `{"id": <id>, "name": <text or null>}`, and the top level is `null`.
- For every other entry it is `null`: a move among the siblings, an entry of another type or action, and `details` of another form (`domain::menu::moved_parents`). A form that ADR 0090 §2 never writes is another form too: two equal parents, or an id outside 1 to 2^53 − 1, which the admin's reader would refuse (ADR 0005 §3).
- It is one member and not two beside `old_path` and `new_path`: an `old_parent` of `null` would then mean both "the top level" and "no move to another parent".
- `details` itself stays off the wire. The stored entry is as ADR 0090 §2 writes it, ids only.

### 2. The names

A parent's name is read with the page of entries, not stored with the entry:

- **A parent with a row**, live or in the trash: the `name` of its row. For a live parent that is its current name; for one in the trash, the name that it had when it was deleted, its last one, since the trash keeps the row.
- **A purged parent**, whose row is gone: the label of the newest entry about it that has one, which is its `purge` entry, written with its last name. This is how the log keeps naming a purged record (ADR 0011 §5). Only the entries of the menu items count: another type's record with the same id names no menu item.
- **A parent that no row and no entry names** (a row removed outside the admin, without an entry): `name` is `null`, and the admin shows the parent by its id, `#12`, as the log shows a record without a label.

The read costs a page at most two more queries, and none when no entry of the page is such a move: the rows of every parent that the page's moves name, in one query, and the labels of those without a row, in one more (`models::history`). A parent's name tells the reader nothing new: the history of a menu item is open to an account that may see the menu, and the log, with `view logs`, already shows every entry's label.

### 3. One line in both views

„Tevékenységnapló” shows the line in the column of the changed fields, and „Előzmények” in the same column of its table of activity entries: „Áthelyezve: Rólunk → felső szint” (`activity.parent_change` and `activity.top_level` of `hu.ts`, [ADR 0021](0021-hungarian-only-admin-ui.md)). Each side is the parent's name, `#<id>` without one, or „felső szint” for the top level (`src/resources/history/ParentChangeText.tsx`). A move among the siblings shows nothing new: its column stays empty, as before. The admin reads the member as it reads every other one, and refuses an answer that has another shape (`parseParentChange`).

### 4. What this amends

| Text | Now |
|---|---|
| ADR 0011 §8, the History row: "Also shows that record's activity entries" | Also shows that record's activity entries, and for a menu item's move to another parent, where it went (sections 1 to 3). |
| ADR 0011 §8, the Activity log row: "Each entry links to the record, its trash entry or its purge note, and to the revision diff" | Also, for a menu item's move to another parent, where it went (sections 1 to 3). |
| ADR 0090, the negative consequence: "The admin's „Tevékenységnapló” and „Előzmények” do not show the parents: [...] whether the admin shows them is open (Follow-up work)." | Both show them, by name (sections 2 and 3). |
| ADR 0090, Follow-up work, the bullet "Open, and not decided by D277 or by this ADR: whether the admin's „Tevékenységnapló” and „Előzmények” show the old and the new parent of a move to another parent." | Decided by D285 and this ADR. |

ADR 0011 §5 is unchanged: the stored `details` are as ADR 0090 gives them. ADR 0005 states no list of the members that the history's wire types send, so it is unchanged too; the list is in the documentation of `dtos::admin::history`, which names the parents beside a media entry's paths.

## Consequences

- Positive: the log and the item's history say where a menu item went, which the tree cannot show once the item has moved again. The entry stays a fact: the ids that it stores never change, and a parent renamed later shows its new name, while a deleted one keeps its last.
- Negative: a parent's name in the log is today's, not the one that it had at the move, so an old entry can name a parent by a name that the menu did not show then. A parent that was removed outside the admin, without an entry, is shown by its id only. A page of entries with moves on it costs up to two more queries.
- Follow-up work: none. ADR 0090's other follow-up work (the restore of the menu's trash and drag and drop) is unchanged.
- What must be true in code and tests:
  - `domain::menu::moved_parents` reads the parents of a `menu_items` `reorder` entry back from what `move_entry_details` stores, and nothing from any other entry or form of `details` (equal parents and ids outside 1 to 2^53 − 1 included), with unit tests and proptests;
  - `domain::history::parent_change` names each parent from the names that it is given, the top level as none, with unit tests and a proptest;
  - the request tests of both routes show the parents of a move to and from the top level and between two parents, `null` for a move among the siblings and for a `reorder` entry of another type with the same `details`, a renamed parent by its new name, a parent that no entry names by its row's name, a parent in the trash and a purged one by their last name, never by the label of another type's record with the same id, and one that no row and no entry names without a name; `menu_items::Model::stored_names` has a model test of its own;
  - the admin's unit tests show the line in both views, a parent without a name by its id, the top level, and nothing for a move among the siblings, and the reader refuses a member of another shape;
  - the bindings are regenerated (ADR 0005); the OpenAPI snapshot is unchanged, since the admin's types are not in the public document.

## Alternatives considered

| Alternative | Source | Why not chosen |
|---|---|---|
| Keep the parents in the stored entry only | ADR 0090, Follow-up work | Not chosen: "Show them in both views" (D285). |
| Store the parents' names in the entry at the move | ADR 0090 §2 | ADR 0090 §2 keeps the label as the one free text of the entry, and its stored form is settled; D285 asked only that the views show the parents. |
| Name a purged parent by its id only, or by a fixed text such as „törölt menüpont” | ADR 0011 §8 | The log names a purged record by the label of its entries, its last name (ADR 0011 §5); the id alone, or one text for every purged parent, would show less than the log already keeps. The id remains the reading for a parent that no entry names. |
| Two members beside `old_path` and `new_path`, `old_parent` and `new_parent` | `dtos::admin::history` | `null` would mean both the top level and "no move" (section 1). |
| Send the whole `details` of every entry | ADR 0005 | `details` holds what the history's wire types keep off the wire, such as the counts of an import; each member that the admin shows is named on its own. |

## References

- research: DECISIONS R63 (D285)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8; [ADR 0090](0090-a-menu-move-to-another-parent-under-a-table-lock-not-a-conte.md) (Consequences, Follow-up work)
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md); [ADR 0008](0008-code-layout-a-pure-src-domain-beside-loco-models.md); [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) MENU-03, NEW-06, NEW-07
