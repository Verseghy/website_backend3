# 0114. Two lists of the posts' bodies on the sign-off sheet

- Status: Amended by [0138](0138-the-pages-on-the-two-lists-of-the-sign-off-sheet.md) (2026-12-24)
- Decision questions: Q1 (end of the Context), on two lists that the editors' sign-off sheet gains beside the fields that [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3 names. The change that imports the posts' bodies built the lists as proposed here while the question was open. The maintainer answered it on 2026-12-22 with the recommended option, as item D370 of the third decision register (research: DECISIONS R83 (D370)); the answer stands under the question. It amends the second and third bullets of ADR 0047 §3.

## Context

| Fact | Source |
|---|---|
| The sheet, `signoff.md`, is the only part of an import run that leaves staging. ADR 0047 §3 names its fields: per defect, the row ids, the paths on the live site and the proposed resolution. Their values come from "types that hold only legacy ids, calendar days, instants, SHA-256 digests, index image paths of the legacy shape, a closed set of fixed words", and public paths. | ADR 0047 §3, as [ADR 0052](0052-duplicate-labels-linked-on-the-sign-off-sheet.md) amends it |
| A detector that needs another column on the sheet adds it with its own test. The two lists belong to no detector, because neither case is a defect of §8.1: both are imported as they are, need no entry and stop nothing. | ADR 0047 §3; [data-migration.md](../data-migration.md) §7.1, §8.1 |
| The host backend.verseghy-gimnazium.net has no DNS record. N6 rewrites its upload links; every other occurrence in a body is reported and not changed. The count over the full dump is known after the first dry run. | data-migration.md §7.1 (N6), §13 item 4 |
| Of the 110 images in a harvest of 500 posts, 9 have no `alt` and 14 have an empty one. The importer never invents the text, and the new editor asks for it at the next save of the post. | data-migration.md §7.1; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §2 |
| Run reports stay private, so an editor never sees `report.md`, which shows every such occurrence and image. | data-migration.md §8.2, §11.3 |

The decision register asked (research: decision register D61): "Will the editors confirm the D1 and D5 lists and decide the D2 authors for posts 55, 61 and 66, the D6 kept rows, the D8 survivors, any D10 hidden pages and post 70's index image? Will they also choose which dead-host links and missing alt texts they fix in the current admin before the final dump?" The maintainer answered on 2026-10-25: "Sign as proposed" (research: DECISIONS R9 (D61)). The question takes for granted that the editors know which posts these are. Neither it nor the answer says that the sheet tells them.

The change that built the import step of the posts' bodies put the two lists on the sheet and asked the maintainer:

- **Q1, the lists.** "May the editors' sign-off sheet also list, after the defects, the posts whose text still names the dead host, with the number of occurrences, and the posts with images without alternative text, with the place of each image? Each row would hold only the post's number, its public page (none for a draft) and those numbers, never a link, a file name or a text of the post, and would ask for no approval."
  - Answered on 2026-12-22: "Yes, both lists as built" (research: DECISIONS R83 (D370)).

## Decision

### 1. The sheet ends with two lists of the posts' bodies (Q1)

A run that has normalised the bodies of the posts writes both lists after the last defect, each with a heading, a sentence on what the editors can do, and one table row per post in the order of the ids, or a sentence that there is none. A run that stopped earlier has no list.

| List | A post is on it when | Its cells |
|---|---|---|
| The dead host | its normalised body still names backend.verseghy-gimnazium.net in an attribute or a text | the post's id; `/posts/<id>` for a published post, `-` for a draft; the number of occurrences |
| Images without alternative text | its normalised body has an image without `alt`, or with an empty or white-space-only one | the post's id; the same path or `-`; the place of each such image |

- **The place** is the image's number, from 1, among the images that the import keeps. An image that the import drops, for example one from another host, does not count, so the image can stand further back in the current admin. The text of the list says so.
- **No approval.** The lists ask for none. The editors choose what they fix in the current admin before the final dump, and the rest is imported as it is.
- **No content.** The types behind the lists (`BodyLists`, `DeadHostPost` and `ImagesPost` in `src/domain/import_mysql/signoff.rs`) hold ids, a published flag and numbers only. The excerpts and the `src` of the images stay in the private report.

The text is Hungarian, like the rest of the sheet (research: DECISIONS R38 (D163)). The bodies of the pages are not on the lists: the step that imports them brings its own question if it needs one.

### 2. What this amends

| Amended text of ADR 0047 §3 | Change |
|---|---|
| The second bullet: "per defect, the row ids, the paths to open on the live site […] and the proposed resolution of each instance […], and each row that the editors fixed in the source as its entry pins (D3)" | Gains: "and, after the defects, the two lists of the posts' bodies (ADR 0114)". |
| The third bullet: "Their values come from types that hold only legacy ids, calendar days, instants, SHA-256 digests, index image paths of the legacy shape, a closed set of fixed words […], and those […] kinds of public path." | Gains: "and, in the two lists of the posts' bodies, the number of occurrences and the places of images". |

Everything else in ADR 0047 and ADR 0052 holds.

## Consequences

- Positive: the editors get every case that D61 asks them to choose from on the sheet that they already receive, and nobody has to copy post numbers out of a private report.
- Negative: the sheet grows by one row per post on a list, and it mixes cases that need an approval with cases that need none; the headings and the texts keep the two apart.
- Negative: an editor finds an image by its place alone, because the sheet shows no file name, and the place can be lower than in the current admin when the import drops an image.
- Follow-up work: none.
- What must be true in code and tests:
  - a property test holds every row of the two lists to an id, the post's own path or `-`, and numbers, and every other line to the fixed texts, for any lists (`the_lists_of_the_bodies_hold_ids_and_numbers_only` in `src/domain/import_mysql/signoff.rs`);
  - a dropped image does not count in a place, and the text of the list says so (`an_image_that_the_import_drops_does_not_count_in_a_place_on_the_sheet` in `src/domain/import_mysql/bodies.rs`);
  - a whole run over synthetic rows shows a draft without a path, and no address or text of a body (`tests/tasks/import_post_bodies.rs`).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep the cases in the private report, and let somebody pass the post numbers on | research: third decision register D370 | Not chosen: "Yes, both lists as built". It costs a hand copy after every dry run that changes them, and the editors' sheet would look complete without them. |
| Show the link and the image's file name on the sheet too | research: third decision register D370 | Not chosen: "Yes, both lists as built". It would make the correction easier, but it puts content of the bodies, drafts included, on a sheet that leaves staging, which ADR 0047 §3 rules out but for D6's dish names. |
| Make both cases defects with entries | not offered; considered while writing this ADR | An entry would have to approve what the import does not change, and the nightly run would stay red over cases that may stay as they are. |

## References

- research: DECISIONS R83 (D370, the answer of 2026-12-22); research: third decision register D370 (the question, its context and the options)
- research: DECISIONS R9 (D61, the answer of 2026-10-25); research: decision register D61 (the question)
- research: DECISIONS R38 (D163, the Hungarian sheet)
- Amends: [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3, its second and third bullets
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §2; [ADR 0017](0017-legacy-data-import-normalisation-and-defect-resolution.md) §3; [ADR 0052](0052-duplicate-labels-linked-on-the-sign-off-sheet.md); [data-migration.md](../data-migration.md) §7.1, §7.2, §8.2, §13 item 4
- `src/domain/import_mysql/signoff.rs`, `src/domain/import_mysql/bodies.rs`, `src/domain/import_mysql/report.rs`
