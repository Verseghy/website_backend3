# 0129. An old picture needs its alt text once the body is changed

- Status: Accepted (2026-12-23)
- Decision questions: none: records the maintainer's answer of 2026-12-23 to item D395 of the third decision register (research: DECISIONS R87 (D395)), on which saves wait for the alternative text of an imported picture that has none: "Only when the text is changed, as built". It amends two sentences of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md), in §2 and in the Consequences.

## Context

| Fact | Source |
|---|---|
| Every picture in a body needs an alternative text. The editor asks for it at once for a new picture, and the server refuses a body with a picture that has none (`422`). | [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §2 |
| The import keeps an old picture without a text, or with an empty one, as it is, and lists it for the editors. | [data-migration.md](../data-migration.md) §7.1 |
| ADR 0013 says that such a picture "must get alt text before the next save" (§2), and that such pictures "block the next save of their post until an editor adds it" (Consequences). | ADR 0013 |
| As built, a save that leaves the body alone sends no body, so neither the editor nor the server checks one, and the save goes through. | [editor.md](../editor.md) §4.5, "As built" |

The maintainer answered on 2026-12-23, with the recommended option (research: DECISIONS R87 (D395)). The register's question, the answer, the consequence that it gave for that option, and its reason:

- **D395**, "When an imported post has a picture without an alternative text, which saves should wait for that text?": "Only when the text is changed, as built". Its consequence: "A wrong label or title on an old post can be fixed in seconds. The picture gets its description the next time somebody edits the text. ADR 0013 gets a short note that says so." The reason: "Somebody who is forced to describe ten old pictures just to fix a title will write anything at all, which helps no reader."

## Decision

1. **A save that does not change the body does not wait.** Somebody who corrects only the title, the date, a label or another field of an imported post saves it although its body has pictures without a text. The page form uses the same input and behaves the same.
2. **A save that changes the body waits until every picture in it has a text**, also a picture that nobody touched. An edit back to the stored body lifts this again, because then there is no change to save.
3. **The badge shows in both cases.** The editor marks every picture without a text, changed body or not.

### What this amends

| Amended text | Change |
|---|---|
| ADR 0013 §2, "Alt text is mandatory": "An imported image without alt, or with an empty one, loads without any change and must get alt text before the next save." | Before the next save that changes the body: points 1 and 2. |
| ADR 0013, Consequences: "23 legacy images without usable alt text **[500]** block the next save of their post until an editor adds it." | They block the next save that changes the body: points 1 and 2. |

Everything else in ADR 0013 holds: a new picture gets its text at once, and the server refuses a body in which a picture has none.

## Consequences

- Positive: an old post can be corrected in a few seconds, and nobody writes a meaningless description only to get past the form.
- Negative: a post whose body nobody edits again keeps its pictures without a text, and a screen reader's user hears nothing about them. The badge and the import report's list are the only reminders.
- Follow-up work, in this ADR's PR: the Status line of ADR 0013, both ADR indexes, the overview's ADR paragraph, and the sentences that waited for this answer in [editor.md](../editor.md) §4.5 and §9 and in [data-migration.md](../data-migration.md) §4.3 and §7.1.
- What must be true in code and tests: nothing new. The rule is built as decided, and the tests of the post form and of the body input hold it.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Ask for the text at every save of the post | ADR 0013 §2 as written; third decision register D395 | Not chosen: "Only when the text is changed, as built". Somebody who only corrects a title would first have to describe every picture of that post, some of them years old. |

## References

- research: DECISIONS R87 (D395), the answer of 2026-12-23; research: third decision register D395 (the question, its context and the options); research: DECISIONS 15 (mandatory alternative texts)
- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §2 and Consequences
- Related: [ADR 0001](0001-record-architecture-decisions.md) §6 (changing a decision); [parity.md](../parity.md) EDIT-01
