# 0082. The partner banners' order kept dense, not a content update

- Status: Accepted (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-18 to item D269 of the third decision register (research: DECISIONS R59 (D269)), on whether the partner banners' order follows the reading that [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) gave the move of a menu item among its siblings. D269: "Yes, accept ADR 0082". It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2 and §4 for the steps that change a banner's place, and [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5 for the rules of the banners' `position`.

## Context

| Fact | Source |
|---|---|
| A partner banner has "`image` (an image file from the media library), `alt` (required), `link` (required), `height` (optional, CSS pixels), `position` (editor-defined order), `visible` (a flag; a hidden banner is not served)", and the public site shows the "visible banners not in the trash, by position, then id". | [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5, NEW-02 |
| ADR 0019 says nothing more of the order: not how an editor sets it, nor what a create, a delete or a restore does to it. | ADR 0019 §5 |
| A move of a menu item among its siblings runs at `READ COMMITTED`, locks the live items of its list `FOR NO KEY UPDATE` in the order of their ids, writes one `reorder` entry and no revision, and leaves `updated_at`, `updated_by` and the version alone. A move that changes no position writes nothing. | [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §1, §2 (the maintainer's answers to D261 and D262; research: DECISIONS R57) |
| ADR 0080 decides the menu items only. | ADR 0080 §1, §3 |
| `updated_at` is "set on every update, restore and relation change; not on the account-event writes of section 4", and "Every create and update writes one revision in the same database transaction. Delete and restore do not change content, so they write only an activity entry." | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4 |
| "Restore clears `deleted_at` and `deleted_by` and sets `updated_at` and `updated_by`." | ADR 0011 §3 |
| An update states the version that it is based on, the record's `updated_at`, and one based on another version than the stored one is refused with `409 record_changed`. | [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1 to §3 |
| The menu items keep their positions apart with a partial unique index of the live rows, and renumber a list in two steps, through `-(position + 1)`, so that the non-deferrable index never refuses a step. | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3; `domain::tree` |
| backend1 had no banner screen: the three current banners took code deploys. | ADR 0019, Context |

The partner banners are a flat list whose order the editors set by hand, with „Fel” and „Le” in the admin list, as the menu items' tree does for one list of siblings. The slice that builds them needs the rules of that order, which ADR 0019 does not give, and it builds them as ADR 0080 reads the same questions for the menu. That reading changes ADR 0011 §2 and §4 for the banners as it did for the menu, which only a maintainer's answer may do.

The maintainer answered on 2026-12-18, with the recommended option:

- **D269**, on whether to accept this reading for the partner banners' order, under which a move records one reorder entry in the activity log but no new version of any banner: "Yes, accept ADR 0082" (research: DECISIONS R59 (D269)).

## Decision

### 1. The live banners hold the places `0..n-1`

- **The index.** The live banners hold the dense positions `0..n-1`, which a partial unique index of the live rows, `banners_live_position` (`WHERE deleted_at IS NULL`), keeps unique. A banner in the trash keeps its last position, which no live banner's blocks.
- **A create** puts the banner last, at one more than the largest live position, 0 for the first. It first takes `LOCK TABLE banners IN SHARE ROW EXCLUSIVE MODE`, as a menu item's create does, so two creates never read the same last position. A save never moves a banner, and its request has no position.
- **A move**, `POST /api/admin/banners/{id}/move` with `{ "index": n }`, takes the banner out of the list of the live banners, inserts it at `index`, clamped to the list, and renumbers the list `0..n-1` in the two steps of ADR 0018 §3.3, through `-(position + 1)`. It answers the moved banner. „Fel” and „Le” of the admin list send the index one above or below the banner's place, and only in the list's own order, by place with no filter, where the rows on screen are neighbours.
- **A delete** closes its gap: in the same transaction, after its own `UPDATE`, it reads the live banners again and renumbers them `0..n-1` in their order.
- **A restore** puts the banner last, as a create does, under the same table lock. The place that it had may be another banner's by then, and the list may have changed around it.

### 2. The locks of a move and of a delete

- **The transaction.** A move and a delete run in one transaction at `READ COMMITTED`, whatever the database's default. Before they read the positions, they lock every live banner `SELECT … FOR NO KEY UPDATE`, in the order of the ids, as ADR 0080 §1 locks a menu list. They take no table lock.
- **Two of them** wait for each other, and the second reads the positions that the first committed, so the places stay dense and both count. Both lock in the order of the ids, so they never wait in a cycle.
- **An edit** locks only its own row (ADR 0064 §3), so it waits for a move or a delete, or one of those waits for it, never both.
- **A create or a restore** holds the table lock, which the row locks let through and the reorder's `UPDATE` waits for. A banner that it adds while a move or a delete waits goes after the list, at a position above it. A move keeps the number of live banners, so the places stay dense; a delete reads the live banners again after its own `UPDATE`, which waited for that commit, and renumbers them with the added one.

### 3. A change of place is no content update

ADR 0080 §2's reading, for the banners:

- **A move** changes the `position` of the live banners and no other column. In the same transaction it writes one `reorder` activity entry for the moved banner: the actor, the instant, the banner's alternative text as its label (ADR 0011 §5) and the request id, with no `details` and no `revision_id`. The banners that move with it get no entry. A move that changes no position, to its own place or clamped to it, writes nothing.
- **A delete** writes its `delete` entry for the deleted banner, as every delete does (ADR 0011 §4). The banners after it move up without an entry of their own.
- **No revision, and the audit columns stay.** The place of a banner is none of its fields: its revision holds what its form edits and its „Előzmények” panel shows, the image, the alternative text, the link, the height and the visibility. A move or a delete writes no revision for a banner whose place changes, and leaves its `updated_at`, `updated_by` and version alone.
- **No version, and no stale form.** A move states no version, and it makes no open form of a banner stale: like the steps of ADR 0064 §4, no form prepares it, and its result does not depend on the values that a form shows.
- **A restore** is a trash step: it sets `updated_at` and `updated_by` as every restore does (ADR 0011 §3) and writes its `restore` entry, and its new place is part of that step.

### 4. What this amends

| Text | Change |
|---|---|
| ADR 0011 §2, the `updated_at` row: "set on every update, restore and relation change; not on the account-event writes of section 4", and the `updated_by` row with it | Not on the move of a partner banner, nor on the banners that a move or a delete moves (section 3). |
| ADR 0011 §4, "When": "Every create and update writes one revision in the same database transaction." | The move of a partner banner writes none; its `reorder` entry records it (section 3). |
| ADR 0019 §5, NEW-02: "`position` (editor-defined order)" | The live banners hold the places `0..n-1`; a create and a restore put a banner last, a delete closes its gap, and „Fel” and „Le” move it (section 1). |

Everything else in ADR 0011 holds for the banners: a create and an edit write a revision, a delete and a restore their entries, and only an admin deletes a banner for good. ADR 0064 needs no change: a move is none of the writes that its §2 lists.

## Consequences

- Positive: the banners' order works like the menu's, with the same locks and the same history, so an editor and a reader of the code meet one rule. The places stay dense, so „Fel” and „Le” always move a banner by one place, and a move never makes an open form refuse its save.
- Negative: a banner's „last changed” time and author do not show a move, nor a place that a delete changed; the activity log shows the move, with the account and the instant. A restored banner does not get its old place back, and an editor moves it there with „Fel”.
- Follow-up work: the public endpoint of the banners (ADR 0019 §5, PLT-30) serves the visible live banners by position, then id; it is out of the slice that builds the banners.
- What must be true in code and tests:
  - the live banners hold `0..n-1` after every create, move, delete and restore, and two of them at the same time leave them so;
  - a move and a delete run at `READ COMMITTED` whatever the database's default, and lock every live banner `FOR NO KEY UPDATE`, in the order of the ids, before they read the positions; a create and a restore take the table lock first;
  - a move changes no column but `position`, writes no revision and exactly one `reorder` entry for the moved banner, without `details` and `revision_id`, and a move that changes no position writes nothing;
  - `updated_at` and `updated_by` of every banner that a move or a delete moves are the same after it as before it;
  - a restore puts the banner last.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Write a revision and set the audit columns on every change of place, the register's other option, "No, a move writes versions" | ADR 0011 §2, §4 as written; research: DECISIONS R59 (D269) | Not chosen: "Yes, accept ADR 0082". It is the history that ADR 0080 §2 left out for the menu. An open form of a banner would be refused after a move of another banner, and the „Előzmények” panel would show a version with a field that no form edits. |
| Leave gaps: a delete keeps the other places, and a restore takes its old place back | — | Not proposed: a restored banner's place may be another's by then, and with gaps „Fel” and „Le” would have to skip them, or move a banner by no visible place. |
| A position field in the banner's form | — | Not proposed: an editor would type numbers that collide with other banners', and the server would have to move the others to make room, which is the move of section 1 without its buttons. |
| Lock the whole table for a move | ADR 0080, Alternatives | Not proposed: an edit that holds its row and waits for the table lock with its `UPDATE` would wait for the move, and the move for the edit's row. |

## References

- research: DECISIONS R59 (D269)
- Reads: [ADR 0080](0080-a-menu-move-locked-to-its-own-list-not-a-content-update.md) §1, §2 for the partner banners
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4; [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §3.3; [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1 to §4; [parity.md](../parity.md) NEW-02, PLT-30
