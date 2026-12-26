# 0148. The inner link kept, and words kept apart, in imported texts

- Status: Accepted (2026-12-24)
- Decision questions: none: records the maintainer's answers of 2026-12-24 to items D408 and D409 of the third decision register (research: DECISIONS R89 (D408, D409)), on how the legacy import tidies up old texts: "Keep the inner one, as built" for a link inside a link, and "Confirm all four, as built" for four small rules. It amends, for imported bodies only, [ADR 0037](0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) §2 and the structural-pass bullet of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, and it changes two readings that the maintainer had confirmed earlier (D139 and D169), which no ADR holds.

## Context

| Fact | Source |
|---|---|
| The sanitiser's structural pass unwraps a link nested inside another link, unless a table cell lies between them: "the inner text links to the outer link's address". | [ADR 0037](0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) §2 (the maintainer's answer to D112) |
| It also "unwraps a `sub` or `sup` nested in another", the inner one again. | [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5 |
| A browser follows the inner link, and the editor keeps the inner mark when it loads such a text. | ADR 0037, "Context", point 5; [data-migration.md](../data-migration.md) §7.4 |
| The import puts the marks of a legacy body in order (N5b) before the sanitiser sees it (N7). As built, it keeps the inner one of the two and counts the change as a planned one, so the structural pass finds neither shape in an imported body. | data-migration.md §7.4, reading (e) of the structure rules |
| The first rules for `center` (D139, answered on 2026-11-01) and for an element that an image leaves empty (D169, answered on 2026-11-15) took the element away and put nothing in its place, so two words that only it had parted became one. Neither answer, as that section quotes it, names this. | data-migration.md §7.4: reading 5 of D139, and reading (d) of the image rules, which D169 confirmed |

The maintainer answered both questions on 2026-12-24, each with the recommended option (research: DECISIONS R89 (D408, D409)). The register's questions, the answers, the consequences that it gave for those options, and their reasons:

- **D408**, "When an old text has a link inside another link, may the import keep the inner link and drop the outer one without asking?": "Keep the inner one, as built". Its consequence: "A click leads where it leads today. ADR 0037 gets a short note that the import settles such links before that rule applies." The reason: "It changes nothing for visitors and gives nobody extra work." The question's context adds: "The same goes for raised text inside lowered text."
- **D409**, "Do you confirm these four small rules that the import uses when it tidies up old texts?": "Confirm all four, as built". Its consequence: "Nothing to build. The marks in the documents go." The reason: "Each one keeps the text as visitors see it today, and the editor leaves the result alone." The fourth of them: "When something invisible between two words is removed, a space takes its place, so that two words do not grow together. The last one also changes two rules that you confirmed earlier (D139 and D169), which joined the words."

## Decision

1. **In an imported body the inner link counts.** Where a legacy text has a link inside another link, the text inside both keeps the inner link's address, and the rest of the outer link's text keeps the outer one's. The same holds for a `sub` inside a `sup` and the other way round. N5b settles both before N7 runs the sanitiser, as a planned change (`nested_mark_unwrapped`) that the report counts and that stops no import.
2. **Without the import's normaliser the outer one counts, as before.** The sanitiser and its structural pass do not change. A save in the admin, which does not run N5b, unwraps the inner one and reports it.
3. **A space takes the place of a removed element that alone parted two words.** `<h2>Cím<center>alcím</center></h2>` becomes `<h2>Cím alcím</h2>`, and `egy<b> <img></b>két` becomes `egy két` behind the image's paragraph. The rule covers the `center` of N3, the oEmbed wrapper of N1, a block that an image or an embed left empty, a list or a table that showed nothing, and the white space of an emptied mark or link. Where something else parts the two words, such as the end of a paragraph, no space is added.
4. **The other three rules of D409** hold as data-migration.md §7.4 words them, in its readings (b) to (d): every line of a heading with several lines stays a heading; a list item that starts with a heading, a table, a quote or a line gets an empty first paragraph; and what shows nothing goes.

### What this amends

| Amended text | Change, for imported bodies only |
|---|---|
| [ADR 0037](0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) §2: "The structural pass unwraps an `a` that has another `a` as an ancestor, unless a table cell (`td` or `th`) lies between them. The inner link's tag is removed and its content stays where it was, inside the outer link, so the inner text links to the outer link's address." | The rule stands, but it finds no such link: the import has settled it before, and the inner text keeps its own address (point 1). |
| [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, the structural pass: "unwraps a `sub` or `sup` nested in another" | The same for these two marks. |

Everything else in both ADRs holds.

**D139 and D169 stand in no ADR.** Their questions and answers are recorded in [data-migration.md](../data-migration.md) §7.4, which keeps them word for word, and [editor.md](../editor.md) §9 cites D139 in its row for `center`. The import changes them as point 3 says, and data-migration.md §7.4 now says so beside both answers and in the rules that they confirmed. Everything else that D139 and D169 confirmed holds.

## Consequences

- Positive: a click in an old text leads where it leads today, and two words that an invisible element parted stay two words, for a reader and for the search.
- Negative: the same markup has two results, the inner link in an import and the outer one in a save. Only hand-written markup and requests that do not come from the editor hold a link inside a link, because the editor never writes one (ADR 0037).
- Follow-up work, in this ADR's PR: the Status lines of ADR 0013 and ADR 0037, an editorial note in ADR 0037 §2, both ADR indexes, the overview's ADR paragraph, data-migration.md §7.4, and editor.md §7.5, §9 and §17.
- What must be true in code and tests:
  - the inner one of two nested links, and of a `sub` in a `sup`, is kept, and the change is counted (`src/domain/normalise/text_blocks.rs`, and `src/domain/normalise/mod.rs` for deep nesting);
  - the sanitiser alone still keeps the outer one (`src/domain/rich_text/structure.rs`, and its fixtures in `tests/fixtures/regressions/`);
  - no rule joins two words, and none splits one but where an image, an embed or a `center` parts the line, which the property tests over all rules check by the search text (`src/domain/normalise/shapes.rs`; [data-migration.md](../data-migration.md) §10 lists these places, and the one shape, an image or an embed in a mark of loose text, in which N5b parts a word where the image did not stand and V5(c) stops `apply`), and the space stands only where nothing else parts the words (`src/domain/normalise/kinds.rs`, `center.rs` and `image_layout.rs`);
  - V5(c) compares the words of every imported body in the same way, with a reader of its own ([data-migration.md](../data-migration.md) §10).

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep the outer link and list each case for the editors | third decision register D408 | Not chosen: "Keep the inner one, as built". It would be the rule of a save, but some clicks would lead to another page than today, and somebody would have to look at each listed text before the move. |
| Change one or more of the four small rules | third decision register D409 | Not chosen: "Confirm all four, as built". |

## References

- research: DECISIONS R89 (D408, D409), the answers of 2026-12-24; research: third decision register D408 and D409 (the questions, their context and the options)
- research: DECISIONS R29 (D139), R39 (D169), the earlier answers that point 3 changes; R21 (D112), the answer behind ADR 0037
- Amends, for imported bodies only: [ADR 0037](0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) §2; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, the structural pass
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [ADR 0017](0017-legacy-data-import-normalisation-and-defect-resolution.md) (the normaliser); [data-migration.md](../data-migration.md) §7.1, §7.4, §10 (V5); [editor.md](../editor.md) §7.5, §9
