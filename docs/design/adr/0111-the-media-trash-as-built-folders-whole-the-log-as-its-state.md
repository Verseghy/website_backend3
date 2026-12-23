# 0111. The media trash as built: folders whole, the log as its state

- Status: Accepted (2026-12-21)
- Decision questions: Q1 to Q6 (end of the Context), on how the media library's trash of [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5 is built where neither that ADR nor an answer settles it. The slice that builds the media trash (parity FILE-01, NEW-05) was built as proposed here while the questions were open. The maintainer answered all six on 2026-12-20, each with the recommended option (research: DECISIONS R70 (D328 to D334)); each answer stands under its question. It amends ADR 0015 §5 (the Delete row, section 6). What happens to the file that an upload's „Csere” replaces is decided in [ADR 0109](0109-a-file-replaced-by-an-upload-goes-to-the-media-trash.md), and how several entries are deleted at once in [ADR 0110](0110-deleting-several-media-library-entries-at-once.md); this ADR asks nothing about either.

## Context

| Fact | Source |
|---|---|
| "Delete: Moves the file to `media.trash_dir`. A `manage media` holder restores it from the media library's "Lomtár" view. Only the `admin` role can delete it permanently ("Végleges törlés") before the purge. A daily CronJob enqueues the purge of trash older than 30 days, and the worker carries it out." | ADR 0015 §5 |
| "Before a rename, move or delete, backend3 lists the posts and pages whose content contains the file's path [...]. The editor must confirm [...]. Release 1 does not rewrite links automatically." | ADR 0015 §5, References |
| "Name conflicts: backend3 never overwrites silently." | ADR 0015 §6 |
| Deleted media-library files appear in the global trash "with type "Fájl" and their former path as label (deleted at and deleted by come from the file's `media_delete` entry)". | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8 |
| An activity entry has `entity_type` and `entity_id`, "the record concerned, if any", and for a media operation `details` with "the old and new path and the size". The log is append-only. | ADR 0011 §5 |
| A rename or a move is one `renameat2` with `RENAME_NOREPLACE`, never a copy, and leaves `uploads` and the Diáktoll issues' PDF folder (`FIXED_FOLDERS`) where they are. Folders can be renamed and moved. | ADR 0015 §5; `domain::media_paths`; research: DECISIONS R68 (D309, D315) |
| The rename's and the move's activity labels are „Fájl vagy mappa átnevezése” and „Fájl vagy mappa áthelyezése”. | research: DECISIONS R68 (D317) |
| Asked what the rename and the move should do about the records other than posts and pages that name a library file (a Diáktoll issue's PDF and cover, a partner banner's image, a menu item's link): "Refuse for Diáktoll issues and banners; list menu links". Every media manager sees the titles in the references list: "Keep as built". | research: DECISIONS R68 (D314, D316) |
| `media.trash_dir` is a directory of the volume beside `media.root`, never served. | ADR 0015 §3; `config/*.yaml` |

ADR 0015 speaks of files. The library also lists folders, and its delete must say what happens to one, how an item is found again once its path is free for another entry, and what a restore does when that path is taken or its folder is gone. These questions were asked of the maintainer:

- **Q1.** A folder goes to the trash whole, as one item, and comes back whole; its files cannot be restored one by one (section 1). Or should a folder's files be trashed one by one?
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R70 (D328)).
- **Q2.** A restore whose folder is gone is refused with `409 media.restore_folder_missing`, and the editor restores or creates the folder first (section 3). Or should the restore create the folder?
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R70 (D329)).
- **Q3.** The trash keeps no table: an item has a random trash id, and the activity log is the trash's state (section 2). Or should a `media_trash` table hold the items?
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R70 (D330)).
- **Q4.** The permanent delete checks no reference of a post or a page, and its question says that they stay as they are (section 4). Or should it be refused while a post or a page names the file? And D314 refuses the rename and the move of a file that a Diáktoll issue or a partner banner names: the later slice that builds that refusal refuses the delete into the trash and the permanent delete of such a file too (Follow-up work). Or should those two only warn?
  - Answered on 2026-12-20: for posts and pages "Confirm as built" (D331); for Diáktoll issues and partner banners "Refuse both, as for a rename" (D332), which the `media-references-records` slice builds with those references (research: DECISIONS R70 (D331, D332)).
- **Q5.** A trashed folder is shown with the type „Fájl” too, the name of the `media` type, in the global trash and in the activity log's type filter (section 2). The three steps' activity labels say „Fájl vagy mappa lomtárba helyezése”, „Fájl vagy mappa visszaállítása a lomtárból” and „Fájl vagy mappa végleges törlése”, as D317's labels do.
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R70 (D333)).
- **Q6.** A file that „Csere” replaced is restored only once the new file has left its path (renamed, moved or deleted); until then its restore is `409 media.restore_taken` (section 5).
  - Answered on 2026-12-20: "Confirm as built" (research: DECISIONS R70 (D334)).

