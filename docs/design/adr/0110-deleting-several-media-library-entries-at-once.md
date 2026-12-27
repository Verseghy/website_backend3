# 0110. Deleting several media library entries at once

- Status: Accepted (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D202 of the decision register (research: DECISIONS R46 (D202)), on whether the bulk delete of [ADR 0056](0056-deleting-several-records-at-once-from-a-list.md) also covers the files and folders of the media library, which ADR 0056 §4 left out: "Yes, files too". It amends ADR 0056 §4.

## Context

| Fact | Source |
|---|---|
| Every resource list with a trash has tick boxes and „Törlés” for the selected rows; one question, one request, one notice with „Visszavonás”, which restores exactly what moved, the last one first; each record is taken on its own, and the answer has one result per record. | ADR 0056 §1 to §3 |
| "The media library lists files and folders, not records of a resource, and this ADR does not cover it." | ADR 0056 §4 |
| A media library entry is named by its path; a deleted one gets a trash id, and its restore needs `manage media`. | [ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md) §2, §3 |
| D202: "Yes, files too". | research: DECISIONS R46 (D202) |

## Decision

### 1. The selection

- The media library's folder view has tick boxes, for an account that may list it, which is one with `manage media`; „Törlés” of the ticked entries shows to an account that may delete them, the same permission.
- Only entries of the folder on screen are ticked; another folder empties the selection, which is not kept in the browser's store. A folder is listed whole, so more than 100 entries can be ticked; the toolbar then says that one delete takes at most 100, and offers no button.
- The media trash's „Lomtár” view has tick boxes too, for „Visszaállítás” and „Végleges törlés” of several items, as the global trash has.

### 2. The requests

| Route | What it does | Who may call it |
|---|---|---|
| `POST /api/admin/media/delete` | Moves entries to the media trash | `manage media` |
| `POST /api/admin/media/restore` | Brings items back from the media trash: the „Visszavonás” | `manage media` |

- The delete's body is `{"paths": [...]}`, 1 to 100 paths; the restore's is `{"ids": [...]}`, 1 to 100 trash ids, as ADR 0056 §2's. Any other body is `422 invalid_body` and changes nothing.
- The entries are taken in the order of the request, each on its own, by the code of the single delete or restore (ADR 0111), so each keeps its refusals. The answer is `200` with one result per entry: the delete's `{"path", "id", "refusal"}`, with the trash id of a moved entry, and the restore's that of ADR 0056 §2. A refused entry does not undo the others.
- The single row's delete is the same route with one path.

### 3. What the editor sees

ADR 0056 §3 holds as it is: the question gives the number of entries (or the path when there is one) and, read when it opens, the entries that posts or pages name with the number of their places (ADR 0015 §5, References; its button says „Törlés így is” then); the notice gives what moved, with one „Visszavonás” that restores those items by their trash ids, the last one first, and names each refused entry with the reason.

Editorial note (2026-12-22, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): the question names menu items beside posts and pages, and names apart the entries that stay because a Diáktoll issue or a partner banner names them (research: DECISIONS R68 (D314), R70 (D332); [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5, the note on "References"). It counts notices, partner banners' own links and events among the places of the others (research: DECISIONS R81 (D366)).

Editorial note (2026-12-27, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6), the question for many entries as built. Nothing that this ADR decides changes: the editor sees the same lists, and the delete is the same request.

- **One read for all ticked entries.** The question is one request, `POST /api/admin/media/references` with `{"paths": [...]}`, 1 to 100 paths as the delete's, for `manage media`; any other body is `422 invalid_body`. The server reads the texts of posts, pages, menu items, notices, partner banners and events once for all of them, one row after the other, and looks each address of the library that it finds up among the entries (`models::media_library::references`). So a hundred entries cost about what one costs, and hold one connection of the pool at a time.
- **A `POST` that changes nothing.** A hundred paths with every accent encoded can be longer than an address may be. The route writes no activity entry.
- **One result per path.** The answer is `200` with `{"path", "references", "refusal"}` for each path, in the request's order: what `GET /api/admin/media/references?path=` lists for the path, which the dialogs of one entry go on asking, or why there is no list. An entry that somebody else has deleted meanwhile is `not_found` there, and the others still get their lists; the dialog says that it could not look at every entry, as it did before.
- What is said below of up to 100 requests, under Consequences and under Alternatives, is how the question was built first.

### 4. What this amends

| Amended text of ADR 0056 | Change |
|---|---|
| §4, "The media library lists files and folders, not records of a resource, and this ADR does not cover it." | The media library is covered, with the rules of sections 1 to 3. |

## Consequences

- Positive: clearing out a folder takes one question, and one click undoes it.
- Negative: the question reads the references of each ticked entry, up to 100 requests, before its button acts (one request since 2026-12-27; the second note in section 3).
- What must be true in code and tests:
  - both routes ask for `manage media` and never for `view logs`;
  - a refused entry changes nothing and writes no entry, and the entries around it move;
  - the undo names the moved items only, by their trash ids.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| One entry at a time | research: DECISIONS R46 (D202) | Not chosen: "Yes, files too". |
| The global trash's restore as the undo | ADR 0056 | It asks for `view logs`, which an editor may not have. |
| One reference read for all ticked entries | this ADR | The references route takes one path; a route for several is a change of its own, which the number of ticked entries does not yet need. Built on 2026-12-27; the second note in section 3. |

## References

- research: DECISIONS R46 (D202)
- Amends: [ADR 0056](0056-deleting-several-records-at-once-from-a-list.md) §4
- Related: [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §4, §7; [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5; [ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md); [parity.md](../parity.md) FILE-01, NEW-05
