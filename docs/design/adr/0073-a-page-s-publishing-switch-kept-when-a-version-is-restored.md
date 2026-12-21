# 0073. A page's publishing switch kept when a version is restored

- Status: Amended by [0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D223 of the third decision register (research: DECISIONS R51 (D223)), on whether restoring an old version of an information page also brings back whether it was published then. It amends [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §2 and, for pages, the "Revert" bullet of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4.

## Context

| Fact | Source |
|---|---|
| "Visszaállítás erre a változatra" loads a snapshot into the edit form. Nothing is written until the user saves, and the save goes through the normal update path with the reason `revert`. | ADR 0011 §4, "Revert" |
| A page's snapshot holds every property that its form edits: the title, the slug, the internal note, the SEO description and `published`. | ADR 0011 §4, "What"; `domain::pages::PageRevision` |
| `published` decides whether the public site serves the page. A hidden page answers `404`, and the menu leaves out the items that link to it. | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §2.2, §3.5 |
| A post's revert leaves `published` and `featured` as the form holds them, and the notice above the form names a switch that the revision had otherwise. Only the post form lists such fields; every other resource's revert loads every field. | ADR 0063 §1, §2 |

Without a rule of its own, a page's revert would load `published` with the rest: restoring a version from before the page was published would turn „Közzétéve” off in the form, and the save would take the page off the website, with every menu item that links to it.

The maintainer answered on 2026-12-09, with the recommended option:

- **D223**, on whether restoring an old version of a page should keep its „Közzétéve” switch as it is now, as for posts: "Yes, keep it like posts" (research: DECISIONS R51 (D223)).

## Decision

### 1. A page's revert leaves `published` as the form holds it

ADR 0063 §1 holds for a page's „Közzétéve” as it holds for a post's switches:

- **What is loaded.** On a page's edit page, „Visszaállítás erre a változatra” puts every field of the revision into the form except `published`, which keeps what the form holds: the page's stored value, or what the editor has set there since the page was read.
- **The notice** above the form names „Közzétéve” when its value in the form is not the revision's: „Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: Közzétéve.” It follows the form.
- **Taking the loading back.** „Betöltés visszavonása” takes back the loaded fields only, and leaves the switch alone.
- **A newly read record** sets the switch like any input nobody typed into.
- **The save** is an update with `revert_of`, with the switch as the form sends it. The server does not change: it stores what it receives.
- **History.** The revision's snapshot still holds `published`, and the history panel still shows and compares it.

A loaded revision may bring back an older slug. On a published page that moves its public address, so the form shows the warning of ADR 0018 §2.3 under the slug input, as for a slug the editor types.

### 2. What this amends

| Text | Change |
|---|---|
| ADR 0063 §2: "Only the post form lists any. Every other resource's revert loads every field, as ADR 0011 §4 says." | The post form and the page form list fields: the page form lists `published`, labelled „Közzétéve” (`enums.page_state.published`), since its field label, „Állapot”, names the list column. Every other resource's revert loads every field. |
| ADR 0011 §4, "Revert": "'Visszaállítás erre a változatra' loads a snapshot into the edit form." | For a page, as for a post since ADR 0063, it loads the snapshot without `published`, which keeps what the form holds (section 1). |

Everything else in ADR 0011, ADR 0063 and ADR 0018 holds.

## Consequences

- Positive: restoring a page's text never hides or publishes it, and never removes its menu items from the site by itself. Pages and posts behave alike.
- Negative: an editor who wants a page's earlier state back sets the switch by hand. The notice says when the version had it otherwise.
- Follow-up work: none. When the page's content joins its form, it is loaded with the other fields (done: the page form's „Tartalom” tab, whose body a revert loads in the editor's form, editor.md §12.4, "As built"; `PageRevision` holds `content` since its schema version 2).
- What must be true in code and tests:
  - a revert on a page's form loads every other field and leaves „Közzétéve” as the form holds it, whatever the revision has;
  - the notice names „Közzétéve” exactly when its value in the form is not the revision's;
  - the save sends the switch as the form holds it, with `revert_of`.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Load `published` with the rest, as ADR 0011 §4 says for every resource | research: DECISIONS R51 (D223) | Not chosen: "Yes, keep it like posts". A restore could hide a published page, and its menu items, when it is saved. |

## References

- research: DECISIONS R51 (D223)
- Amends: [ADR 0063](0063-a-post-s-publishing-switches-kept-when-a-version-is-restored.md) §2; [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4
- Related: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §2.2, §2.3, §2.5; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) PAGE-01, PAGE-02, NEW-06
