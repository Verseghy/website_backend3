# 0063. A post's publishing switches kept when a version is restored

- Status: Amended by [0073](0073-a-page-s-publishing-switch-kept-when-a-version-is-restored.md) (2026-12-10) and by [0092](0092-banners-and-diaktoll-issues-public-switches-kept-on-restore.md) (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-09 to item D209 of the third decision register (research: DECISIONS R49 (D209)), on whether restoring an old version of a post also brings back whether it was published and featured. It amends the "Revert" bullet of [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4 for posts.

## Context

| Fact | Source |
|---|---|
| "Visszaállítás erre a változatra" loads a snapshot into the edit form. Nothing is written until the user saves, and the save goes through the normal update path with the reason `revert`. | ADR 0011 §4, "Revert" |
| A post's snapshot holds every editable field, `published` and `featured` among them. | ADR 0011 §4, "What"; `domain::posts::PostRevision` |
| The server compares the submitted `published` and `featured` with the stored ones. An unchanged value needs no extra permission; publishing, unpublishing, any save of a published post and a change of `featured` need `publish posts`. | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §1.2; `domain::authz::check_post_save` |
| The two switches, „Közzétéve” and „Kiemelt”, are on the form's last tab, „Közzététel”; the other fields are on the first three. | ADR 0018 §1; `admin/src/resources/posts/PostForm.tsx` |

The admin was first built as ADR 0011 says: the button put every field of the revision into the form, the two switches included. That had two effects:

- An editor with `publish posts` who restored a version from before the post was published switched „Közzétéve” off on a tab that may not be open, and the save took the post off the website.
- A writer (`edit posts` without `publish posts`) could not save an old version of a draft whose `featured` was different then: the save changed `featured`, which the writer lock refuses (`post.featured_requires_publish`).

The maintainer answered on 2026-12-09, with the recommended option:

- **D209**, "When an editor restores an old version of a post, should that also bring back whether the post was published and featured at that time?": "No, keep both as they are now" (research: DECISIONS R49 (D209)). The recommendation's reason: editors restore a version to get the text back, not to take the post off the website.

## Decision

### 1. A revert leaves `published` and `featured` as the form holds them

- **What is loaded.** On a post's edit page, „Visszaállítás erre a változatra” puts every field of the revision into the form except `published` and `featured`. Those two keep what the form holds: the post's stored values, or what the editor has set there since the page was read. The editor changes them on purpose, on the „Közzététel” tab, before the save or with a later one.
- **The notice.** The notice above the form that names the loaded revision also names each of the two switches whose value in the form is not the revision's, by the label of its switch: „Ezek a mezők a betöltött változatban másként álltak, de a mostani értékük maradt: Közzétéve, Kiemelt.”, and for one switch „Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: Kiemelt.” It states the fact and asks for nothing, since a writer sees both switches read only. It follows the form, so a switch that the editor sets as the revision had it leaves the notice.
- **Taking the loading back.** „Betöltés visszavonása” takes back the loaded fields only. The switches stay as they are.
- **A newly read record.** While a revision is loaded, a newly read post (another editor's save) sets the switches like any input nobody typed into, so they show the stored state; a switch that the editor set keeps that value. The loaded fields stay loaded, as ADR 0011 §4 has them.
- **The save** is an update with `revert_of`, as for every revert: a new revision with the reason `revert`, and the switches as the form sends them. The server does not change. It stores what it receives and checks the writer lock of ADR 0018 §1.2 as for every save, so a save that changes a switch still needs `publish posts`.
- **History.** The revision's snapshot still holds both switches, and the history panel still shows and compares them. Only loading them into the form changes.

So a writer can save an old version of a draft whatever its switches were then, and a post stays published, or featured, until somebody changes the switch. A published post stays read only for a writer: restoring one of its versions still needs `publish posts` (ADR 0018 §1.2).

### 2. The admin's form names the fields it keeps

A resource form lists the fields that a revert leaves as they are (`keepOnRevert` of `ResourceForm`), each with the label of its input when that is not the field's own label. A post's `published` has its own: the switch says „Közzétéve”, the field label is the state's name, „Állapot”. Only the post form lists any. Every other resource's revert loads every field, as ADR 0011 §4 says.

### 3. What this amends

| Text of ADR 0011 | Change |
|---|---|
| §4, "Revert": "'Visszaállítás erre a változatra' loads a snapshot into the edit form." | For a post, it loads the snapshot without `published` and `featured`, which keep what the form holds (section 1). |

Everything else in ADR 0011 holds, and ADR 0018 does not change.

## Consequences

- Positive: restoring a post's text never takes it off the website or changes the featured posts by itself. A writer can bring back an old version of a draft.
- Negative: an editor who wants a post's earlier publishing state back sets the switches by hand. The notice names the ones that differ.
- Negative: a restored version that lacks what publication needs is refused when the post is published. A draft may have no author, a published post must have one (ADR 0018 §1.3), so restoring an authorless draft version of a published post keeps „Közzétéve” on and brings the author back empty, and the save is refused at the author input with `post.author_required` until the editor picks an author or turns „Közzétéve” off. As first built, the same save went through and took the post off the website.
- Follow-up work: none.
- What must be true in code and tests:
  - a revert on a post's form loads every other field, and leaves both switches as the form holds them, whatever the revision has;
  - the notice names exactly the switches whose value in the form is not the revision's, by the labels of the switches, and follows the form;
  - „Betöltés visszavonása” leaves the switches alone; a newly read post sets the switches that the editor did not change;
  - the save sends the switches as the form holds them with `revert_of`, and a writer's save of a draft's old version, featured or not, needs no `publish posts`;
  - a published post's restored version without an author is refused at the author input;
  - another resource's revert loads every field.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Load both switches with the rest (as first built) | research: DECISIONS R49 (D209) | Not chosen: "No, keep both as they are now". A restore could take a post off the website when it is saved, and a writer could not save an old version of a draft whose switches differed. |
| Keep the switches, and say nothing about them | not offered; considered while writing this ADR | The editor would not know that the version had them otherwise; the notice names them once, beside the revision's number. |

## References

- research: DECISIONS R49 (D209)
- Amends: [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §4
- Related: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §1.2, §1.3; [ADR 0007](0007-authorization-four-roles-enforced-on-every-operation.md) §5; [ADR 0021](0021-hungarian-only-admin-ui.md); [parity.md](../parity.md) POS-H04, NEW-06
