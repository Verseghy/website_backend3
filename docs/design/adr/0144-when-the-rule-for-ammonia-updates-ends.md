# 0144. When the rule for ammonia updates ends

- Status: Accepted (2026-12-26)
- Decision questions: none: records the maintainer's answer of 2026-12-26 to item D435 of the third decision register (research: DECISIONS R93 (D435)), on what "exists" means in "The rule ends when the corpus job exists". It amends point 4 of the Decision of [ADR 0137](0137-ammonia-updates-by-comparison-until-the-corpus-job-exists.md).

## Context

| Fact | Source |
|---|---|
| "**The rule ends when the corpus job exists.** From then on, ADR 0013's sentence holds for ammonia as it is written." | ADR 0137, Decision, point 4 |
| The corpus job is built: `export_rich_text_bodies` writes the stored bodies into a file, and `npm run editor-corpus` runs the editor over them. It has never run over the bodies of the site. | [editor.md](../editor.md) §13.4, "As built" |
| That program runs the editor and not the sanitiser, so it does not see what another ammonia does to a body. `content_normalize mode:dry-run` does: it runs the normaliser and the sanitiser over every stored body. | editor.md §8.3, §13.4, "Updates" |

The register asked: "Does your rule for updates of the text cleaner (the library „ammonia”) end when the check from D434 has passed on staging once?" The maintainer answered on 2026-12-26, with the recommended option: "Yes, after one good run on staging". Its consequence: "The rule stays in force until then. Afterwards both checks take its place. I record it in a short decision note." (research: DECISIONS R93 (D435)).

## Decision

1. **The rule of ADR 0137 ends when both checks have passed on staging once**, over the bodies that an import wrote there:
   - the editor's: `export_rich_text_bodies`, and then the editor's program over its file, which exits with 0;
   - the sanitiser's: `content_normalize mode:dry-run`, which reports 0 changes.
2. **Until then the rule stays in force**, also while the checks are built and before they have run.
3. **From then on, an ammonia update needs both checks to pass on staging with the update's build.** They are what "the corpus job" in ADR 0013's Consequences means for ammonia. The comparison of the old and the new version is no longer needed.

| Amended text of ADR 0137 | Change |
|---|---|
| Decision, point 4: "The rule ends when the corpus job exists." | "Exists" means points 1 and 3 above. |

## Consequences

- Positive: a security update never waits for a check that does not run yet, and later the site's own bodies decide, which say more than invented ones.
- Negative: the day on which the rule ends is not in the code. Whoever sees the first good run of both checks on staging has to write it down.
- Follow-up work, when both checks have passed on staging: that day goes into [editor.md](../editor.md) §7.4 and §16 (item 3) and into the note on the sanitiser's crates in `.github/dependabot.yml`.
- What must be true in code and tests: nothing new.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep the comparison as well, beside the two checks | third decision register D435 | Not chosen: every update would go on needing the reading and the comparison run. |
| End the rule now | third decision register D435 | Not chosen: the next update would wait until the check runs on staging, also when it is a security fix. |

## References

- Amends: [ADR 0137](0137-ammonia-updates-by-comparison-until-the-corpus-job-exists.md), Decision, point 4
- Related: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md), Consequences (every upgrade goes through the corpus job); [editor.md](../editor.md) §7.4, §8.3, §13.4; [data-migration.md](../data-migration.md) §10 (V13)
