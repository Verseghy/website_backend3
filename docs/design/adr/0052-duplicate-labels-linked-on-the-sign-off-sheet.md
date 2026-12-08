# 0052. Duplicate labels linked on the sign-off sheet

- Status: Accepted (2026-12-08)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D184 of the third decision register (research: DECISIONS R41 (D184)), on whether the editors' sign-off sheet links duplicate labels to their public pages. It amends the second and third bullets of [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3.

## Context

The editors confirm on the sign-off sheet, `signoff.md`, which label is kept of each group of labels with the same name (D8, [data-migration.md](../data-migration.md) §8.1: 2 groups, 5 labels). ADR 0047 §3 allows two kinds of live-site path on the sheet, `/posts/<id>` and `/information/<slug>`, and no label name. So the sheet showed a group by its ids alone, for example `4, 9`, and the editors could not see from it which label an id is.

The public site already has a page for every label, `/search/label/<id>`, which lists the published posts that carry it ([public-api.md](../public-api.md) §7.5).

The maintainer answered on 2026-12-08, with the recommended option:

- **D184**, "The editors' sign-off sheet lists duplicate labels only by number, for example "4, 9", so editors cannot see which label each number is. May it link each one to its public page, /search/label/<id>?": "Yes, add the links" (research: DECISIONS R41 (D184)).

## Decision

### 1. Each label of a D8 group has its public page on the sheet

The row of a D8 group gives `/search/label/<id>` for every label of the group, in the order of the ids, in the column of the pages to open on the live site. The paths are written like those of posts and pages:

`| 4, 9 | /search/label/4, /search/label/9 | 9 |`

The sheet still holds no label name.

### 2. What this amends

| Amended text of ADR 0047 §3 | Change |
|---|---|
| The second bullet: "the paths to open on the live site (`/posts/<id>`, `/information/<slug>`)" | Reads "the paths to open on the live site (`/posts/<id>`, `/information/<slug>` and, for each label of a D8 group, `/search/label/<id>`)". |
| The third bullet: "and those two kinds of public path" | Reads "and those three kinds of public path". |

Everything else in ADR 0047 holds. The defect records of `summary.json` list the same paths as the sheet, so they gain the label paths too; `report.md` shows no public path and does not change.

## Consequences

- Positive: the editors can open each label and its posts before they confirm which one is kept.
- Negative: the page of a label without a published post lists nothing, so it does not help to recognise that label.
- Neutral: after the cut-over, the page of a label that was merged away answers as for any label that does not exist (data-migration.md §13, item 6). The sheet is signed before that.
- Follow-up work: none.
- What must be true in code and tests:
  - every D8 instance carries the path of each of its labels, and no other path;
  - the property test that checks every line of the sign-off sheet accepts `/search/label/` only with a legacy id, and runs over sheets that hold such paths.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Numbers only, as built | research: DECISIONS R41 (D184) | Not chosen: "Yes, add the links". Someone would have to look the groups up for the editors. |

## References

- research: DECISIONS R41 (D184)
- Amends: [ADR 0047](0047-import-dry-runs-collect-every-defect-and-refusal.md) §3, its second and third bullets
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6; [data-migration.md](../data-migration.md) §8.1, §8.2; [public-api.md](../public-api.md) §7.5
- `src/domain/import_mysql/defects.rs`, `src/domain/import_mysql/labels.rs`, `src/domain/import_mysql/signoff.rs`
