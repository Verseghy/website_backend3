# 0056. Deleting several records at once from a list

- Status: Amended by [0110](0110-deleting-several-media-library-entries-at-once.md) (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D194 of the decision register (research: DECISIONS R43 (D194)), on whether the admin's lists let people delete several records together. It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8.

## Context

ADR 0011 §8 gives the global trash bulk actions: "Visszaállítás" and "Végleges törlés" of several records. It names none for the delete, so the resource lists were first built without row selection, and a delete took one record.

The maintainer answered on 2026-12-08:

- **D194**, "Should the admin's lists let people tick several rows and delete them together?": "Yes, on every list that has a trash" (research: DECISIONS R43 (D194)). The answer comes with tick boxes on those lists, one confirmation with the number of records, one „Visszavonás” for all of them, and rules for records that cannot be deleted.

## Decision

### 1. The lists and the selection

- Every resource list with a trash has tick boxes and „Törlés” for the selected rows. The labels are first; each other resource gets it with its trash.
- Only an account that may delete records of the resource sees the tick boxes. „Törlés” shows when the account may delete every selected record ([ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §7).
- Rows in the list's „Lomtár” view cannot be selected. The global trash restores and purges several records.
- Only rows of the page on screen are selected, so at most 100. Another page, order or filter empties the selection, and it is not kept in the browser's store, which all tabs share.

### 2. The requests

| Route | What it does | Who may call it |
|---|---|---|
| `POST /api/admin/<resource>/delete` | Moves live records to the trash | Who may delete one record of the resource |
| `POST /api/admin/<resource>/restore` | Brings records back from the trash: the „Visszavonás” | Who may restore one record of the resource |

- The body is `{"ids": [...]}`, 1 to 100 ids. Any other body is `422 invalid_body` and changes nothing.
- The records are taken in the order of the request, each in its own transaction, by the code that deletes or restores a single record. So each record keeps its own rules and refusals, and each one that moves writes one `delete` or `restore` entry and no revision (ADR 0011 §4). All entries of a request carry its request id.
- The answer is `200` with one result per record: done, or refused with the error that the single route gives. A refused record does not undo the others.
- A database failure ends the request with a `500`. The records before it keep their step.

### 3. What the editor sees

- **The question** gives the number of records, or the name when only one is selected.
- **All moved:** the notice gives the number and offers „Visszavonás”.
- **Some refused:** one notice says how many moved, with „Visszavonás”, and names each refused record with the reason. It stays until it is closed, and the refused rows that are still listed stay selected.
- **All refused:** the notice names each record with the reason, and there is nothing to undo.
- **The request failed:** the notice gives the error, and the list is read again. The admin cannot know which records had already moved, so there is no „Visszavonás”. Those records are in the trash and are restored from there.
- **„Visszavonás”** restores exactly the records that this delete moved, the last one first, because a record may need one that was deleted after it, as a menu item needs its parent (ADR 0011 §3). A record whose restore is refused stays in the trash, and the notice names it with the reason.

### 4. What this amends

| Amended text of ADR 0011 | Change |
|---|---|
| §8, "Delete moves the record to the trash. […] The success notice offers "Visszavonás", which calls restore." | Also holds for the selected rows of a list, with the rules of sections 1 to 3. |
| §8, the indicative routes | Adds the two routes of section 2. |

Everything else in ADR 0011 holds. The media library lists files and folders, not records of a resource, and this ADR does not cover it.

## Consequences

- Positive: clearing out old records takes one question instead of one for each record, and one click undoes it.
- Negative: one wrong click moves up to 100 records. They stay in the trash, so nothing is lost.
- Negative: a delete can end half done, so the notice has to be read.
- Follow-up work: the slice that adds a resource's trash mounts the two routes and uses the shared table (recipe 13 of the project skill).
- What must be true in code and tests:
  - both routes ask for what the resource's single delete and restore ask, and never for `view logs`;
  - a refused record changes nothing and writes no entry, and the records around it move;
  - the undo names the moved records only;
  - no tick box shows in the trash view or to an account that may not delete.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| No, one at a time (recommended) | research: DECISIONS R43 (D194) | Not chosen: "Yes, on every list that has a trash". |
| Only for labels and posts | research: DECISIONS R43 (D194) | Not chosen, for the same answer. |
| One transaction for all records | this ADR | One refused record would keep all the others from being deleted, and the global trash already answers record by record. |
| The global trash's restore as the undo | this ADR | It asks for `view logs`, which an editor may not have. |

## References

- research: DECISIONS R43 (D194)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §4, §7; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) NEW-05, SHR-12
