# 0109. A file replaced by an upload goes to the media trash

- Status: Accepted (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D191 of the decision register (research: DECISIONS R42 (D191)), on what happens to the file that an upload's „Csere” replaces: "Yes, move the old file to the media trash". It amends [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §6 (the Name conflicts row) and §5 (the Delete row, for what the trash holds). How the media trash itself is built is [ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md), accepted on 2026-12-21 once the maintainer had answered its questions (research: DECISIONS R70 (D328 to D334)).

## Context

| Fact | Source |
|---|---|
| "Name conflicts: backend3 never overwrites silently. The editor picks "replace", which keeps the URL (useful for an updated PDF), or "keep both" [...]." | ADR 0015 §6 |
| "Delete: Moves the file to `media.trash_dir`. A `manage media` holder restores it from the media library's "Lomtár" view. Only the `admin` role can delete it permanently ("Végleges törlés") before the purge. A daily CronJob enqueues the purge of trash older than 30 days, and the worker carries it out." | ADR 0015 §5 |
| As first built, a replaced file was deleted for good once the new one had taken its place, and the upload dialog said so. | `models::media_library::upload` and `media.upload.exists_hint` before this ADR |
| Deleted media-library files appear in the global trash with type „Fájl”, and deleted at and deleted by come from the file's `media_delete` entry. | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8 |
| D191: "Yes, move the old file to the media trash". | research: DECISIONS R42 (D191) |

## Decision

### 1. A replaced file goes to the media trash

- **The URL stays.** „Csere” keeps the URL: the new file takes the place of the old one in one `renameat2` with `RENAME_EXCHANGE`, and the old file, now at the staging name, is moved into `media.trash_dir` with one rename under a trash id of its own, never copied.
- **One transaction.** The upload writes the old file's `media_delete` entry and the new file's `media_upload` entry in one transaction. When they do not commit, the old file comes back from the trash and the exchange is undone: the old file is at its path again, and the new one is gone. When another request has moved the new file or the old one meanwhile, the undo leaves what that request put in their places alone and is logged ([ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md) §2); it never removes the old file, which keeps its name in the trash or in the upload staging folder.
- **An item like a deleted file.** The old file is then an item of the media trash like any deleted file: the media library's „Lomtár” view and the global trash list it, a `manage media` holder restores it, the `admin` role deletes it for good, and the 30-day purge removes it (ADR 0015 §5). Its restore never overwrites the new file (ADR 0015 §6); how a restore and the trash work is [ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md).
- **The dialog says so.** The upload's name-conflict dialog (`media.upload.exists_hint`) says that the old file goes to the media library's trash, from where it can be restored.

### 2. What this amends

| Amended text of ADR 0015 | Change |
|---|---|
| §6, Name conflicts: "replace", which keeps the URL | The replaced file goes to the media trash (section 1), from where it can be restored. |
| §5, Delete: "Moves the file to `media.trash_dir`." | The trash also holds the files that „Csere” replaced, each with its `media_delete` entry, with the same restore, permanent delete and purge. |

Everything else in ADR 0015 holds.

## Consequences

### Positive

- A replaced file can come back, with its URL, until the purge.
- An editor who replaced the wrong file loses nothing.

### Negative

- A replaced file takes room on the volume until the purge, 30 days at most.

### What must be true in code and tests

- A replaced file is in the trash with its `media_delete` entry, written in the upload's transaction with the `media_upload` entry, or neither entry is written and the old file is at its path again; when another request has moved one of the two files meanwhile, the undo removes neither the old file nor what that request put in its place (section 1).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Delete the replaced file for good | ADR 0015 §6 as first built | Not chosen: "Yes, move the old file to the media trash" (D191). |

## References

- research: DECISIONS R42 (D191)
- Amends: [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5, §6
- Related: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5, §8; [ADR 0111](0111-the-media-trash-as-built-folders-whole-the-log-as-its-state.md); [parity.md](../parity.md) FILE-01, NEW-05
