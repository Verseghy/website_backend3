# 0068. A draft's new preview link, not a content update

- Status: Accepted (2026-12-09)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D224 of the third decision register (research: DECISIONS R51 (D224)), on whether replacing a draft's preview link sets the post's „last changed” time and author and writes a revision. It amends [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2 and §4 for that one step.

## Context

| Fact | Source |
|---|---|
| `updated_at` is set "on every update, restore and relation change; not on the account-event writes of section 4", and `updated_by` names the acting user of the same writes. | ADR 0011 §2 |
| "Every create and update writes one revision in the same database transaction." Only the writes of the sign-in and account flow, with the account side tables, "write no revision and do not change `updated_at` or `updated_by`". | ADR 0011 §4 |
| „Előnézeti link újragenerálása” replaces a draft's `posts.preview_token`, so the old link stops working, and "the activity log records who did it", with a `preview_link_regenerated` entry. | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §1.5; ADR 0011 §5 |
| The token is a secret, since whoever holds a draft's link reads the draft without signing in. No revision snapshot holds it, so a revision written for a new token would repeat the one before it. | ADR 0018 §1.5; `domain::posts::PostRevision` |
| The step was built to change only the token: it writes its activity entry, no revision, and leaves `updated_at` and `updated_by` as they were. | as built, `posts::ActiveModel::regenerate_preview_token` |
| Every save of an existing record states the version that it is based on, the record's `updated_at`, and a save based on a version that is not the stored one is refused with `409 record_changed`. | [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1 to §3 |
| The post form's „Közzététel” tab shows a draft's preview link and replaces it while the form stays open. The link is a read of its own, not a member of the post's answer, and no save of the form sends it. | ADR 0064 §4; `controllers::admin::post_links`; `dtos::admin::posts`; `admin/src/resources/posts/PostLink.tsx` |

The step is not one of the account events of ADR 0011 §4, so as built it followed a reading that ADR 0011 does not state.

The maintainer answered on 2026-12-09, with the recommended option:

- **D224**, "When someone replaces a draft's preview link, should the post keep its „last changed” time and author of the last change as they are, with no new entry in its version history?": "Yes, as built" (research: DECISIONS R51 (D224)). The recommendation's reason: the link is not part of the post's content, the activity log already says who replaced it, and the stale-save guard stays quiet.

## Decision

### 1. Replacing a draft's preview link is no content update

- **What it writes.** `POST /api/admin/posts/{id}/preview-token`, „Előnézeti link újragenerálása” (ADR 0018 §1.5), changes the post's `preview_token` and no other column. `updated_at` and `updated_by` stay as they are, and no revision is written.
- **What records it.** Its `preview_link_regenerated` activity entry, written in the same transaction as the new token, names the account that replaced the link, the instant, the post's title and the request id. The entry has no `revision_id` and never holds the token (ADR 0011 §5).
- **Why.** The token is no content field: no revision holds it, so a revision would repeat the one before it, and a new „last changed” time would show a change that the post's content and history do not have. The account events of ADR 0011 §4 keep their secrets out of the revisions and out of `updated_at` the same way.

### 2. It makes no open post form stale

The version of ADR 0064 is the post's `updated_at`, which the step leaves alone. So the step states no version, is not compared, and moves none (ADR 0064 §4). A form that read the post before the link was replaced saves on the version that it read, the form whose own „Közzététel” tab replaced the link included.

### 3. What this amends

| Text of ADR 0011 | Change |
|---|---|
| §2, the `updated_at` row: "set on every update, restore and relation change; not on the account-event writes of section 4", and the `updated_by` row with it | Not on the replacement of a draft's preview token either (section 1). |
| §4, "When": "Every create and update writes one revision in the same database transaction." | The replacement of a draft's preview token writes none; its activity entry records it (section 1). |

Everything else in ADR 0011 holds. ADR 0018 does not change, and ADR 0064 §4 reads the step by this ADR.

## Consequences

- Positive: a post's revisions and its „last changed” time show only changes of its content. The page that replaced the link saves without a refusal and without reading the post again.
- Negative: the post's „last changed” time and author do not show that its link was replaced. The activity log does, with the account and the instant.
- Follow-up work: none.
- What must be true in code and tests:
  - replacing a draft's preview token changes no column of the post but `preview_token`, `updated_at` and `updated_by` included, and writes no revision;
  - it writes one `preview_link_regenerated` entry, with no `revision_id` and without the token, in the same transaction as the token;
  - the post's answers carry the same `version` after the replacement as before it, and a save based on the version read before the replacement goes through.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Set the „last changed” time and author | research: DECISIONS R51 (D224) | Not chosen: "Yes, as built". The open form would have to read the post again before its next save, or the step would have to state a version and the page note the answer as its own (ADR 0064 §5), for a change that is not the post's content. |
| Write a revision for the new token | considered while writing this ADR | No snapshot holds the token, so the revision would repeat the one before it. |

## References

- research: DECISIONS R51 (D224)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §2, §4
- Related: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §1.5; [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) §1, §4, §5; [parity.md](../parity.md) POS-H06
