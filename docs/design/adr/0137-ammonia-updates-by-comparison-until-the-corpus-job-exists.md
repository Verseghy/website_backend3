# 0137. Ammonia updates by comparison until the corpus job exists

- Status: Amended by [0144](0144-when-the-rule-for-ammonia-updates-ends.md) (2026-12-26)
- Decision questions: none: records the maintainer's answer of 2026-12-24 to item D396 of the third decision register (research: DECISIONS R88 (D396)), on whether the update to ammonia 4.2.7, and later updates like it, may merge without the corpus job: "Yes, and as a rule until the full check exists". It amends one sentence of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md)'s Consequences.

## Context

| Fact | Source |
|---|---|
| "Both are pinned and guarded by tests, so every upgrade of `@tiptap/*`, `prosemirror-*` or ammonia goes through the corpus job." | [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md), Consequences, "Negative" |
| The corpus job, which runs over the real bodies of the site, is not built yet. | [editor.md](../editor.md) §4.1, §13.4 |
| Without it, the maintainer accepted 4.2.5 and 4.2.6 on a comparison of the old and the new version, each time for that version only. | research: DECISIONS R59 (D273); research: third decision register D396 |
| For 4.2.7, the change in the library was read in full, and 531,615 inputs gave the same result under 4.2.6 and 4.2.7, byte for byte. | [editor.md](../editor.md) §7.4 |

The maintainer answered on 2026-12-24, with the recommended option (research: DECISIONS R88 (D396)). The register's question, the answer, the consequence that it gave for that option, and its reason:

- **D396**, "May the update to ammonia 4.2.7 merge on the comparison run, and may later updates like it?": "Yes, and as a rule until the full check exists". Its consequence: "4.2.7 merges now. Later ammonia updates may merge too, when their change was read in full and the comparison shows no difference at all. An update that changes even one byte still comes to you. The rule goes into editor.md." The reason: "The evidence is the same each time, and security updates should not wait. Every update that changes a result still comes to you."

## Decision

1. **Until the corpus job exists, an ammonia update may merge without it** when both of these hold:
   - the change in the library was read in full;
   - a differential run of the old and the new version over the committed fixtures, enumerated shapes and generated bodies shows no difference at all in the output, the removal reports and the import normaliser's results.
2. **One byte of difference means that the maintainer decides.**
3. **4.2.7 merges under this rule.**
4. **The rule ends when the corpus job exists.** From then on, ADR 0013's sentence holds for ammonia as it is written.

[editor.md](../editor.md) §7.4 holds the rule for whoever updates ammonia, with the run for 4.2.7.

### What this amends

| Amended text | Change |
|---|---|
| ADR 0013, Consequences: "so every upgrade of `@tiptap/*`, `prosemirror-*` or ammonia goes through the corpus job." | For ammonia, points 1, 2 and 4. For `@tiptap/*` and `prosemirror-*` it stays as written. |

Everything else in ADR 0013 holds.

## Consequences

- Positive: a security update of the sanitiser does not wait for a job that is not built, nor for a new answer each time.
- Negative: the comparison reads no real body of the site, so a difference that only a real body would show is not seen before the corpus job runs.
- Follow-up work, in this ADR's PR: the Status line of ADR 0013, both ADR indexes, the overview's ADR paragraph, [editor.md](../editor.md) §7.4 and §13.6, and the note on the sanitiser's crates in `.github/dependabot.yml`.
- What must be true in code and tests: nothing new. ammonia stays pinned exactly, and the pinned tests of editor.md §13.6 run on every update.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Accept 4.2.7 only | third decision register D396 | Not chosen: the next update would ask the maintainer again, on evidence of the same kind. |
| Wait for the corpus job | ADR 0013 as written; third decision register D396 | Not chosen: the update would wait until the job is built. Until then the advisories check would stay red on every pull request, where it could hide a new problem. |

## References

- research: DECISIONS R88 (D396), the answer of 2026-12-24; research: third decision register D396 (the question, its context and the options); research: DECISIONS R59 (D273), the answer for 4.2.6
- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md), Consequences
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [ADR 0022](0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md) (the advisories check)