Editorial note (2026-12-21, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): this ADR was written as Proposed (2026-12-20), with Q1 to Q6 open. The maintainer accepted it by answering Q1 to Q6 on 2026-12-20, each with the recommended option (research: DECISIONS R70 (D328 to D334)). The only answer that asks for more code is the second part of Q4: the delete into the trash and the permanent delete of a file that a Diáktoll issue or a partner banner names are refused as its rename and move are (D332), and that refusal comes with the `media-references-records` slice, which adds those references (sections 1 and 4, Follow-up work). The same change also records, in sections 2 and 4, the identity rule that every undo of the media library already follows (`models::media_library`, "An undo knows its entry"): a step's undo and checks know its item by the entry that it holds open. That rule adds no choice of its own.

Editorial note (2026-12-21, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): the refusal of D332 is built, with the references of D314 ([ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5, the note on "References", has the codes and the records that count). Where sections 1 and 4 and the Consequences say that a later slice builds it, read that it is built. The delete refuses a file that a Diáktoll issue or a partner banner names, live or in the trash, and a folder on such a path. The permanent delete asks for the item's former path in the same way, but counts only a record that still needs a file of the item: the item holds the file that the record names, and the library has no file at that path now. After „Csere” (section 5), or an upload under the old name, the record shows the new file, and the trashed one can go; and a folder is not kept for a file that it never held. That is a reading of D332's words "while a Diáktoll issue or a partner banner uses the file", built this way, which the maintainer confirmed on 2026-12-22: "As built: only while the record still needs it" (research: DECISIONS R81 (D365)). The item is found first, so a listed row whose item is gone still answers `404 not_found` (section 2). The menu items whose link points at the file are warned of with the posts and pages, and refuse neither step; so are, since 2026-12-22, the notices, the partner banners by their own link and the events ("List them as a warning, block nothing", research: DECISIONS R81 (D366)).

Editorial note (2026-12-22, under [ADR 0001](0001-record-architecture-decisions.md) §5 and §6): the 30-day purge of the media trash is built (`PurgeMediaTrash`, `models::media_library::trash::clean_up`). Where section 6 and the Follow-up work say that a later slice builds it, read that it is built. Once a day the `enqueue_media_trash_purge` task queues the job, and the worker, which has the volume, does the work (ADR 0015 §3, §5; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §3, §4). This ADR leaves the details to that slice, which settled them so:

- **What is due.** An item whose `media_delete` entry is older than 30 days (30 times 24 hours); one that is exactly 30 days old stays. It is deleted as section 4 says, by the same code as the permanent delete by hand, and its `media_purge` entry is the system's.
- **An item that a Diáktoll issue or a partner banner still needs is kept**, by the rule of the permanent delete by hand (the note above). The maintainer decided on 2026-12-22: "Keep it until no record needs it" (research: DECISIONS R81 (D367)). It stays listed and can be restored; each run logs one line that names it by its trash id and says why, and asks again. It holds up no other item.
- **A `<id>.purge` item** is settled by the log. One with its `media_purge` entry is removed at once, whatever its age, since only its removal is left; so a removal that failed is tried again by the very next run. One that is still listed goes back to `<id>`, as the purge's own undo would have put it, and is purged in the same run if it is due, but only once nothing has changed it for 24 hours, because a purge that is under way looks the same. One that no entry lists is an item of the next rule whose purge stopped before its entry; that purge is taken up again at once.
- **An item `<id>` that no entry lists** is deleted 30 days after it was moved there (the later of its modification and status-change times), with a `media_purge` entry whose `old_path` is null when no earlier `media_delete` tells it. That purge is not undone when it fails or is cut off: the rename back would start the 30 days again, because the volume tells the item's age by its last rename. The item keeps the name `<id>.purge`, from which the next run goes on, and a lock in the database lets only one of two runs write its entry. It gets the 30 days of a deleted file and not the 24 hours of a leftover, because it is a file or a folder of an editor that no view shows as deleted: until then an operator can put it back by hand. The maintainer decided on 2026-12-22: "Delete it after 30 days, as built" (research: DECISIONS R83 (D371)). In every environment it also waits until the activity log holds an `import` entry, any one, as the `create_account` task does in production: its entry would otherwise be the first of a new database, which the cut-over import then refuses ([data-migration.md](../data-migration.md) §4.2), and on such a database no record is there yet that could need the item.
- **The limit of the rule before: an item whose former path no entry tells cannot be checked.** A Diáktoll issue or a partner banner names a file by its path. When an earlier `media_delete` tells the item's path (its restore was cut off), the records are asked as for a listed item, and it stays while one needs it. When none does (its delete was cut off before its entry), no record can be asked, and the item is deleted after its 30 days although one may name it. Both must meet in one file: a record saved in the very moment its file went into the trash, and that delete cut off. The run names such an item in the log by its trash id. The same answer covers it: "Delete it after 30 days, as built" (D371), although no record could be asked.
- **A listed row whose item is gone** is cleared once it is due: with a `media_restore` entry when the library has an entry of the item's kind and size at its former path, which nothing has changed for 24 hours (its restore was cut off before its entry), and otherwise with a `media_purge` entry.
- **Everything else in the trash directory stays**: a name that is neither `<id>` nor `<id>.purge`, a symbolic link, a named pipe. The run names such entries in the log and removes none.
- **Without the volume nothing is deleted or cleared.** The job fails when `media.root` is missing, and when the trash directory is missing while a listed item is due: every item would look gone.
- **One run settles at most 1000 items**, the leftovers first and then the oldest; the next run takes the rest. An item that fails does not stop the others: the job fails at its end and names it.

## Decision

### 1. What a delete takes

- **A file or a folder, one item each** (Q1). A folder goes to the trash whole, with everything in it, as one item, and comes back whole. Nothing walks the folder: one item, one rename, one entry.
- **One rename, never a copy.** The item is renamed into `media.trash_dir` with `renameat2` and `RENAME_NOREPLACE`, under a name that is its trash id (section 2). The trash directory must be on the volume of `media.root`: a rename across file systems is refused (`EXDEV`) and reported as a storage failure, never replaced by a copy and a delete.
- **Links.** A symbolic link at the deleted path is not found (`404 not_found`), as everywhere in the library, which never follows or lists one. A link inside a deleted folder goes with the folder as the link, never what it points at.
- **`uploads` and the fixed folders stay.** A delete of `uploads` is `media.top_folder`, and one of a folder of `FIXED_FOLDERS` (so far `uploads/diaktoll`), or of a folder that holds one, is `media.fixed_folder`, the refusals of a rename (`domain::media_paths::trashable_parent`). A file in such a folder may be deleted.
- **The warning comes first.** The admin's delete dialog reads the references of ADR 0015 §5 and waits for them, as the rename's does; with places, its button says „Törlés így is”. The server checks no reference of a post or a page. A file that a Diáktoll issue or a partner banner names, or a folder that holds one, is refused, as D314 refuses its rename and move (Q4, D332); the `media-references-records` slice builds that refusal with those references (Follow-up work).

### 2. The activity log is the trash's state

- **No table** (Q3). The trash keeps no table and no sequence. An item's trash id is a random number from 1 to 2^53 − 1 (a JavaScript-safe integer), drawn again when the name is taken. On the volume the item is `media.trash_dir/<id>`.
- **The entries name the item.** `media_delete`, `media_restore` and `media_purge` carry `entity_type` `media` and the trash id as `entity_id`, the item being "the record concerned" (ADR 0011 §5), and no label. Their `details` are the paths and the size, nothing else: `media_delete` `{"old_path": <former path>, "new_path": null, "size": <bytes, null for a folder>}`, `media_restore` `{"old_path": null, "new_path": <path>, "size": ...}`, `media_purge` like `media_delete`.
- **In the trash** is an item whose latest `media_delete`, `media_restore` or `media_purge` entry is its `media_delete`. The global trash lists it as a „Fájl” row (`resource` `media`, its id the trash id; Q5) with its former path as label, deleted at and by from that entry (ADR 0011 §8). The record-state of the activity log counts the three as delete, restore and purge (`domain::history::RecordState`).
- **No step without its entry.** Each step changes the volume first and commits its entry after; when the entry does not commit, or the request is dropped before the commit, the step is undone on the volume (the rename back, with `RENAME_NOREPLACE`), unless another request has put something else in the item's place by then, which the undo leaves alone and logs.
- **A step's checks know its item by the entry it holds open.** A delete, a restore and a purge open the item as a place only (`O_PATH`, never through a symbolic link) at their first look, before the rename, and hold it until the step is kept or undone; the file that „Csere” replaces is held the same way from before its rename into the trash. Each check by which a step tells whether an entry is its item compares the device and inode number under the name with that open entry (`models::media_library::holds_entry_at`), never the name alone or an inode number read once: the undo renames back only its item, a restore that finds its former path taken or its rename refused asks whether its item is still under its trash name, and a purge removes its purging name only while it holds its item. The renames themselves name the item by its path or its trash name, as a rename or a move of the library does. An inode number kept alone is not enough, because ext4 and xfs give a freed number to the next new file at once, so another request's file could pass for the item; an open entry keeps its number allocated. An entry under an item's name that is neither a folder nor a regular file, a named pipe included, is no item, and opening it as a place never waits.
- **What a crash leaves.** A crash between a step and its entry leaves the volume and the log apart: after a delete's rename, an item in the trash directory that no entry names, which no view lists; after a restore's rename, the item back at its former path while its `media_delete` still lists it in the trash; after the first rename of a purge, a `<id>.purge` item while its `media_delete` still lists it. An item that the operator removes by hand leaves a listed row too. A listed row whose item is gone answers `404 not_found` to its restore and its purge and changes nothing; the 30-day purge clears these (Follow-up work).

### 3. Restore

- **Who.** `manage media`, from the media library's „Lomtár” view, its own route `POST /api/admin/media/{id}/restore` and the bulk `POST /api/admin/media/restore`, or from the global trash.
- **Never over another entry.** The item goes back to its former path with `RENAME_NOREPLACE`. While another entry has that path, or a name that differs only in Unicode normalisation, the restore is `409 media.restore_taken` with the path.
- **Never into a new folder** (Q2). While the folder that held it is gone, the restore is `409 media.restore_folder_missing` with the folder: the editor restores that folder first, or creates it. A restore creates no folder, since a folder that an editor deleted on purpose would come back empty.
- **Once.** Of two restores of one item, one moves it; the other answers `404 not_found`, as a restore after it does, never `media.restore_taken` for the item's own place. A bulk restore takes the items in the list's order, the latest deletion first, so a folder comes back before a file that was deleted from it before it.

### 4. Permanent delete

- **Who.** The `admin` role, from either „Lomtár” view, through the global trash's bulk route or `POST /api/admin/media/{id}/purge`.
- **Only the item.** The purge removes the item, a folder with everything in it, and never follows a link. It checks no reference of a post or a page (Q4, D331): one that names the file keeps its link, which leads nowhere then, as after a delete, and the purge's question says so. A file that a Diáktoll issue or a partner banner names is refused too (section 1, Q4, D332), from the same slice; the editorial note at the end of the Context says which records count.
- **The entry first.** The item is renamed to `<id>.purge`, the `media_purge` entry commits, and only then is it removed, while `<id>.purge` is still the item that the purge holds (section 2); a removal that fails, or finds another entry under that name, is logged and leaves what is there, which no entry lists any more.

### 5. A replaced file

A file that „Csere” replaces goes to the trash with its `media_delete` entry, as ADR 0109 decides, and is an item like any other: sections 2 to 4 hold for it. Its former path holds the new file, so its restore is `409 media.restore_taken` until the editor renames, moves or deletes the new file (Q6).

### 6. What this amends

| Amended text of ADR 0015 | Change |
|---|---|
| §5, Delete: "Moves the file to `media.trash_dir`." | Moves the file or the folder, a folder whole, with the rules of sections 1 to 4. `uploads` and the fixed folders cannot be deleted. |

Everything else in ADR 0015 holds, the 30-day purge included, which a later slice builds. ADR 0011 holds as it is: the trash entries fill its `entity_type` and `entity_id` as for any record, and §8's type „Fájl” names a folder too (Q5).

## Consequences

### Positive

- A deleted file or folder can come back, with its URL, until the purge.
- A folder's delete is one step and one entry, however many files it holds, and its restore cannot leave half a folder.
- The global trash and the activity log show the media trash with the code that every type uses.

### Negative

- A file in a deleted folder is restored only with the folder.
- The trash's state is read from the log, so listing it scans the media entries. Their number is small.
- A crash between a step and its entry can leave an item that only the operator finds, or a listed row whose item is gone, which no admin step clears (section 2); a failed removal leaves a `.purge` item (section 4). The 30-day purge clears them.

### Follow-up work

- Done (2026-12-22, the editorial note at the end of the Context): the 30-day purge of the media trash (ADR 0015 §5, ADR 0016), a later slice, removes the items whose `media_delete` is older, writes their `media_purge` entries, and clears the leftovers of sections 2 and 4: the items in the trash directory that no entry lists, the `.purge` items, and the listed rows whose item is gone. It keeps an item that a Diáktoll issue or a partner banner still needs until no record needs it (research: DECISIONS R81 (D367)). The daily `CronJob` that runs its task is still to come, in the manifests' repository (ADR 0016 §4).
- Done (2026-12-21, the editorial note at the end of the Context): D314 is answered for the rename and the move (research: DECISIONS R68 (D314), "Refuse for Diáktoll issues and banners; list menu links"): a later slice refuses them while a Diáktoll issue or a partner banner names the file, and lists the menu items whose link points at the file as references beside the posts and pages. The answer to Q4 has that slice, `media-references-records`, refuse the delete into the trash and the permanent delete of such a file, or of a folder that holds one, in the same way, with a message that names the issue or the banner (research: DECISIONS R70 (D332), "Refuse both, as for a rename"). Until then the warnings of sections 1 and 4 name posts and pages only, and nothing refuses those deletes.
- D316 is answered "Keep as built" (research: DECISIONS R68 (D316)): every `manage media` holder sees the titles of the posts and pages in the references list, also in the delete's question.
- Done: the maintainer answered Q1 to Q6 on 2026-12-20 (research: DECISIONS R70 (D328 to D334)), and this ADR moved to Accepted on 2026-12-21.

### What must be true in code and tests

- A delete, a restore and a purge each write exactly one entry with the paths and the size, or change nothing; an undo that finds another entry in the item's place leaves that entry alone and is logged.
- Each check by which a step tells whether an entry is its item (the undo, a restore's check of a taken path or a refused rename, the purge's removal after its entry) compares device and inode number with the entry that the step holds open (section 2): the tests give another request's file bytes of its own, so a wrong undo or removal shows by content, and show that a file created under a removed item's name is another entry whatever the file system reuses. A named pipe in an item's place is answered as no item, at once.
- A restore never replaces an entry and never creates a folder; two restores of one item move it once, and the other answers `404 not_found`.
- A delete of `uploads`, of `uploads/diaktoll` or of a folder that holds it changes nothing.
- A delete of a file that a Diáktoll issue or a partner banner names, live or in the trash, or of a folder that holds one, and the permanent delete of an item that holds a file which such a record names and the library has not at its path, change nothing and answer the record (D332). The permanent delete of an item that is gone answers `404 not_found`, whatever a record names.
- Restore needs `manage media` (`403` without it), permanent delete the `admin` role.
- The 30-day purge deletes no item that is 30 days old or younger, none that is known to be needed by a Diáktoll issue or a partner banner (an item whose former path no entry tells cannot be checked), none that no entry lists before the cut-over import has run, and nothing in the trash directory that is no item; it never follows a symbolic link; without the volume it deletes and clears nothing. What a run failed on, the next run tries again, however soon it starts, so `jobs retry` does not succeed over an item that still fails. Whatever step a run was cut off at, a later run finishes it. That is the next one, or, for a listed item left under its purging name without its entry (its purge was cut off there, or its undo failed too, which is logged), the first that starts 24 hours after the rename. Two runs, or a run and a restore or a purge by hand, settle an item once, with one entry.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| A `media_trash` table with a sequence | this ADR (Q3) | A second record of what the log already holds, which a crash could set apart from it. |
| A folder's files trashed one by one | this ADR (Q1) | Many steps and entries for one action, and a restore that could leave half a folder. |
| A restore that creates the missing folder | this ADR (Q2) | It would bring back, empty, a folder that an editor deleted on purpose. |
| A purge refused while a post or page names the file | this ADR (Q4) | The delete has warned already, and the purge's question is the admin's own. |
| For a file that a Diáktoll issue or a partner banner names: only the permanent delete refused, or both steps only warned | register D332 (Q4) | The maintainer chose to refuse both (research: DECISIONS R70 (D332)): either step takes the file from the issue or the banner that names it, as a rename or a move does. |
| An undo that knows its item by the inode number read before the rename | this ADR | ext4 and xfs give a freed inode number to the next new file at once, so another request's file created under the item's name could carry it, and the undo would move that file (section 2). |
| A purge of a listed row whose item is gone that writes its `media_purge` entry anyway | this ADR | A restore still under way has renamed the item back before its entry commits; the log would then call a live file deleted for good. The 30-day purge clears such rows instead. |

## References

- research: DECISIONS R68 (D309, D314, D315, D316, D317); R70 (D328, D329, D330, D331, D332, D333, D334); R81 (D365, D366, D367); R83 (D371)
- Amends: [ADR 0015](0015-media-separate-static-server-media-library-image-optimisatio.md) §5
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §2, §4; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5, §6, §8; [ADR 0016](0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md); [ADR 0109](0109-a-file-replaced-by-an-upload-goes-to-the-media-trash.md); [ADR 0110](0110-deleting-several-media-library-entries-at-once.md); [parity.md](../parity.md) FILE-01, NEW-05
