# 0092. Banners' and Diáktoll issues' public switches kept on restore

- Status: Amended by [0097](0097-a-notice-s-end-of-visibility-kept-when-a-version-is-restored.md) (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-18 to item D270 of the third decision register (research: DECISIONS R59 (D270)), on whether restoring an old version of a partner banner, or of a Diáktoll issue, also brings back whether the public site showed it then. D270: "Keep the current switch, like posts and pages". It extends [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §1 and [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §1 to the partner banners' `visible` and the Diáktoll issues' `published`, and amends [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §2 and, for these two resources, the "Revert" bullet of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4.

## Context

| Fact | Source |
|---|---|
| "Visszaállítás erre a változatra" loads a snapshot into the edit form. Nothing is written until the user saves, and the save goes through the normal update path with the reason `revert`. | ADR 0011 §4, "Revert" |
| A partner banner's snapshot holds the five fields of its form: the image, the alternative text, the link, the height and `visible`. The public API serves only the visible banners. | `domain::banners::BannerRevision`; [public-api.md](../public-api.md) §3, §7.15; [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5, NEW-02 |
| A Diáktoll issue's snapshot holds the five fields of its form: the title, the day, the PDF, the cover image and `published`. The public API serves only the published issues. | `domain::diaktoll::DiaktollRevision`; public-api.md §3, §7.17; ADR 0019 §5, NEW-04 |
| A post's revert leaves `published` and `featured` as the form holds them, a page's revert leaves `published` so, and the notice above the form names a switch that the revision had otherwise. "Every other resource's revert loads every field." | ADR 0063 §1; ADR 0073 §1, §2 |

Without a rule of their own, a revert of these two resources would load the switch with the rest: restoring last month's text of a banner could also hide it on the home page, or show a banner that an editor had hidden, and restoring an issue's earlier title could take it off the public list, or list it before it is meant to be. The save would do so without anyone touching the switch.

The maintainer answered on 2026-12-18, with the recommended option:

- **D270**, on whether restoring an old version of a partner banner should keep its „Látható a honlapon” switch as it is now, as for posts and pages, with the same answer for the Diáktoll issues, which have the same kind of switch: "Keep the current switch, like posts and pages" (research: DECISIONS R59 (D270)).

## Decision

### 1. The revert of a banner or an issue leaves its public switch as the form holds it

ADR 0073 §1 holds for a partner banner's `visible` and a Diáktoll issue's `published` as it holds for a page's `published`:

- **What is loaded.** On the edit page of a partner banner or a Diáktoll issue, „Visszaállítás erre a változatra” puts every field of the revision into the form except the public switch, which keeps what the form holds: the record's stored value, or what the editor has set there since the record was read.
- **The notice** above the form names the switch when its value in the form is not the revision's, with the label of its input: „Látható a honlapon” for a banner, „Közzétéve” for an issue (`resources.diaktoll_issues.state.published`, since the field's own label, „Állapot”, names the list column). It follows the form.
- **Taking the loading back.** „Betöltés visszavonása” takes back the loaded fields only, and leaves the switch alone.
- **A newly read record** sets the switch like any input nobody typed into.
- **The save** is an update with `revert_of`, with the switch as the form sends it. The server does not change: it stores what it receives.
- **History.** The revision's snapshot still holds the switch, and the history panel still shows and compares it.

### 2. What this amends

| Text | Change |
|---|---|
| ADR 0073 §2, as it gives ADR 0063 §2: "The post form and the page form list fields [...]. Every other resource's revert loads every field." | The post form, the page form, the partner banner form and the Diáktoll issue form list fields: the banner form lists `visible`, under its input's own label, and the issue form lists `published`, labelled „Közzétéve”. Every other resource's revert loads every field. |
| ADR 0011 §4, "Revert": "'Visszaállítás erre a változatra' loads a snapshot into the edit form." | For a partner banner and a Diáktoll issue, as for a post since ADR 0063 and a page since ADR 0073, it loads the snapshot without the public switch, which keeps what the form holds (section 1). |

Everything else in ADR 0011, ADR 0063 and ADR 0073 holds.

## Consequences

- Positive: restoring a banner's or an issue's earlier version never shows or hides it on the public site by itself. Posts, pages, partner banners and Diáktoll issues behave alike, and the forms keep the switch with the mechanism that the post and page forms use (`keepOnRevert` of `ResourceForm`).
- Negative: an editor who wants a banner's or an issue's earlier visibility back sets the switch by hand. The notice says when the version had it otherwise.
- Follow-up work: none. A later resource with a switch that decides who sees it gets the same rule only through its own decision.
- What must be true in code and tests:
  - a revert on a partner banner's form loads every other field and leaves „Látható a honlapon” as the form holds it, whatever the revision has, and on a Diáktoll issue's form it leaves „Közzétéve” so;
  - the notice names the switch exactly when its value in the form is not the revision's;
  - the save sends the switch as the form holds it, with `revert_of`.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Load the switch with the rest, as ADR 0073 §2 left it for every resource but posts and pages, the register's other option, "Reload it, as built" | research: DECISIONS R59 (D270) | Not chosen: "Keep the current switch, like posts and pages". A restore could show or hide a banner on the home page, or list or hide an issue, when it is saved. |

## References

- research: DECISIONS R59 (D270)
- Extends: [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §1; [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §1
- Amends: [ADR 0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) §2; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4
- Related: [ADR 0019](0019-scope-parity-tracking-retired-features-release-1-additions.md) §5; [ADR 0021](0021-hungarian-only-admin-ui.md); [ADR 0082](0082-the-partner-banners-order-kept-dense-not-a-content-update.md); [parity.md](../parity.md) NEW-02, NEW-04
