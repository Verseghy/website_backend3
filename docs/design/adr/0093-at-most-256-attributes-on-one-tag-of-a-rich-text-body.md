# 0093. At most 256 attributes on one tag of a rich-text body

- Status: Accepted (2026-12-18; [§6](#6-the-html-tags-of-a-body-together) added 2026-12-18, D283)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D181 of the third decision register (research: DECISIONS R41 (D181)), on whether the sanitiser may refuse a post or page body in which one tag has more than 256 attributes. It amends the `validate_content` bullet of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5. Section 6 records the answers of 2026-12-18 to items D283 and D284 (research: DECISIONS R63 (D283, D284)): the attributes of a body's `<html>` start tags count together, and the scan counts as built.

## Context

ADR 0013 §5 bounds the sanitiser's work on a body before any parser reads it: the input's size (`max_input_bytes`, 2 MiB by default) and its nesting depth (`max_nesting_depth`, 256 by default), and after each pass the size of what the pass wrote (`max_output_bytes`, 8 MiB by default; research: DECISIONS R11). Its `validate_content` bullet calls the depth check "a linear scan". As built, the depth scan runs html5ever's tokenizer, with a model of the stack of open elements whose own work is linear ([editor.md](../editor.md) §7.2).

content-v1 allows at most eight attributes on one element (the `iframe`), and the editor writes no more. Pasted and legacy markup can carry more, which the sanitiser removes.

The maintainer answered on 2026-12-08, with the recommended option:

- **D181**, "May the sanitiser refuse a post or page body in which a single HTML tag has more than 256 attributes?": "Yes, 256, with the existing "content too large" error" (research: DECISIONS R41 (D181)). Its consequence reads: "A short check before parsing, with tests, and an ADR that amends ADR 0013. No new error code or message."

## Decision

### 1. The bound

- **At most 256 attributes on one tag.** `MAX_ATTRIBUTES_PER_TAG` in `src/domain/rich_text/policy.rs`. It holds for start and end tags, and every attribute counts as it is written, so a name that a tag repeats counts each time.
- **A constant, not a setting.** The maintainer set the number, so `SanitizePolicy` has no key for it and boot validates nothing about it.

### 2. The scan

- **Before any parser.** `Sanitizer::sanitize` checks the input's size, then the attributes of each tag, then the nesting depth, and only then parses. So html5ever's tokenizer, which the depth scan runs, never reads a body with a tag over the bound.
- **Its own code, linear.** The scan (`src/domain/rich_text/attribute_count.rs`) is no parser. It starts a reading of a tag wherever one can start, whatever state the HTML tokenizer would be in there: at every `<` or `</` followed by an ASCII letter. Each reading follows the tokenizer's rules for a tag (the name, white space and `/` between attributes, names, `=`, and quoted and unquoted values) and counts the attribute names it reads. Readings that reach the same state are merged, keeping the higher count, so the scan keeps at most eight readings, one per state, and its work grows linearly with the input.
- **Never too low.** Every tag that the tokenizer emits starts at such a place, and the reading from there sees the same bytes in the same states, so the scan's count is never below the attributes that the parser keeps on any tag. Proptests over tag soup (comments, raw text, CDATA, foreign content, quotes, character references) check this against html5ever's own count, driven by its tree builder and by a sink that never changes the tokenizer's state.
- **Too high only in text that holds no tag.** A reading can also start where the parser reads no tag: in a comment, in raw text, in a CDATA section of SVG or MathML content, or in a quoted value. It then counts the words that follow as attribute names, up to the next `>` outside a quoted value of its own reading, so it goes over the bound only when more than 256 such words follow a `<` and a letter there. A quote after `=` in that text opens a value in the reading, which can carry it past the end of the comment or the raw text into the markup after it, while the words inside the quotes do not count. The editor and the serialisers escape `<` in text and in attribute values, so the editor's output never holds such a run, and a legacy body, which the importer serialises from its own parse, can hold one only in a comment or in raw text, such as an inline script ([editor.md](../editor.md) §14, R27). For tags in the data state with distinct names, the count is exact.
- **The scan's readings of the answer.** D181 asked about a tag that "has more than 256 attributes". Two parts of the bound are how this scan applies that answer, not words of the answer: every attribute counts as it is written, because the scan runs before the parser, which keeps only the first attribute of each name; and the count can be too high in the text above, because the scan does not follow the tokenizer's other states. Either can only make the scan refuse a body whose parsed tags stay within the bound, never let one through that has a tag over it, and neither reaches a body that the editor writes.

### 3. The refusal

- **`content_too_large`.** A body with a tag over the bound is refused with the code and the Hungarian message of a body that is too large, as D181 chose. The finding's `detail` holds `measured: "attributes"`, `limit` (256) and `actual` (the most attributes that the scan counted on one tag), both counts of attributes, not bytes; the sanitiser's error also names the line, for the log.
- **No new code or message.** `ErrorCode` and `hu.ts` keep their entries. The editor fills `limit` and `actual` of `measured: "attributes"` in as plain numbers, not as sizes.

### 4. The import

- **As the other limits.** The importer's normaliser hands each legacy body, serialised from its own parse (rule N0 of [data-migration.md](../data-migration.md) §7.1), to the sanitiser at rule N7, so the bound applies there as the size and depth limits do: a legacy body over it is refused with `content_too_large`, the dry run lists it, and `apply` stops on it (D140). N0's parse keeps one attribute of each name, so only distinct names count there.

### 5. What this amends

ADR 0013 keeps its text ([ADR 0001](0001-record-architecture-decisions.md) §6); its `validate_content` bullet reads as this table says.

| Amended text of ADR 0013 §5 | Change |
|---|---|
| The `validate_content` bullet: "`content_too_large` from the length of the input or of a pass's output" | Reads "`content_too_large` from the length of the input or of a pass's output, or from the attribute scan". |
| The same bullet: "before anything is parsed, a linear scan refuses elements nested deeper than `max_nesting_depth` (256 by default)" | Reads "before anything is parsed, the depth scan, one pass of html5ever's tokenizer with a model of the stack of open elements whose own work is linear, refuses elements nested deeper than `max_nesting_depth` (256 by default)". |
| The same bullet, after "both limits configurable and validated at startup ([editor.md](../editor.md) §7.2, §7.6)." | Adds "Before the depth scan, a scan of backend3's own refuses a tag with more than 256 attributes, a fixed limit ([ADR 0093](0093-at-most-256-attributes-on-one-tag-of-a-rich-text-body.md); research: DECISIONS R41 (D181))." |

Everything else in ADR 0013 holds, and so do its amendments by ADR 0037 and ADR 0043.

### 6. The `<html>` tags of a body together

This section was added on 2026-12-18, when the maintainer answered two more items about the bound; sections 1 to 5 stand as accepted. [ADR 0001](0001-record-architecture-decisions.md) §6 has an Accepted ADR changed only by a new ADR, which leaves its body as it was. This section departs from that rule, because the answer to D283 named this ADR as the place of its paragraph ("ADR 0093 gets a paragraph"), and ADR 0001 §5 puts the maintainer's most recent explicit answer first. So the status stays Accepted, with the date this section was added, and no ADR amends this one.

- **Why.** The tree builder gives the attributes of every `<html>` start tag of a body to one element, the root `html` element of the fragment that the sanitiser parses, keeping the first of each name. A tag inside a `template` gives it nothing (the HTML standard's "in body" insertion mode, a start tag whose tag name is "html"; html5ever 0.40.1 follows it). So the bound of section 1, on what one tag carries, applies to that element as well, which gathers what several tags carry.
- **The answers.** The maintainer answered on 2026-12-18, with the recommended options:
  - **D283**, "Attributes of repeated `<html>` tags in one body": "Count all `<html>` tags' attributes together". Its consequence reads: "The scan keeps a running count for `<html>` start tags in a body and refuses the body with the same „content too large” error past 256; ADR 0093 gets a paragraph." (research: DECISIONS R63 (D283)).
  - **D284**, "How the attribute limit counts": "Keep it as built". The two readings of section 2 stand: every written attribute counts, a repeated name each time, and the count may be too high, never too low (research: DECISIONS R63 (D284)).
- **The rule.** In one rich-text body, the attributes of all `<html>` start tags count together against the same 256 (`MAX_ATTRIBUTES_PER_TAG`; no new number), beside the count of each tag. A tag is named `html` when its letters are, in any ASCII case, as the tokenizer lower-cases them. An `</html>` end tag adds nothing to that count; its attributes count as its own, as section 1 says. As in section 1, every attribute counts as it is written: a name that another `<html>` tag of the body already had counts again, although the root keeps it once.
- **The scan.** The scan of section 2 keeps the count in the same single pass, with no memory that grows with the input. A reading that leaves the tag name state as an `<html>` start tag is marked, a merged reading is marked when one of the readings it stands for is, and every byte at which a marked reading starts an attribute adds one. Only the newest tag start can be named `html` while readings are in the tag name state, because an older one holds the newer start's `<` in its name, so the scan compares at most four bytes when they leave it. Every `<html>` start tag that the tokenizer emits starts a marked reading, so the count is never below the attributes the root receives. A proptest over tag soup with several `<html>` tags checks this against the root that html5ever builds, and another that the two are equal for tags in the data state with names that no two attributes share.
- **Too high only where the root gets less.** As in section 2, a reading that starts in a comment, raw text, a CDATA section or a quoted value counts. So do an `<html>` tag in SVG or MathML content, which the parser makes an element of its own, and one inside a `template`, which it ignores, and a name that several `<html>` tags repeat counts each time (the rule above). The editor and the paste filter write no `<html>` tag.
- **The refusal.** Past 256 the body is refused as section 3 says, with `content_too_large` and `measured: "attributes"`. `actual` is the higher of the most attributes on one tag and the count of the `<html>` tags together, and the line is that of the attribute that first went over either.
- **The import.** At N7 (section 4) a legacy body has no `<html>` tag of its own left: N0's parse gives their attributes to the root of its tree, which the serialisation that N7 reads does not write. An `<html>` tag in SVG or MathML content, which N0 keeps as an element, and `<html` text in a comment or in raw text, such as an inline script, which N0 keeps as it is, reach N7 and count with the others, the too-high cases above; the import's dry run lists such a refusal like any other ([editor.md](../editor.md) §14, R27).
- **What must be true in code and tests:**
  - a body with two `<html>` start tags of 200 attributes each is refused before any parser reads it, with `content_too_large`, `measured: "attributes"`, `limit` 256 and `actual` 400, and one with two of 100 each is sanitised;
  - the tag name is matched in any ASCII case, and an `</html>` end tag adds nothing to the count;
  - the count is never below the attributes of the root element that html5ever builds, over tag soup with several `<html>` tags, and equals it for tags in the data state with names that no two attributes share;
  - a legacy body's `<html>` tags never reach N7, and `<html>` tags in SVG content, or `<html` text in comments, are counted together there.

## Consequences

- Positive: every input of the sanitiser is bounded before any parser reads it, by its size, the attributes of each tag and its depth.
- Positive: editors see nothing new. Their bodies stay far below the bound, and a refusal reuses a code and a message that the admin already has.
- Negative: the message of a refusal for the attributes is the size message, „A tartalom túl nagy (257): legfeljebb 256 lehet.”, which says a number but not that it counts attributes. Only a request that skipped the editor, or a legacy body, can reach it.
- Negative: the scan can count too high, as section 2 says. A body with a `<` and a letter in a comment, raw text, a CDATA section or a quoted value, followed by more than 256 words before a `>` outside a quoted value, is refused although no tag has that many attributes. The editor never writes one; a legacy body with such a comment or inline script would be refused, and the import's dry run lists it before anything is stored, so the scan can be changed then, before the cut-over ([editor.md](../editor.md) §14, R27).
- Neutral: the import's dry run lists any legacy body over the bound before anything is stored, with the other refusals.
- Follow-up work: the editor's display of a `content_too_large` finding fills `limit` and `actual` in as numbers when `measured` is `attributes`, and as sizes otherwise (section 3).
- What must be true in code and tests:
  - a body with a tag of 256 attributes is sanitised, one with 257 is refused before any parser reads it, with `content_too_large`, `measured: "attributes"`, `limit` 256 and `actual` 257;
  - a body over the size limit is refused for its size, whatever its tags hold, and a deep body with a tag over the bound is refused for the attributes;
  - the scan's count is never below html5ever's count of the attributes of any tag, over tag soup and however the tokenizer is driven, and equals it for tags in the data state with distinct names;
  - a legacy body with a tag over the bound is refused at N7 with `content_too_large`.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| 256, with its own error code and Hungarian message | research: DECISIONS R41 (D181) | Not chosen: "Yes, 256, with the existing "content too large" error". Editors would practically never see the new text. |
| No limit | research: DECISIONS R41 (D181) | Not chosen: the maintainer chose the bound, so that every input of the sanitiser is bounded before it is parsed, as its size and depth are. |
| Counting with html5ever's tokenizer | this ADR | Not chosen: the bound is checked before any parser reads the body, so the count comes from a scan of backend3's own. |
| Refuse a body with a second `<html>` start tag (§6) | research: DECISIONS R63 (D283) | Not chosen: "Count all `<html>` tags' attributes together". It would refuse a body for the number of its `<html>` tags, a rule beside the bound, also when the root that the parser builds from them carries few attributes; the count applies the 256 of section 1 to that root instead and adds no rule. |
| A total of attributes per body (§6) | research: DECISIONS R63 (D283) | Not chosen: "Count all `<html>` tags' attributes together". It needs a new number beside the 256, and bounds every element of a body, more than the one element that gathers what several tags carry. |
| Leave the bound per tag, as D181 was written (§6) | research: DECISIONS R63 (D283) | Not chosen: "Count all `<html>` tags' attributes together". The bound would apply to what each tag carries, and not to the root `html` element, which gathers what several tags carry. |
| Count only the attributes that the parser keeps (§6) | research: DECISIONS R63 (D284) | Not chosen: "Keep it as built". The scan would have to follow the tokenizer's other states (comments, raw text, CDATA) and drop repeated names, a larger change and a slower scan, while the scan as built only ever counts more and stays linear (section 2). |

## References

- research: DECISIONS R41 (D181), the answer of 2026-12-08
- research: DECISIONS R63 (D283, D284), the answers of 2026-12-18 (section 6)
- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, the `validate_content` bullet
- Related: [editor.md](../editor.md) §7.1, §7.2, §7.6; [data-migration.md](../data-migration.md) §7.1, §7.4; research: DECISIONS R11, R29 (D140)
