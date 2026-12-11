# 0077. A copied page's address and the menu's link rules

- Status: Accepted (2026-12-11)
- Decision questions: none: records the maintainer's answers of 2026-12-11 to items D244 and D245 of the third decision register (research: DECISIONS R55 (D244, D245)), on the slug of a copied page whose source slug starts or ends with a hyphen or holds two in a row, and on three readings of the menu's link rules. It amends the `slug` row and the paragraph under the table of [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §2.1, §2.4, and the validation table of §3.2.

## Context

| Fact | Source |
|---|---|
| A page's slug matches `^[a-z0-9-]+$` and has 1 to 191 characters; "generated slugs never start or end with `-` and never contain `--`", and the slugs that the server generates are those made "on create and on Clone". | [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §2.1 |
| A copy's slug "is `<source-slug>-<n>` with the smallest `n ≥ 1` that no page uses, live or trashed, shortened to fit 191 characters". | ADR 0018 §2.4 |
| A typed slug is stored as the editor typed it, within the pattern, so it may start or end with a hyphen or hold `--` (`-menza`, `menza-`, `a--b`). Imported slugs are kept verbatim; none of the 39 imported pages has a slug of that form, so only a typed slug can meet the question. | ADR 0018 §2.1, §2.3, §2.7; research: third decision register D244 |
| An `internal_link` "starts with `/`, does not start with `//`, contains no whitespace"; an `external_link` "is an absolute `http` or `https` URL with a host". The table's CHECKs let a `page_link` store a page and no link, and the two link kinds a link and no page. | ADR 0018 §3.1, §3.2 |
| The three internal links of today's menu are `/archive`, `/misc/authors` and `/misc/colleagues`. | research: third decision register D245; ADR 0018 §3.6 |
| The copy of a page was built and merged with the reading of section 1, and the menu items with the readings of section 2. | Verseghy/website_backend3#454, Verseghy/website_backend3#453 |

For a source slug of an untidy form, §2.1 and §2.4 give different copies. §2.1 counts a copy's slug among the generated ones, which would tidy `a--b` into `a-b-1` and `-menza` into `menza-1`. §2.4 appends the number to the source's slug, which would turn `menza-` into `menza--1`. As built, the copy keeps its source's slug as stored and drops only the hyphens at the end of the part that it keeps, so `a--b` gives `a--b-1`, `-menza` gives `-menza-1` and `menza-` gives `menza-1`.

The menu's link rules were built with three readings of §3.2's words:

1. **Internal links.** Besides an address that is no path of the site, an internal link is refused when it starts with `/\`, which browsers read as `//`, the start of another site's address, or when it holds a control character.
2. **External links.** An external link is written as `http://` or `https://` followed directly by the host. The URL standard (WHATWG), which browsers follow, forgives forms such as `http:example.org` or `https:///example.org` and reads them as the plain `http://example.org/` or `https://example.org/`; these are refused, so that the stored text is the address that the site links to.
3. **A mismatched save.** A save that sends a link for a `page_link`, or a page for one of the two link kinds, is refused on that field. The table's CHECKs would refuse such a row, and dropping the extra value quietly would store something other than what the editor saw.

The three internal links of today's menu pass all three, so the import of §3.6 is not affected.

The maintainer answered on 2026-12-11, both times with the recommended option:

- **D244**, "When a page is copied, how should the copy's web address (slug) treat hyphens at the start, at the end or doubled in the original's address?": "Keep it as built" (research: DECISIONS R55 (D244)). The option said that a short ADR records the reading.
- **D245**, "The menu items were built with three readings of the menu's link rules. May they stay as built?": "Keep all three as built" (research: DECISIONS R55 (D245)). The option said that one sentence in the ADR records them.

## Decision

### 1. A copied page's slug keeps its source's form

A copy's slug is its source page's slug as stored, typed, made from a title or imported, followed by `-<n>`:

- **The number.** `n` is the smallest number from 1 for which the result is the slug of no page, live or trashed. The number always comes, also when the source's own slug is free, so a copy never takes its source's address.
- **The part before it.** The longest start of the source's slug that leaves room for `-<n>` within 191 characters, without the hyphens at its end. A hyphen at the start and a `--` inside stay as the source has them. Where `-<n>` does not fit after the whole slug, the shortened start counts, and its first free number is taken, as for a slug made from a title (ADR 0018 §2.3, step 8).

| Source slug | Copy's slug |
|---|---|
| `menza` | `menza-1`, or `menza-3` when `menza-1` and `menza-2` are taken |
| `a--b` | `a--b-1` |
| `-menza` | `-menza-1` |
| `menza-`, `menza---` | `menza-1` |
| `-` | `-1` |

So the join never makes a `--`, a copy's slug never ends with a hyphen, and it matches the slug pattern whenever its source's does, which every stored slug does. Unlike a slug made from a title, it may start with a hyphen or hold `--` when its source does. `clone_slug` in `src/domain/slug.rs` is the rule, a pure function over the set of taken slugs (ADR 0018 §2.4); the rest of §2.4 holds as it was: the copy starts hidden, the unique index is the backstop, and the copy is retried once on a conflict.

### 2. The menu's link rules

Neither link kind may hold white space, a control character or the zero-width no-break space U+FEFF, which the admin's trimming removes, and an `internal_link` is also refused when it starts with `/\`; an `external_link` must be `http://` or `https://`, the scheme in any case, followed directly by the host, so forms that browsers forgive and rewrite are refused; and a save that sends a link for a `page_link`, or a page for an `internal_link` or an `external_link`, is refused on that field with `422 menu.kind_mismatch`, where a link that is empty once trimmed counts as none.

The rules are `is_internal_link`, `is_external_link` and `MenuItemInput::check` in `src/domain/menu.rs`, which every create and edit of a menu item asks, with `422 menu.internal_link_invalid` and `422 menu.external_link_invalid` on `link` for the first two.

### 3. What this amends

| Text of ADR 0018 | Change |
|---|---|
| §2.1, the `slug` row: "generated slugs never start or end with `-` and never contain `--`", and the paragraph under the table: "Slugs that the server generates (on create and on Clone) ..." | The row's rule holds for a slug made from a title (§2.3). A copy's slug keeps a hyphen at the start and a `--` of its source (section 1). Copies still skip the slugs of trashed pages. |
| §2.4: "Its slug is `<source-slug>-<n>` with the smallest `n ≥ 1` that no page uses, live or trashed, shortened to fit 191 characters." | The part before `-<n>` is the source's slug as stored, shortened where `-<n>` needs the room, without the hyphens at its end (section 1). |
| §3.2, the `internal_link` row: "`link` starts with `/`, does not start with `//`, contains no whitespace" | It does not start with `/\` either, and holds no control character and no U+FEFF (section 2). |
| §3.2, the `external_link` row: "`link` is an absolute `http` or `https` URL with a host" | It is written as `http://` or `https://` followed directly by the host, and holds no white space, no control character and no U+FEFF (section 2). |
| §3.2, the validation table | A save with a value in the target field that its kind does not use is refused on that field, `422 menu.kind_mismatch` (section 2). |

Everything else in ADR 0018 holds, as [ADR 0064](0064-saves-refused-when-the-record-changed-meanwhile.md) amends it. The import of §3.6 is unchanged.

## Consequences

- Positive: a copy stays recognisable as a copy of its source, and the number never brings a `--` or leaves a hyphen at the end. Every stored menu link points where it seems to, as the site will link it, and no save drops a value without saying so.
- Negative: a copy of a page whose typed slug starts with a hyphen or holds `--` keeps that form; an editor who wants a tidier address edits the copy's slug. A link that a browser would have forgiven has to be typed in its plain form.
- Follow-up work: none.
- What must be true in code and tests:
  - `clone_slug` has unit tests for the examples of section 1 and for long slugs, and property tests: a copy's slug is never taken, fits 191 characters and the slug pattern, starts with a start of its source that ends with no hyphen, and carries the smallest free number;
  - `is_internal_link` refuses `//` and `/\` at the start, white space, control characters and U+FEFF, each of them a case of its unit test, and its property test checks that every link it accepts, resolved against a page of the site, stays on the site's host;
  - `is_external_link` refuses `http:example.org`, `http:/example.org`, `http:\\example.org`, `https:///example.org` and every other form that is not `http://` or `https://` followed by a host, and accepts the scheme in any case;
  - the request tests refuse a link for a `page_link` with `422 menu.kind_mismatch` on `link`, and a page for a link kind with the same code on `page_id`, and nothing is written.

## Alternatives considered

| Option | Source | Why not |
|---|---|---|
| Tidy a copy's slug like a generated one (`a--b` gives `a-b-1`, `-menza` gives `menza-1`) | research: DECISIONS R55 (D244) | Not chosen: "Keep it as built". The copy would look less like its source. |
| Append the number to the source's slug literally (`menza-` gives `menza--1`) | research: DECISIONS R55 (D244) | Not chosen: "Keep it as built". The copy would end in a doubled hyphen. |
| Change some of the three link readings | research: DECISIONS R55 (D245) | Not chosen: "Keep all three as built". Each refuses an address that would not link where it seems to, and nothing on today's menu is affected. |

## References

- research: DECISIONS R55 (D244, D245)
- Amends: [ADR 0018](0018-content-model-publishing-pages-menu-tree-canteen-week-editor.md) §2.1, §2.4, §3.2
- Related: [ADR 0009](0009-clean-domain-schema-with-preserved-integer-ids.md) (the slug pattern); [ADR 0011](0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) (trashed pages keep their slugs); [ADR 0021](0021-hungarian-only-admin-ui.md) §4 (the error envelope); Verseghy/website_backend3#453, Verseghy/website_backend3#454; [parity.md](../parity.md) PAGE-01, MENU-01, MENU-02
