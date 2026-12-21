# 0097. A notice's end of visibility kept when a version is restored

- Status: Accepted (2026-12-19)
- Decision questions: none: records the maintainer's answer of 2026-12-18 to item D280 of the third decision register (research: DECISIONS R62 (D280)), on whether restoring an old version of a home-page notice also brings back the end of its visibility. D280: "Yes, keep the current end". It extends [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §1 to the notices' `visible_until`, and amends ADR 0092 §2 and, for notices, the "Revert" bullet of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4. Section 3 records the answers of 2026-12-18 to item D279 (research: DECISIONS R62 (D279)), on where the time that an editor types for a notice's end becomes an instant, and of 2026-12-19 to item D286 (research: DECISIONS R64 (D286)), on where that answer is written down, and amends the "Wire formats" table of [ADR 0010](0010-all-instants-stored-as-timestamptz.md) and the sentence after it, and the row "Instants other than event start and end (admin API)" of [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §3, which restates ADR 0010's rule (research: DECISIONS R64).

## Context

| Fact | Source |
|---|---|
| "Visszaállítás erre a változatra" loads a snapshot into the edit form. Nothing is written until the user saves, and the save goes through the normal update path with the reason `revert`. | ADR 0011 §4, "Revert" |
| A notice's snapshot holds the four fields of its form: the message, the link, the priority and the end of the visibility, `visible_until` („Látható eddig”), stored as an instant and sent to the admin as the Europe/Budapest wall time of an event's times. The public API serves a notice only until its end has passed. | `domain::notices::NoticeRevision`; [ADR 0010](0010-all-instants-stored-as-timestamptz.md); research: DECISIONS R62 (D279); [public-api.md](../public-api.md) §7.14; [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5, NEW-01 |
| A post's, a page's, a partner banner's and a Diáktoll issue's revert leave the switch that says who sees the record as the form holds it, and the notice above the form names it when the revision had it otherwise. "Every other resource's revert loads every field." | [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §1; [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §1; ADR 0092 §1, §2 |

A notice has no switch, but its end does the same work: it decides until when the home page shows the notice, not what the notice says. Without a rule of its own, a revert would load it with the rest: restoring last week's wording could bring back an end that has passed, which takes the notice off the home page when it is saved, or one later than the editor set since, which keeps it there longer. The save would do so without anyone touching the field.

The maintainer answered on 2026-12-18, with the recommended option:

- **D280**, on whether restoring an old version of a notice should keep its current „Látható eddig”, as banners and Diáktoll issues keep their public switch: "Yes, keep the current end" (research: DECISIONS R62 (D280)).

The same day the maintainer settled how the end travels between the admin and the server, and on 2026-12-19 where that answer is written down, both with the recommended option:

- **D279**, on whether the admin turns the time that an editor types for „Látható eddig” into an instant in the browser, or sends it as Budapest's wall time for the server to convert: "Convert on the server, as the events do" (research: DECISIONS R62 (D279)). Its option said that ADR 0010 would stay as written, which was wrong in one place: ADR 0010's "Wire formats" table gives the zone-less Europe/Budapest wall time to the event's start and end alone, and the sentence after it says: "The only zone-less date-times on the wire are the event fields, and their zone is Europe/Budapest by definition."
- **D286**, on whether this ADR amends that table so that it also names a notice's end, or a separate ADR does: "Amend it in ADR 0097" (research: DECISIONS R64 (D286)). Section 3 is that amendment. [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §3 restates ADR 0010's rule for the types that the DTOs generate, in its row "Instants other than event start and end (admin API)": `DateTime<Utc>`, RFC 3339 in UTC. The same answer covers that row, so section 3 amends it too (research: DECISIONS R64).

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

### 3. A notice's end on the admin API's wire: ADR 0010's "Wire formats" and ADR 0005 §3 amended

By D279, "Convert on the server, as the events do", the admin API sends and takes a notice's `visible_until` as an event's start and end travel: the zone-less Europe/Budapest wall time `YYYY-MM-DD HH:MM:SS`, through `EventWallTime`. The server converts it to and from the stored instant in `domain::budapest` by ADR 0010 point 6: a wall time of the repeated autumn hour is its earlier instant, `+02:00`, and one that the spring change skips is refused on its field. The admin converts nothing. By D286, "Amend it in ADR 0097", this section records that in ADR 0010, and in the row of ADR 0005 §3 that restates ADR 0010's rule (research: DECISIONS R64):

| Text | Change |
|---|---|
| ADR 0010, "Wire formats", the row "Event start and end", column "Admin API (`/api/admin`)": "the same naive Europe/Budapest format; the server converts in both directions" | The cell stays as it is for the events and also covers a notice's end of the visibility, `visible_until`: the zone-less Europe/Budapest wall time `YYYY-MM-DD HH:MM:SS` (`EventWallTime`), which the server converts in both directions in `domain::budapest` by point 6. On the admin API the row "Any other instant" no longer covers it. The public API is unchanged: it sends a notice's end as an instant, RFC 3339 in UTC with `Z` (row "Any other instant"; [public-api.md](../public-api.md) §6.11). |
| ADR 0010, the sentence after the table: "The only zone-less date-times on the wire are the event fields, and their zone is Europe/Budapest by definition." | The only zone-less date-times on the wire are the event fields and, on the admin API, a notice's end of the visibility, `visible_until`; their zone is Europe/Budapest by definition. |
| [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §3, "Wire rules the generated types must follow", the row "Instants other than event start and end (admin API)": "`DateTime<Utc>`, serialized by chrono's serde support as RFC 3339 in UTC. [ADR 0010](0010-all-instants-stored-as-timestamptz.md) owns the time policy. ts-rs must describe the field as `string`." | The row covers the admin API's instants other than an event's start and end and a notice's end of the visibility, `visible_until`; its rule holds for them as written. A notice's end goes over the admin API as an event's start and end do, by the row "Event wall times (public and admin API)": through the same newtype, `EventWallTime`, which serializes as the zone-less Europe/Budapest `YYYY-MM-DD HH:MM:SS` and carries `#[ts(type = "string")]`, and which the server converts in both directions, so that the admin never converts it itself. That row's schema override belongs to the OpenAPI document, which describes the public API alone (§2: an admin API type derives no schema), so it concerns no notice's end on the admin API; the newtype gains it with the first public DTO that uses it. The row "Instants other than event start and end (public API)" is unchanged and still covers a notice's end on the public API. |

Point 6 is unchanged, and so is everything else in ADR 0010 as ADR 0041 amends it: this section changes which fields the table names, not how a wall time becomes an instant. Everything else in ADR 0005 holds as ADR 0025 amends it; the row "Event wall times (public and admin API)" keeps its rule, which a notice's end on the admin API now follows as an event's start and end on the admin API do.

## Consequences

- Positive: restoring a notice's earlier wording never takes it off the home page or keeps it there longer by itself. Notices behave as posts, pages, partner banners and Diáktoll issues do, with the mechanism that their forms use (`keepOnRevert` of `ResourceForm`).
- Positive (section 3): every conversion between a Budapest wall time and an instant stays in the one module of ADR 0010 point 5, so no browser's time-zone data can disagree with the server's, and ADR 0010's table and ADR 0005 §3 name every zone-less date-time on the wire again.
- Negative: an editor who wants a notice's earlier end back types or picks it by hand. The notice above the form says when the version had another one.
- Negative (section 3): the type that carries a notice's end keeps the events' name, `EventWallTime`, because the events' admin binding is imported by that name.
- Follow-up work: none. A later resource with a field that decides who sees it, or until when, gets the same rule only through its own decision. A later zone-less date-time on the wire needs its own amendment of ADR 0010's table and of ADR 0005 §3, as this one.
- What must be true in code and tests:
  - a revert on a notice's form loads every other field and leaves „Látható eddig” as the form holds it, whatever the revision has;
  - the notice names the field exactly when its value in the form is not the revision's;
  - the save sends the end as the form holds it, with `revert_of`;
  - the admin API answers a notice's end, in its record, its list and its history, as the Budapest wall time `YYYY-MM-DD HH:MM:SS` of the stored instant, and reads it only in that form: any other, an RFC 3339 instant included, is the body's refusal, `invalid_body`;
  - a save converts the end by ADR 0010 point 6: the repeated autumn hour takes its earlier instant, and a time that the spring change skips is `422 field_invalid_time` on its field;
  - the admin sends the wall time that the form holds and converts nothing.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Load the end with the rest, as ADR 0092 §2 left it for every resource but posts, pages, partner banners and Diáktoll issues, the register's other option | research: DECISIONS R62 (D280) | Not chosen: "Yes, keep the current end". A restore could bring back an end that has passed, and take the notice off the home page when it is saved. |
| The admin turns the typed end into an instant with the browser's Europe/Budapest rules and sends it as RFC 3339, which would have amended ADR 0010 point 5; D279's other option | research: DECISIONS R62 (D279) | Not chosen: "Convert on the server, as the events do". The browser would be a second place that converts, and a third reader of time-zone rules beside the two of [ADR 0041](0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md). |
| Make the amendment of section 3 in an ADR of its own, D286's other option | research: DECISIONS R64 (D286) | Not chosen: "Amend it in ADR 0097". It is one row and one sentence of ADR 0010, and the row of ADR 0005 §3 that restates them, about the field that this ADR already covers. |

## References

- research: DECISIONS R62 (D279, D280)
- research: DECISIONS R64 (D286; ADR 0005 §3)
- Extends: [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §1
- Amends: [ADR 0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) §2; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4; [ADR 0010](0010-all-instants-stored-as-timestamptz.md), "Wire formats" (the admin column of the event row and the sentence after the table); [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §3 (the row "Instants other than event start and end (admin API)")
- Related: [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md); [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md); [ADR 0041](0041-budapest-midnight-parity-and-a-two-sided-tz-data-procedure.md); [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) NEW-01; [public-api.md](../public-api.md) §6.11
