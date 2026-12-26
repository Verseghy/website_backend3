# 0140. The name of the second site in the preview

- Status: Accepted (2026-12-26)
- Decision questions: none: records the maintainer's answer of 2026-12-26 to item D427 of the third decision register (research: DECISIONS R92 (D427)). It amends the name that the fourth bullet of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §9 gives to the preview's second option.

## Context

| Fact | Source |
|---|---|
| "An „Előnézet” tab renders the stored HTML through one site's exact pipeline: frontend2 (…) by default, or „Élő oldal (Angular)”". | ADR 0013 §9, fourth bullet |
| The first option's button was built with the name „Új honlap”, because an „oldal” is a page in this admin. | [editor.md](../editor.md) §12.1 |
| "Angular" is the name of a framework, which means nothing to an editor. | none |

The register asked what the two buttons should say, and recommended „Új honlap” and „Jelenlegi honlap”. The other options were to keep „Élő oldal (Angular)” for the second one, or other names. The maintainer answered on 2026-12-26: "„Új honlap” and „Jelenlegi honlap”" (research: DECISIONS R92 (D427)).

## Decision

The preview's two options are called „Új honlap” (website_frontend2, the default) and „Jelenlegi honlap” (website_frontend, the Angular site that readers see). The accessible name of the preview's frame ends in the same words.

| Amended text of ADR 0013 §9 | Change |
|---|---|
| Fourth bullet: "or „Élő oldal (Angular)”" | "or „Jelenlegi honlap”". What the option shows does not change. |

## Consequences

- Positive: both names say which site is meant in an editor's words, and the word „oldal” keeps its one meaning.
- Negative: „Jelenlegi honlap” is right only as long as the Angular site is the one that readers see. The change that puts another site in its place has to look at both names.
- Follow-up work: none.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Keep „Élő oldal (Angular)” | ADR 0013 §9 | „oldal” means a page in the admin, and "Angular" says nothing to an editor. |

## References

- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §9
- Related: [ADR 0120](0120-the-preview-of-a-body-as-built-dompurify-stylesheet-links.md) (the preview as built); [editor.md](../editor.md) §12.1
