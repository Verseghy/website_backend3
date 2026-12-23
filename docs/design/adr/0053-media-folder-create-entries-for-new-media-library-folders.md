# 0053. media_folder_create entries for new media library folders

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D190 of the third decision register (research: DECISIONS R41 (D190)), on whether a new media library folder is recorded in the activity log. It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §1 and §5.

## Context

Two accepted ADRs say different things about a new folder:

| ADR | Text |
|---|---|
| [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5 | Lists "Create folder" among the operations of the media library, and "Every operation writes an activity-log entry […]: actor, operation, old and new path, size." |
| ADR 0011 §1, the media library row | "yes, every upload, rename, move, delete, restore and purge" |
| ADR 0011 §5, the Media row | Has no action for a new folder, and the database allows only the listed actions |

So the media library was first built without an entry for a new folder, and only the server's log named the account and the path.

The maintainer answered on 2026-12-08, with the recommended option:

- **D190**, "Should creating a folder in the media library write an entry in the activity log? Two of your accepted ADRs disagree.": "Log it" (research: DECISIONS R41 (D190)).

## Decision

### 1. A new folder writes `media_folder_create`

- **The action.** `media_folder_create` joins the media actions of ADR 0011 §5, before `media_upload`. Its Hungarian name is „Mappa létrehozása”.
- **The entry.** It is built like every media entry: the account, the request id, and in `details` the `old_path`, `new_path` and `size`. A new folder has no old path and no size, so both are `null`. It has no label and no client address.

Editorial note (2026-12-23, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): "a new folder" means one that somebody creates in the media library, which is what D190 asked about. The first image that the rich-text editor uploads for a post or a page also makes that record's folder ([editor.md](../editor.md) §10.1). That folder gets no `media_folder_create` entry; the upload's `media_upload` entry holds the path with the folder. The register asked about it, and the maintainer answered on 2026-12-23, with the recommended option: "Only the picture's entry, as built" (research: DECISIONS R87 (D394)). The same holds for §2 and for "What must be true in code and tests" below.

### 2. What this amends

| Amended text of ADR 0011 | Change |
|---|---|
| §1, the media library row: "yes, every upload, rename, move, delete, restore and purge" | Reads "yes, every new folder, upload, rename, move, delete, restore and purge". |
| §5, the Media row | Adds `media_folder_create`. |

Everything else in ADR 0011 holds. ADR 0015 does not change.

## Consequences

- Positive: the activity log covers every change that an editor makes in the media library.
- Negative: once a `media_folder_create` entry exists, the migration that adds the action cannot be reverted, because no entry can be deleted.
- Neutral: the manual reverse move of [ADR 0003](0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md) has nothing to undo for a new folder, so its list of media operations stays as it is.
- Follow-up work: none.
- What must be true in code and tests:
  - a new folder writes one `media_folder_create` entry with the account, the request id and the path, and a refused request writes none;
  - a request whose entry cannot be written fails, and its new folder is removed again, unless another request has filled it meanwhile.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No entry (as built), with a correction of ADR 0015 | research: DECISIONS R41 (D190) | Not chosen: "Log it". The activity log would not show who created a folder. |

## References

- research: DECISIONS R41 (D190)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §1, §5
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5; [parity.md](../parity.md) FILE-01
