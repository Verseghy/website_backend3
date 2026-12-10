# 0064. Saves refused when the record changed meanwhile

- Status: Accepted (2026-12-09)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D211 of the third decision register (research: DECISIONS R49 (D211)), on whether a save based on a version of a record that someone else has saved since is refused. It generalises the stale `updated_at` check of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §4.4 to every admin update and amends the `409` row of [ADR 0021](0021-hungarian-only-admin-ui.md) §4.

## Context

| Fact | Source |
|---|---|
| An edit form holds the values that it read, and its save replaces every field of the resource's DTO, the ones that the editor did not touch included. | the write contract, recipe 12 of the project skill; `src/dtos/admin/write.rs` |
| Every write that changes what a form shows sets the record's `updated_at` (an update, a revert, a relation, an image, a restore), except a draft's new preview link, which the post form shows but no save of it sends, and which is no content update; the account events of ADR 0011 §4 (a sign-in, a password change, two-factor sign-in) do not set it either. | [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4; [ADR 0068](0068-a-draft-s-new-preview-link-not-a-content-update.md) §1 |
| `updated_at` is the start of the transaction that saved the row, from PostgreSQL's clock, with microseconds. A save that waited for another one's row lock can therefore store an earlier instant than the save it waited for: it does when its transaction started first. | research: DECISIONS R15 (D90); `CLAUDE.md`, "Now comes from the app clock" |
| The canteen week editor refuses a week save when a row no longer carries the `updated_at` it was loaded with, "so two people editing one week cannot overwrite each other silently". No other save compared anything. | ADR 0018 §4.4 |
| An admin save of a record can be several requests: the uploads of an entity image and of a gallery's files, each a save of its own, and then the texts. | `admin/CLAUDE.md`, "Forms"; research: DECISIONS R47 (D205) |
| An editor with a form open while someone else saved the record put back, unnoticed, everything that the other person had saved, a post's „Közzétéve” or an account's roles included. | as built before this ADR |

The maintainer answered on 2026-12-09, with the recommended option:

- **D211**, whether the admin should stop the second of two people who edit the same record from silently replacing the first one's save: "Yes, in every form" (research: DECISIONS R49 (D211)). The answer asks for a Hungarian message, for the second person to keep what they typed, and for a choice between loading the newer version and saving over it on purpose. Real-time editing by several people at once, and merging the two saves field by field, are not part of it.

## Decision

### 1. The version is the record's `updated_at`

- **In every answer.** Every admin answer that holds a record the admin edits holds its `version`: the record's `updated_at`, as an RFC 3339 instant in UTC with the stored microseconds. So far that is a label, an author, a post and an account in the lists, in the record routes and in the answers of their writes, and the own account in `/auth/me` (`MeResponse.version`). The version is opaque to the admin: it compares it for equality and sends it back, and never reads an instant from it.
- **Equality only.** A version names exactly the values that a form read. Since a save that waited for a lock can store an earlier instant than the save it waited for (Context), a later version is not a greater one, and the server never orders two versions.
- **Why not a column of its own.** `updated_at` is already set by every write that changes what a form shows, a draft's new preview link aside (section 4, ADR 0068), and by no account event, so no migration and no second rule for when a version changes are needed.

### 2. Every update states the version it is based on

- **An update** (`PUT` of a record and of the own account) sends `version` beside its DTO and `revert_of`, and `overwrite: true` when the editor chose to save over a newer version (`UpdateRequest`, `AccountRequest`). `version` is required: a body without it, or with one that is not an RFC 3339 instant, is `422 invalid_body`.
- **An image upload of an existing record** (an author's image, a post's index image and gallery images) sends the version as its first multipart part, `fields`, a `VersionRequest` (`{ version, overwrite? }`), before its `file`. A request whose first part is not that is `422 invalid_body`, before the file is read.
- **A single state step** of a record (an account's „Aktiválás” and „Deaktiválás”) sends a `VersionRequest` as its body.
- **A create** states no version: there is nothing to replace. The uploads that follow a create are based on the version that the create answered.

### 3. The server compares on the locked row and answers `409 record_changed`

- **Where.** The save's transaction locks the record's row, compares the stated version with the stored `updated_at`, and only then writes (`models::stale_save`). The lock holds until the commit, so no other save of the record can come in between; a save that waited for the lock reads the row as the other one committed it and is refused. The comparison itself is pure (`domain::stale_save::check`).
- **The answer.** A save over a version that is not the stored one is refused with `409 record_changed`, `field: null` and no `params`, and writes nothing: no field, no revision, no activity entry, no file.
- **On purpose.** A save with `overwrite: true` is not compared. It is an ordinary save with a revision and an entry of its own, so the replaced version stays in the record's history (ADR 0011 §4).
- **Unchanged fields too.** A save whose fields are unchanged from the version that the form read is compared like any other: its values are those of the old version, and saving them would hide the newer one.
- **A single state step that would change nothing** (deactivating a deactivated account) is compared too. A screen that shows another version is stale, and the page takes the answer of each of its steps for its own save (section 5): a step answered without a comparison would hand the page another person's version as its own, and the page's next save would replace that person's work unseen. A step based on the stored version that finds the record as it asks answers as before and writes nothing.
- **Its place among the refusals.** After the refusals that a route answers before it reads the record (the path, the body and, where the route checks them first, the fields) and the `404` of a record that is missing or in the trash, and before the rules that read the stored record: the writer lock and the guards (`403`), a taken name (`409`), an unknown image and `invalid_revert_of` (`422`). So a refused save says first that the record changed, and the editor decides on the newer version. An account's update checks its fields after the guards, so there a save over a newer version with a refused field answers `409 record_changed` too. Each handler's documentation lists its order.
- **Uploads.** An upload looks the record up, and a post's upload checks the writer lock, before it reads the body, as before this ADR, since its version is in the body. It compares the version before it reads the file, on the record as read without a lock, so that a refused upload neither stores nor optimises a file. It compares again on the locked row once the file is stored, and a record saved while the file arrived refuses the upload so too; its file is then an orphan (ADR 0011 §6).
- **The own account.** „Fiókom” compares the version before the current password is checked, so that a page that shows an older version spends no password attempt (ADR 0023 §3), and again on the locked row of the save.

### 4. What is not compared

- **The steps of the trash and the bulk steps of a list** (delete, restore, permanent delete, the bulk deactivation): no form prepares them, and their result does not depend on the values that a form shows. They state no version.
- **A post's new preview token** (ADR 0018 §1.5). The step is no content update: it writes no revision and leaves `updated_at` and `updated_by` alone ([ADR 0068](0068-a-draft-s-new-preview-link-not-a-content-update.md); research: DECISIONS R51 (D224)). So it states no version and moves none, and the open form's next save is not refused for the link that its own „Közzététel” tab replaced.

### 5. What the editor sees

- **The message.** A refused save keeps the form as the editor left it, every typed value included, and shows above the form the Hungarian message of `errors.record_changed` with what the two choices do (`app.form.stale_save`).
- **„Újabb változat betöltése”** reads the record again and puts the stored version into the form, in the place of what the editor typed, and reads its history again. The next save is based on that version.
- **„Mentés így is”** repeats the last save, the button that the editor used included, with the typed values and `overwrite: true`. Only the save's first request that the server stores overwrites; the requests after it are based on that request's answer, so a third save that comes in between them is a new refusal.
- **One mechanism.** Every create and edit form of a resource gets it from `ResourceEdit` and `ResourceForm` (`src/resources/stale-save/`), and the write handlers send the version (`src/data-provider/stale-save.ts`). „Fiókom” shows the same notice with the same two buttons. An account's „Aktiválás” and „Deaktiválás” offer no „Mentés így is”: a refused step shows the message and the screen reads the account again, so the next click is based on what it shows.
- **What a form is based on.** The version of the record that the form was filled with. A new reading of the record, which keeps what the editor typed, moves it only while the form holds no typed value; otherwise the form would be based on a version whose other fields it never showed.
- **The page's own saves.** A save that is several requests (Context) moves the record's version on with each of them, and so do the page's own state steps. The page notes, in memory, each version that one of its own requests was based on and the version that it answered, and bases its next request on the end of that chain, so that it is never refused for what it saved itself; a later save of the same form after a refused text is based on its own upload. Another tab, or another person, is never taken for the page itself. A sign-in on the sign-in page forgets the notes (`admin/CLAUDE.md`, "One sign-out").

### 6. What this amends

| Text | Change |
|---|---|
| ADR 0018 §4.4: every row of a week save "must still carry the `updated_at` it was loaded with; otherwise the whole save is refused" | Generalised to every admin update (sections 1 to 3). The week save, when it is built, answers the same `409 record_changed`. |
| ADR 0021 §4, the `409` row: "a stale `updated_at` (ADR 0018 §4.4)" | A save based on a version of the record that changed meanwhile: `record_changed` (this ADR). |

Everything else in ADR 0011, ADR 0018 and ADR 0021 holds.

## Consequences

- Positive: nobody replaces someone else's save without seeing it. The second editor keeps what they typed and chooses, and a save on purpose leaves the replaced version in the history.
- Positive: the same code and the same notice for every resource, the own account and the canteen week to come.
- Negative: two saves whose transactions start in the same microsecond store the same `updated_at`, and the second would not be refused. Each row's saves are serialised by its row lock, so the second would have to start before the first committed and read the row after it; the window is a microsecond, and no form can prepare a save in it.
- Negative: a save is refused when someone saved fields that the editor did not change, and a save on purpose replaces the other person's fields too: there is no merge field by field, which D211 left out.
- Negative: an image upload that is refused on the locked row, after its file was stored, leaves that file as an orphan, as an upload for a record trashed meanwhile does (ADR 0011 §6).
- Follow-up work: every later slice that adds an admin-editable record, or the canteen week save of ADR 0018 §4.4, sends the version in its answers and states it in its updates, uploads and single state steps, through `models::stale_save` and the admin's shared mechanism; recipe 12 of the project skill has the steps.
- What must be true in code and tests:
  - every answer of an edited record holds its stored `version`, and a save answers the next one;
  - an update, an upload and a single state step based on another version write nothing and answer `409 record_changed`, also when their fields are unchanged from the version that the form read and when a state step would change nothing, unless they say `overwrite`; an update without a readable version, and an upload whose first part is not its version, are `422 invalid_body`;
  - a save that waited for another one's row lock compares with what the other committed;
  - the refusals keep the order of section 3, and an upload refuses before its file is read;
  - the trash steps and the bulk steps state no version, and a state step based on the stored version that would change nothing answers as before;
  - the admin keeps the typed values after a refusal, „Újabb változat betöltése” shows the stored version, „Mentés így is” saves over it with the same button's intent, and the page's own requests never refuse each other.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Last save wins, as built before | research: DECISIONS R49 (D211) | Not chosen: "Yes, in every form". It silently undoes another person's work. |
| A counter column (`lock_version`) on every record | considered while writing this ADR | A migration of every table and a second rule for when it changes, while `updated_at` already changes exactly when a form's values do (section 1). |
| The version in an `If-Match` header | considered while writing this ADR | An upload's multipart body and the account page's request go through the same body readers as the rest of the write contract; a header would be a second path to the same check, which ra-core's data provider and the tests would both have to carry. |
| The record's latest revision number | considered while writing this ADR | Not every write that changes what a form shows writes a revision: a restore from the trash sets `updated_at` and writes only an activity entry (ADR 0011 §3, §4), so a form read before the trash step would not be told. The number is also not on the record's row: every answer, each list row included, would need a lookup in the revisions table, which `updated_at` spares. |
| Comparing the versions by order | considered while writing this ADR | `updated_at` is the start of a transaction: a save that waited for a lock can store an earlier instant (Context), so "newer" cannot be told from "older". |
| Merging two saves field by field, or editing together in real time | research: DECISIONS R49 (D211) | Left out of the answer. |

## References

- research: DECISIONS R49 (D211); DECISIONS R15 (D90)
- Amends: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §4.4; [ADR 0021](0021-hungarian-only-admin-ui.md) §4
- Related: [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) (the `version` members and `VersionRequest` in the bindings); [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4, §6; [ADR 0023](0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §3; [ADR 0068](0068-a-draft-s-new-preview-link-not-a-content-update.md) (the preview token); [parity.md](../parity.md) SHR-18, NEW-05
