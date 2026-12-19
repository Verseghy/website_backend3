# 0094. Refused rich-text bodies: the envelope with every finding

- Status: Accepted (2026-12-18)
- Decision questions: none: records the maintainer's answer of 2026-11-01 to item D117 of the third decision register (research: DECISIONS R23 (D117)), on the shape of the `422` that refuses a post or page body. It amends [ADR 0021](0021-hungarian-only-admin-ui.md) §4.

## Context

ADR 0021 §4 answers every refused or invalid admin request with one error envelope, `{error, description, field, params}`, whose `params` is a flat `Record<string, string | number>`. [editor.md](../editor.md) §7.6 answered a refused body with a list of `{code, index, detail}`, one per finding of `validate_content`, at most 100 (`MAX_FINDINGS`), or the one finding of a sanitiser refusal (too large, too deep, not normalisable). [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5 and the §7.7 diagram name the entry without saying list or envelope. The ADRs outrank editor.md ([ADR 0001](0001-record-architecture-decisions.md) §5), and `PUT /api/admin/posts/{id}` answers its other `422`s (`invalid_body`, a refused field) with the envelope.

Three facts limit the shape. `params` cannot hold a list. A `ContentError` entry has no English text, which script clients and logs read in `description`. And ra-core 5.15.5 reads the `errors` member of a failed save's body as a map of form-field errors, so the list must not be called `errors`.

The maintainer answered on 2026-11-01, with the recommended option:

- **D117**, "Which shape should content-write-service send?": "Envelope with a new list member" (research: DECISIONS R23 (D117)). Its consequence reads: "The content 422 is the envelope with `field: "content"`. Its `error`, `description` and `params` are the first finding's (`params` holds its index and detail), so a reader that knows only the envelope still shows the first problem in Hungarian. A new member, for example `problems`, holds the capped list of `ContentError`. An amending ADR adds the member to ADR 0021 §4, and editor.md §7.6 and §7.7 are corrected in place. The member is left out when empty (ADR 0005 §3), so every other envelope keeps its bytes and its pinned tests. No total."

## Decision

### 1. The envelope of a refused body

A post or page write whose body the content write service refuses answers `422` with the envelope of ADR 0021 §4 and one more member:

```ts
{
  "error": ErrorCode,                          // the first finding's code
  "description": string,                       // the first finding's English text
  "field": "content",
  "params": Record<string, string | number>,   // the first finding's index and detail
  "problems": ContentError[]                   // every finding, at most 100
}
```

| Member | Rule |
|---|---|
| `error` | the code of the first finding, one of the seven of editor.md §7.6 |
| `description` | the first finding's English text, as the Rust finding writes it (for example "image 2 has no alt text") |
| `field` | `content`, the request field of the body |
| `params` | the first finding's `detail` values, and its `index` under the name `index` when it has one; `{}` when there are none |
| `problems` | the `ContentError` entries, `{code, index, detail}`, in the order of editor.md §7.6 (images, then embeds, each in document order), at most `MAX_FINDINGS` (100), the first ones. No total. |

So a reader that knows only the envelope, such as the admin's envelope reader (`admin/src/api/error-envelope.ts`) or the field-error display of a form, shows the first finding's Hungarian `errors.<code>` message at the body's input with its values, and the editor reads every finding from `problems`.

### 2. Where the member lives

- **Only on a content refusal.** The DTO is `ContentErrorEnvelope` in `src/dtos/admin/content.rs`: the `ErrorEnvelope` of ADR 0021 §4, flattened, beside `problems`, with its ts-rs binding. Every other answer keeps the plain `ErrorEnvelope`, so no other envelope gains a member, and their bytes and pinned tests stay. A content refusal always holds at least one finding, so `problems` is never empty there; the empty case of D117 is the other envelopes, which do not have the member.
- **Not `errors`.** The member is `problems`, because ra-core takes `errors` for a map of form-field errors.
- **Order of the checks.** The body is checked after the request's other fields and before the record is read, so a refused field answers first, and a refused body answers before a missing record's `404`. A refused body writes nothing.

### 3. What this amends

ADR 0021 keeps its text ([ADR 0001](0001-record-architecture-decisions.md) §6); its §4 reads as this table says.

| Amended text of ADR 0021 §4 | Change |
|---|---|
| "The admin API answers a refused or invalid request with one error envelope." | Adds: "A refused rich-text body answers the same envelope, on the field `content` with the first finding as its `error`, `description` and `params`, and one more member, `problems`, the list of every finding (`ContentError`, at most 100) ([ADR 0094](0094-refused-rich-text-bodies-the-envelope-with-every-finding.md); research: DECISIONS R23 (D117))." |
| The member table | Gains the row "`problems` · only on a refused rich-text body: the `{code, index, detail}` of every finding, at most 100, the first of which the other members repeat; never on any other answer". |

editor.md §7.6 and §7.7 are corrected in place, as D117 asks.

## Consequences

- Positive: every refused admin request keeps one shape. The admin's envelope reader and a form's field-error display show a refused body's first problem in Hungarian without new code, and script clients keep an English `description`.
- Positive: the editor gets every finding at once, so it can mark each image and embed next to the editor (editor.md §7.6).
- Negative: the first finding appears twice, in the envelope's members and as the first entry of `problems`.
- Negative: a client that skipped the editor and sent more than 100 problems learns of the first 100 only, with no count of the rest; the editor blocks every finding before it saves, so only such a client reaches the cap. A total can be added later as one more member without breaking readers.
- What must be true in code and tests:
  - every code of the content write service is a `422` on `content` with the first finding's `error`, `description` and `params` and every finding in `problems`, and writes nothing;
  - `problems` holds at most 100 entries, the first ones;
  - no other envelope carries `problems`;
  - the admin's envelope reader shows a refused body's first finding with its `index` and `detail` values.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| The envelope with the list and a total | research: DECISIONS R23 (D117) | Not chosen: "No total". Only a request that skipped the editor reaches the cap, and a total can come later as another member. |
| The bare list as the `422` body | research: DECISIONS R23 (D117) | Not chosen: the admin would have to tell a list from an envelope in the answers of one route, and the entries have no English text. |
| One envelope with the first finding only | research: DECISIONS R23 (D117) | Not chosen: a client that skipped the editor would fix one problem per request, and the `ContentError` list of editor.md §7.6 would go. |

## References

- research: DECISIONS R23 (D117), the answer of 2026-11-01
- Amends: [ADR 0021](0021-hungarian-only-admin-ui.md) §4
- Related: [ADR 0005](0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md) §3; [ADR 0013](0013-rich-text-editor-and-html-sanitiser.md) §5; [editor.md](../editor.md) §7.6, §7.7
