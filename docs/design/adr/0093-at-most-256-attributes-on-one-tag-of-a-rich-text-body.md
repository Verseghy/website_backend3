# 0093. At most 256 attributes on one tag of a rich-text body

- Status: Accepted (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-12-08 to item D181 of the third decision register (research: DECISIONS R41 (D181)), on whether the sanitiser may refuse a post or page body in which one tag has more than 256 attributes. It amends the `validate_content` bullet of [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5.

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

## References

- research: DECISIONS R41 (D181), the answer of 2026-12-08
- Amends: [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5, the `validate_content` bullet
- Related: [editor.md](../editor.md) §7.1, §7.2, §7.6; [data-migration.md](../data-migration.md) §7.1, §7.4; research: DECISIONS R11, R29 (D140)
