# 0097. A notice's end of visibility kept when a version is restored

- Status: Accepted (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-18 to item D280 of the third decision register (research: DECISIONS R62 (D280)), on whether restoring an old version of a home-page notice also brings back the end of its visibility. D280: "Yes, keep the current end". It extends [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §1 to the notices' `visible_until`, and amends ADR 0092 §2 and, for notices, the "Revert" bullet of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4.

## Context

| Fact | Source |
|---|---|
| "Visszaállítás erre a változatra" loads a snapshot into the edit form. Nothing is written until the user saves, and the save goes through the normal update path with the reason `revert`. | ADR 0011 §4, "Revert" |
| A notice's snapshot holds the four fields of its form: the message, the link, the priority and the end of the visibility, `visible_until` („Látható eddig”), stored as an instant and sent to the admin as the Europe/Budapest wall time of an event's times. The public API serves a notice only until its end has passed. | `domain::notices::NoticeRevision`; [ADR 0010](0010-all-instants-stored-as-timestamptz.md); research: DECISIONS R62 (D279); [public-api.md](../public-api.md) §7.14; [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5, NEW-01 |
| A post's, a page's, a partner banner's and a Diáktoll issue's revert leave the switch that says who sees the record as the form holds it, and the notice above the form names it when the revision had it otherwise. "Every other resource's revert loads every field." | [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §1; [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §1; ADR 0092 §1, §2 |

A notice has no switch, but its end does the same work: it decides until when the home page shows the notice, not what the notice says. Without a rule of its own, a revert would load it with the rest: restoring last week's wording could bring back an end that has passed, which takes the notice off the home page when it is saved, or one later than the editor set since, which keeps it there longer. The save would do so without anyone touching the field.

The maintainer answered on 2026-12-18, with the recommended option:

- **D280**, on whether restoring an old version of a notice should keep its current „Látható eddig”, as banners and Diáktoll issues keep their public switch: "Yes, keep the current end" (research: DECISIONS R62 (D280)).

## Decision

### 1. The revert of a notice leaves its end of the visibility as the form holds it

ADR 0092 §1 holds for a notice's `visible_until` as it holds for a partner banner's `visible`:

- **What is loaded.** On a notice's edit page, „Visszaállítás erre a változatra” puts every field of the revision into the form except the end of the visibility, which keeps what the form holds: the record's stored end, none included, or what the editor has typed or picked there since the record was read.
- **The notice** above the form names the field when its value in the form is not the revision's, with the label of its input, „Látható eddig”. It follows the form, so an end that the editor sets as the revision had it leaves the notice.
- **Taking the loading back.** „Betöltés visszavonása” takes back the loaded fields only, and leaves the end alone.
- **A newly read record** sets the end like any input nobody typed into.
- **The save** is an update with `revert_of`, with the end as the form sends it. The server does not change: it stores what it receives.
- **History.** The revision's snapshot still holds the end, and the history panel still shows and compares it.

### 2. What this amends

| Text | Change |
|---|---|
| ADR 0092 §2, as it gives ADR 0073 §2: "The post form, the page form, the partner banner form and the Diáktoll issue form list fields [...]. Every other resource's revert loads every field." | The post form, the page form, the partner banner form, the Diáktoll issue form and the notice form list fields: the notice form lists `visible_until`, under its input's own label. Every other resource's revert loads every field. |
| ADR 0011 §4, "Revert": "'Visszaállítás erre a változatra' loads a snapshot into the edit form." | For a notice, as for a post, a page, a partner banner and a Diáktoll issue, it loads the snapshot without the field that says who sees the record or until when, here the end of the visibility, which keeps what the form holds (section 1). |

Everything else in ADR 0011, ADR 0063, ADR 0073 and ADR 0092 holds.

## Consequences

- Positive: restoring a notice's earlier wording never takes it off the home page or keeps it there longer by itself. Notices behave as posts, pages, partner banners and Diáktoll issues do, with the mechanism that their forms use (`keepOnRevert` of `ResourceForm`).
- Negative: an editor who wants a notice's earlier end back types or picks it by hand. The notice above the form says when the version had another one.
- Follow-up work: none. A later resource with a field that decides who sees it, or until when, gets the same rule only through its own decision.
- What must be true in code and tests:
  - a revert on a notice's form loads every other field and leaves „Látható eddig” as the form holds it, whatever the revision has;
  - the notice names the field exactly when its value in the form is not the revision's;
  - the save sends the end as the form holds it, with `revert_of`.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Load the end with the rest, as ADR 0092 §2 left it for every resource but posts, pages, partner banners and Diáktoll issues, the register's other option | research: DECISIONS R62 (D280) | Not chosen: "Yes, keep the current end". A restore could bring back an end that has passed, and take the notice off the home page when it is saved. |

## References

- research: DECISIONS R62 (D280)
- Extends: [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §1
- Amends: [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §2; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4
- Related: [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md); [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md); [ADR 0010](0010-all-instants-stored-as-timestamptz.md); [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) NEW-01
