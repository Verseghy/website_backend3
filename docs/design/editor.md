# Rich-text editor and content-v1

This is the implementable specification of backend3's rich-text pipeline. [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) is the decision. When this document and the ADR disagree, the ADR wins ([ADR 0001](adr/0001-record-architecture-decisions.md#5-the-source-of-truth-and-precedence)).

It covers:

- **content-v1**, the one stored HTML dialect;
- the TipTap schema;
- the Office paste filter;
- the stored-HTML serialiser;
- the server sanitiser;
- the integrity rule on read;
- the editor image upload and the `/storage` headers;
- the editor stylesheet and the preview;
- the import rules;
- the test plan.

The text adapts the private editor design and its research files (research: editor design), checked on 2026-10-24. Names, paths and numbers follow the accepted ADRs.

Counts marked **[500]** come from the 500-post and 24-page harvest of the public API, as in [data-migration.md](data-migration.md). The importer re-takes every count on the real dump. Hungarian strings in this document are indicative. The final wording lives in the message file ([ADR 0021](adr/0021-hungarian-only-admin-ui.md), `editor.*` keys).

## Contents

1. [Scope](#1-scope)
2. [Pipeline](#2-pipeline)
3. [content-v1](#3-content-v1)
4. [TipTap schema](#4-tiptap-schema)
5. [Paste pipeline](#5-paste-pipeline)
6. [Stored-HTML serialiser](#6-stored-html-serialiser)
7. [Server sanitiser](#7-server-sanitiser)
8. [Integrity and the read path](#8-integrity-and-the-read-path)
9. [Import normalisation to content-v1](#9-import-normalisation-to-content-v1)
10. [Uploads and /storage](#10-uploads-and-storage)
11. [Editor stylesheet](#11-editor-stylesheet)
12. [Preview and revision view](#12-preview-and-revision-view)
13. [Test plan](#13-test-plan)
14. [Risks](#14-risks)
15. [Later work](#15-later-work)
16. [Open items](#16-open-items)
17. [References](#17-references)

## 1. Scope

### 1.1 Requirements

| Id | Requirement | Source (research: DECISIONS) | Where |
|---|---|---|---|
| R1 | Extended TipTap 3, open-source extensions only. Any paid one is named. | 15 | §4 |
| R2 | Paste from Microsoft Excel and Word keeps its styling. v1 scope: Windows desktop Word and Excel pasted into Chrome, Edge or Firefox. | 15, 15e | §5 |
| R3 | Tables with custom cell styles | 15 | §3.3, §4.3 |
| R4 | Text alignment | 15 | §4.3 |
| R5 | YouTube, including bare iframes | 15 | §4.3 |
| R6 | A padlet iframe node | 15 | §4.3 |
| R7 | Image sizes | 15 | §4.3 |
| R8 | Real uploads, never base64 | 15 | §5.4, §10.1 |
| R9 | Mandatory alt text | 15 | §4.5, §7.6 |
| R10 | No raw HTML view | 15 | the sanitiser is the only way HTML gets in |
| R11 | Server ammonia allow-list on every write. Iframes only from YouTube, youtube-nocookie and padlet embeds. | 15 | §7 |
| R12 | The editor surface looks like website_frontend2's PageRenderer. Tables, images and embeds lay out identically on both public sites. | 15, 15a | §3.7, §11 |
| R13 | The import normalises old bodies to content-v1. After it, load then save changes no byte. Originals are kept as revisions. | 15b, 19 | §9 |
| R14 | Pasted text colour, highlight and font size (relative to the body size) are kept. Font family is dropped. | 15c | §5.6 |
| R15 | Pictures from outside sources are never pasted, and a notice names the image button. Images copied or cut inside the editor paste normally. A file dropped from disk is uploaded. | 15d, 15f | §5.3, §5.4 |
| R16 | No file under `/storage` runs script on the one backend3 host or on the public hosts | 15g, 16 | §10.2 |

### 1.2 Derived requirements

| Id | Requirement |
|---|---|
| D1 | A stored body renders with the same layout on the live Angular site and on website_frontend2 at its snapshot, without changing either renderer. "Layout" means the box sizes and positions of paragraphs, tables, cells, images and embeds. Typographic differences that only renderer CSS can fix are documented (§11.4). |
| D2 | The server sanitiser is the barrier in front of both renderers. It runs on every write, and on every read of a row that backend3 did not provably write (§8). No code path hands bytes that the sanitiser did not produce to a renderer or to the editor. |
| D3 | Editor output is inside the allow-list. The sanitiser is the identity on editor output. The import produces editor fixed points. |
| D4 | No file under `/storage` can run script in an origin that serves it (§10.2). |
| D5 | Revision bytes, legacy bytes and preview bytes are never rendered raw in the admin origin (§12). |
| D6 | Modules that talk to external systems take their dependencies as arguments: `uploadImage`, `notify` and `policy` on the client, `SanitizePolicy` and the key ring on the server ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)). Errors at boundaries tell the operator what to fix, in Hungarian in the UI. |

### 1.3 Non-goals

| Not built | Why |
|---|---|
| DOCX file import | The only option is paid (Tiptap Conversion). |
| An HTML source view | R10 |
| Column drag-resizing | Widths come from pastes and the cell dialog. Resizing would add a colgroup that breaks D1. |
| Pasting pictures from outside sources | 15d |
| Paste fidelity for Office setups other than Windows desktop Word and Excel in Chrome, Edge or Firefox | 15e. Later work, §15.1. |
| Legacy node variants for old content | 15b |
| Images inside tables, links, lists, quotes or headings, and floated images | None of these renders the same on Angular (§4.2, §9). |
| Embed hosts other than YouTube and Padlet | R11 |
| Dark mode inside content, collaborative editing | Neither site has them. |
| Changes to either public renderer | Recommended in §15.2, never required, with one exception: a renderer that shows backend3's content keeps the iframe's `referrerpolicy` ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), §15.2). |
| Fetching remote images on the server | Pasted pictures are never fetched (15d). |
| Resizing images | Uploads are optimised, never resized (research: DECISIONS 27). |

## 2. Pipeline

```mermaid
flowchart TB
  subgraph write["Write path: admin, in the browser"]
    src["Source: Windows desktop Word or Excel in Chrome, Edge or Firefox,<br/>the editor's own clipboard, or any other source on the generic path"]
    p1["Stage 1, paste hook: stash clipboard types and file count"]
    p2["Stage 2, normalizePastedHtml: detect the source, parse, Word lists,<br/>inline and remove every style element, hidden content,<br/>declarations to content-v1, marks per text run, structure,<br/>pictures, embed placement"]
    p3["Stage 3: ProseMirror parse with the site schema"]
    p4["Stage 4, handlePaste: files never inserted, picture notice, media at top level"]
    p5["Stage 5, ImageUploads: image button or a file dropped from disk"]
    p6["Stage 6, toStoredHtml: verbatim DOM serialiser, post-pass, html5ever-dialect writer"]
    src --> p1 --> p2 --> p3 --> p4 --> p6
    p5 --> p6
  end
  subgraph server["backend3"]
    s7["Stage 7, Sanitizer: ammonia 4.2.6, CSS grammar, structural pass, at most 3 passes"]
    s8["Stage 8, validate_content, drift canary, one transaction:<br/>content, content_policy, content_mac, content_text, revision, activity"]
    s9["Stage 9, serve_content: verbatim only if the MAC verifies, otherwise S(content)"]
    s10["Stage 10, editor image upload: ADR 0015 rules plus §10.1"]
  end
  p6 -->|"PUT /api/admin/posts/{id} or /api/admin/pages/{id}"| s7 --> s8
  s8 --> pg[("PostgreSQL")]
  pg --> s9
  s9 -->|"/api/v1"| ng["Angular site: processCustomTags, trusted HTML"]
  s9 -->|"/api/v1"| fe2["frontend2: DOMPurify 3.4.14"]
  p5 -->|"multipart"| s10 --> vol[("Uploads volume")]
  vol --> med["/storage: nosniff, sandbox CSP, attachment (§10.2)"]
  imp["import_mysql and content_normalize (§9, §8.3)"] --> s7
```

| Stage | Module (proposed path) | Input and output | Invariant, and the test that holds it |
|---|---|---|---|
| 1 | `admin/src/rich-text/extensions/office-paste.ts`, `handleDOMEvents.paste` | a `ClipboardEvent`; stashes `{types, fileCount}` in extension storage | Never consumes the event. Never reads `text/rtf`. |
| 2 | `admin/src/rich-text/paste/normalize-pasted-html.ts` | HTML string to `{html, source, report}` | Pure, synchronous, never throws. The output holds only content-v1 tags, attributes and properties, no `<style>`, and no picture from an outside source (P-paste, §13.5). |
| 3 | ProseMirror with `siteExtensions()` parse rules | HTML to a `Slice` | Parse rules read styles from the raw `style` attribute (`readStyleDecls`), never through `element.style`, so jsdom and every browser agree. The reader sends the attribute through `canonicalStyle`, so a rule reads exactly what the server stores, in its spelling. |
| 4 | `office-paste.ts`, `handlePaste` | `Slice` to an inserted slice, plus the notice | `clipboardData.files` is never inserted. Images and embeds land at the top level. |
| 5 | `admin/src/rich-text/extensions/image-uploads.ts` | a `File` from the image button or a drop, to a pending `SiteImage`, to an uploaded `src` | Never fed from a paste. The pending count blocks the save. The client's type check is for faster feedback only. |
| 6 | `admin/src/rich-text/serialize/to-stored-html.ts` | ProseMirror document to a canonical string | `toStoredHtml(load(z)) == z` for every canonical `z` (P-fix, §13.4) |
| 7 | `src/domain/rich_text/` | string to `SanitizedHtml` plus a removal report | `S(S(x)) == S(x)`; `S(e) == e` for editor output `e`; the same bytes in every process (§7) |
| 8 | the content write service in `src/models/` (posts, pages) | `SanitizedHtml` to a row | One transaction ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)). Only this service writes `content_policy` and `content_mac`. |
| 9 | `src/domain/rich_text/integrity.rs` and `serve_content`, used by every handler that returns `content` | row to response body | Verbatim if and only if the tag verifies and the policy is current; otherwise `S(content)`; never raw bytes (P7) |
| 10 | the editor image endpoint and `src/models/media.rs` ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)) | multipart file to `/storage/uploads/…` | §10.1 (P8). The response headers of §10.2 hold on all three hosts (P9). |

## 3. content-v1

content-v1 is the only HTML that backend3 stores. It is defined as data in `src/domain/rich_text/policy.rs` and exported as `policy.json` (§3.9). `POLICY_VERSION` is `"content-v3"`: this document keeps the name content-v1 for the dialect, and the version counts its changes (ADR 0043 §7 made the first bump, and the refused iframe of item D326 the second, below). Any change to this section is a policy change: it bumps the version, ships with a `content_normalize` run (§8.3), and needs an ADR when it changes a decision of ADR 0013.

The sanitiser hardening of research: DECISIONS R11 amended §3.5 (wording) and §3.6 (a stricter image rule) in content-v1 itself, with no version bump and no `content_normalize` run, because no body was stored yet. The maintainer confirmed this on 2026-10-25, together with the validation ranges and the `content_too_deep` cases of §7.2 and the reading of the `/storage` link rule in §3.6: "Confirm all four as built" (item D87, research: DECISIONS R15). Every later change to this section bumps the version, as the rule above says.

[ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) (the maintainer's answers of 2026-11-01, items D129, D132 and D133, research: DECISIONS R28) changes three YouTube rules of this section: a video id of exactly 11 characters (§3.6), `/embed/videoseries` only together with `list` (§3.6, §3.7), and a locked `min-height: 200px` on the iframe (§3.3, §3.7). `editor-images-embeds` built the three together and bumped `POLICY_VERSION` to `"content-v2"` (`policy.rs`, `policy.ts`). No body was stored before then, so `content_normalize` has nothing to rewrite.

The maintainer's answer of 2026-11-15 to item D148, "Keep the empty paragraph (as built); amend §3.7 and N5b" (research: DECISIONS R31), adds one exception to §3.7 "Tightening": an empty first paragraph of a list item is kept in front of the item's lists. It is a change to this section, so it bumps `POLICY_VERSION`. It shares the bump to `"content-v2"` that `editor-images-embeds` made for the YouTube rules of items D129, D132 and D133 (ADR 0043, research: DECISIONS R28), as ADR 0043's own changes to this section do. `policy.json` and the sanitiser did not change for it, because the sanitiser already accepts both forms, and no body was stored before then, so `content_normalize` has nothing to rewrite.

The maintainer's answer of 2026-12-20 to item D326, "Remove it entirely" (research: DECISIONS R69 (D326); §7.5 quotes the question), adds a rule to the structural pass: an `iframe` without `src`, the one whose address the filter refused (§3.6) included, is removed together with its child nodes, as an `img` without `src` is (§7.5). It changes what the sanitiser writes, so `sanitiser-refused-iframe` bumped `POLICY_VERSION` to `"content-v3"` (`policy.rs`, `policy.ts`); the tables of this section change only in the version of §3.9 and in a sentence of the §3.6 `iframe[src]` row that points at the new rule, `policy.json` only in its version, and the editor not at all, because it never writes such an iframe and loads one as nothing (`tests/fixtures/e1/`).

**Migration note for `"content-v3"`.** Production holds no body before the cut-over import (`AGENTS.md`, "The pre-import invariant"), so no production row needs rewriting. A body that another database stored under `"content-v2"` still verifies, but as `older_policy`, so it takes the read fallback, `S(content)` under content-v3, counted in `backend3_rich_text_read_resanitized_total` (§8.2), until its next save or a `content_normalize` run (§8.3) writes it under `"content-v3"`. For a body whose content-v2 output kept an empty `iframe`, `S(content)` differs from the stored bytes: the iframe is gone, and a marker paragraph around it stays, empty (`<p data-youtube-video=""></p>`). Every other body is only tagged again.

### 3.1 Canonical style string

There is one spelling for each visual result.

1. **Shorthands are expanded before sorting.** Property names are lower-cased. `border`, `border-width`, `border-style`, `border-color` and `border-<side>` are resolved in source order, with CSS cascade semantics, into four per-side triples. A single-colour `background` becomes `background-color`. No shorthand survives, so alphabetical order cannot change the cascade.
2. **Border sides.** A side whose style is `none` or missing is written as `none`. That covers the corpus' 9,782 `medium` sides and the 70 `medium`/`none`/`currentcolor` triplets **[500]**, all of which render as no border. Any other side is written `<width>px <style> <colour>`. `thin`, `medium` and `thick` become 1, 3 and 5 px. A missing colour becomes `currentcolor`. `hidden` stays `hidden`.
3. **Colours** become lower-case `#rrggbb`, or `#rrggbbaa` when the alpha is below 1. Named colours become hex (`black` to `#000000`, `whitesmoke` to `#f5f5f5`), and so do `rgb()` and `rgba()`. `windowtext` becomes `#000000`. `transparent` and `currentcolor` are kept, except where §3.3 forbids them (`span` `color`).
4. **Lengths** are px, with at most 2 decimals and trailing zeros removed. `pt` is ×4/3, `cm` ×96/2.54 (`1.0cm` becomes `37.8px`), `in` ×96, plus `mm`, `pc` and `q`. `%` is accepted only where §3.3 lists it. Negative values are rejected. A **locked** value is compared after this normalisation (so `0px auto` matches `0 auto`) and is always written in its one spelling.
5. **Order and syntax.** Declarations are sorted alphabetically by property and written `prop: value`, joined with `; `, with no trailing `;`. The last occurrence of a property wins. `!important` is stripped. An empty result removes the `style` attribute.
6. **Alphabet guard (server).** The output may contain only `a-z`, `0-9`, space and `# . % : ; / -`. `/` exists only for `aspect-ratio: 16 / 9`. A CSS comment needs `*` and `url(` needs `(`, so neither can appear. An output outside the alphabet is a bug: the attribute is dropped and an error is logged.

The admin's `canonicalStyle` (TypeScript) and the server's grammar (Rust) are the same rules written twice. Both must match every line of `css-vectors.jsonl`, which the Rust side generates (§13.6).

### 3.2 Elements and attributes

Attributes are written in the order listed. The editor's serialiser and the server's structural pass both enforce that order (§6, §7.5).

| Element | Attributes, in canonical order | Value rules |
|---|---|---|
| `p` | `style`, `data-youtube-video`, `data-padlet-embed` | `style` per §3.3. The two data attributes mark embed wrappers, and their value is always `""`. |
| `h1`, `h2`, `h3`, `h4` | `style` | `text-align` only. The toolbar offers H2-H4. `h1` exists for the legacy bodies that use it (33 **[500]**). |
| `strong`, `em`, `u`, `s`, `sub`, `sup`, `br`, `hr`, `blockquote`, `li`, `tr` | none | A `sub` or `sup` inside another `sub` or `sup` is unwrapped (§7.5). |
| `tbody` | `style` | locked (§3.3) |
| `span` | `style` | §3.3 |
| `ul` | `style` | §3.3 |
| `ol` | `start`, `type` | `start`: a non-negative integer of at most 4 digits; `1` is omitted. `type`: `a`, `A`, `i` or `I`; `1` is omitted. |
| `a` | `href`, `target`, `rel` | `href` per §3.6. `target` is forced to `_blank`. `rel` is always `noopener noreferrer` and always last. |
| `img` | `src`, `alt`, `width`, `height`, `style` | `src` per §3.6. `alt` is text. `width` and `height` are integers from 1 to 5000. |
| `table` | `style` | locked (§3.3) |
| `td`, `th` | `colspan`, `rowspan`, `style` | `colspan` 2-1000 and `rowspan` 2-65534; `1` is omitted. |
| `iframe` | `src`, `width`, `height`, `title`, `style`, `allow`, `allowfullscreen`, `referrerpolicy` | `src` per §3.6. `width` is an integer from 1 to 4000, or `100%`. `height` is an integer from 1 to 4000. `title` is text. `allow`, `allowfullscreen` and `referrerpolicy` are forced to their canonical values below. An `iframe` has no child nodes (§7.5). |

The canonical iframe values:

| Attribute | Value |
|---|---|
| `allow` | `accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share` |
| `allowfullscreen` | `""` |
| `referrerpolicy` | `strict-origin-when-cross-origin` |

`frameborder` is not stored. Both sites already reset borders with `* { margin: 0; padding: 0; border: 0 }`, and the editor's stylesheet does the same.

Never stored on any element: `class`, `id`, `name`, `lang`, `dir`, `title` (except on `iframe`), `aria-*`, `role`, `on*`, `srcset`, `sizes`, `srcdoc`, and every `data-*` attribute other than the two embed markers.

### 3.3 CSS properties per element

"Locked" means exactly one canonical value is accepted. Locked declarations cannot be used to restyle the page, and they exist only to make the layout identical on both renderers. Corpus counts are declarations **[500]**.

| Element | Property | Accepted input, and its canonical output | Corpus | Status |
|---|---|---|---:|---|
| `td`, `th` | `border-top`, `border-right`, `border-bottom`, `border-left` | `none`, `hidden`, or at most 3 components: a width from 0 to 20 px, a style (`solid`, `dashed`, `dotted`, `double`, `groove`, `ridge`, `inset`, `outset`, `none`, `hidden`) and a colour. Output per §3.1 rule 2. | 8,924 each, in 62 documents | kept |
| `td`, `th` | `border`, `border-width`, `border-style`, `border-color` | input only, expanded into the four sides | 70 × 3 | input only |
| `td`, `th` | `vertical-align` | `top`, `middle`, `bottom`, `baseline` | 8,522 | kept |
| `td`, `th` | `white-space` | `nowrap`, `normal` | 6,214 | kept |
| `td`, `th` | `width` | px from 1 to 2000. **`%` is not accepted**: the two renderers resolve it differently. The paste filter converts Word `%` widths to px (§5.2 step 8). | 5,173, plus 123 invalid `100%px`, which are dropped | kept |
| `td`, `th` | `height` | px from 1 to 2000 | 3,365 | kept |
| `td`, `th` | `box-sizing` | **locked** `content-box`. Present if and only if `width` or `height` is present: the canonicaliser and the sanitiser add it then and remove it otherwise. Angular has no `box-sizing` reset and frontend2 sets `border-box`, so a 64 px cell measured 75 px on one site and 64 px on the other. `content-box` keeps today's live geometry. | 0 | new |
| `td`, `th` | `text-align` | `left`, `center`, `right`, `justify` | 3,089 | kept |
| `td`, `th` | `background-color` (and a single-colour `background`) | a colour | 182 | kept |
| `table` | `border-collapse` | **locked** `collapse`, always present | 85 | kept |
| `table` | `max-width` | **locked** `fit-content`, always present | 0 | new |
| `tbody` | `display` | **locked** `table-row-group`, always present | 0 | new |
| `p`, `h1`-`h4` | `text-align` | `left`, `center`, `right`, `justify` | 12, plus 23 `p[align]` and 9 `<center>` that the import converts | kept |
| `ul` | `list-style-type` | `circle`, `square` (`disc` is the default and is omitted) | 8 | kept |
| `span` | `color` | a colour, **opaque only**: `transparent`, `currentcolor` and any alpha below 1 are rejected. The paste filter drops black, except on the editor's own clipboard, which keeps its colours as copied (§5.2, "The editor's own clipboard"; research: DECISIONS R40 (D172)). | 0 | new |
| `span` | `background-color` (and a single-colour `background`) | a colour | 0 | new |
| `span` | `font-size` | `em` from 0.5 to 3. Dropped on a span that has an ancestor span with `font-size`, so the bound cannot compound (§7.5). | 0 | new (15c) |
| `img` | `width` | px from 1 to 2000. The editor's presets stop at 700. Legacy widths are kept (53 are wider than 700 px). | 103 | kept |
| `img` | `display`, `height`, `margin`, `max-width` | **locked** `block`, `auto`, `0 auto`, `100%`, always present | 0 (103 legacy `height: Npx` become `auto`) | new |
| `iframe` | `width` | **locked** `100%` | 7 | new |
| `iframe` | `max-width` | px from 200 to 1280 | 0 | new (YouTube: 640) |
| `iframe` | `min-height` | **locked** `200px`. The YouTube shape always carries it, so the player meets YouTube's minimum of 200 × 200 px in any column at least 200 px wide ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D133). Accepted only on `iframe`, so a Padlet iframe could carry it too, but the Padlet shape does not. | 0 | new (YouTube) |
| `iframe` | `height` | `auto`, or px from 100 to 2000 | 7 | new (Padlet: 608) |
| `iframe` | `aspect-ratio` | **locked** `16 / 9` | 0 | new (YouTube) |

Three groups of cell rows are provisional: the rows that carry a border width (`border-top`, `border-right`, `border-bottom`, `border-left`, `border` and `border-width`, with the widths of `thin`, `medium` and `thick` of §3.1 rule 2), the `text-align` row and the `vertical-align` row. The Windows captures decide the Excel border-weight map and the General-alignment rule, which is about horizontal alignment only (§16 item 1). `vertical-align` is provisional with them because the same Excel rules write it on every Excel cell (§5.2 step 8). The paste slice that reads the captures confirms or changes these rows. `border-style` and `border-color` are not provisional: the weight map turns weights into widths and leaves styles and colours as written. `css/grammar.rs` marks the rows in the policy data, one reason per group. Confirming or changing a row is a policy change like any other in this section: it bumps `POLICY_VERSION` and ships with a `content_normalize` run (§3). If the change lands before the first body is stored, that run finds no row to rewrite. The in-place amendment that the maintainer confirmed on 2026-10-25, "Confirm all four as built" (item D87, research: DECISIONS R15), covers only the R11 hardening of §3.5 and §3.6 (§3), not these rows.

Why this list:

- **It covers the corpus.** 11 properties make up 99.6 % of the 62,935 stored declarations, and all 11 are on `td` and `table`. Every one of them is kept.
- **It covers new pastes.** The corpus has no `color`, `font-size` or `font-family`, only because the legacy editor build loaded no font or colour plugin. Word and Excel do send colour, size and highlight. Keeping them on spans is what makes "keep the styling" true for new pastes (15c).
- **Inline styles reach the readers.** They survive both renderers untouched. Across the 524 documents **[500]**, DOMPurify removed 0 style attributes. So this list, not the sites' own sanitisers, decides what readers see.

### 3.4 Rejected properties

| Property | Corpus | Emitted by | Why it is rejected |
|---|---:|---|---|
| `font-family`, `font` | 0 | Word and Excel, always | Renders only where Office fonts are installed, and overrides the site's typography (15c). |
| `font-weight`, `font-style`, `text-decoration`, `color`, `font-size` on `td`, `th` or a block | 2 (`h2` `font-style`) | Excel classes | They become marks inside the cell. TipTap's style parse rules read them on any element, so cell typography would never be a fixed point. The import turns `h2` with `font-style: italic` into `<h2><em>`. |
| `padding` and its sides | 0 | Word cells, Excel's `td { padding: 1px }` | The sites pad cells by 5 px. |
| `margin` (except the locked `img` value), `text-indent`, `line-height` | 7 (an embed wrapper `div`) | Word's `MsoNormal` | They break the sites' 700 px column centring. |
| `float` | 4 on `img`, plus 3 `img.left` | the legacy editor | Not layout-safe: Angular floats inside the 1000 px article, frontend2 inside the 700 px column. The import centres these images. |
| `position` (12), `top` and `left` (12), `padding-bottom` (6), `max-width` on `div` (7), `border` on `iframe` (7) | | legacy embed wrappers | Replaced by the canonical embed (§9, N1). |
| `width` and `min-width` on `table`; `col` and `colgroup` | 82, 0 | Excel, stock TipTap | Measured to break the layout match between the sites (§11.4). Widths live on cells. |
| `display`, `visibility` (except the locked values) | 0 | hidden Excel rows | Hidden rows are dropped at paste. |
| `background-image`, `list-style*` (except `list-style-type` on `ul`), `border-image`, `url()`, `var()`, `calc()`, `expression()`, `attr()`, `behavior`, `-moz-binding`, `mso-*`, `-webkit-*`, `--*` | 0 | web pages, Office noise | Exfiltration and tracking (`https:` `url()` would survive ammonia's own style filter), legacy script vectors, noise. |

### 3.5 Removed, unwrapped and forbidden elements

| Class | Elements | Behaviour |
|---|---|---|
| Removed together with their content | `script`, `style`, `title`, `xml`, `template`, `noscript`, `noembed`, `noframes`, `object`, `embed`, `applet`, `svg`, `math`, `textarea`, `select`, `button`, `marquee`, `video`, `audio`, `canvas`, `frameset`, `frame` | ammonia `clean_content_tags`. These are executable or raw-text content, Word's `<xml>` metadata (whose text would otherwise leak), the SVG and MathML namespace surface, and form controls. `button` and `marquee` are paragraph-scope boundaries: unwrapping them could leave a `<p>` inside a `<p>`. |
| Removed together with their content, by ammonia's namespace check | HTML elements whose names are on ammonia 4.2.6's SVG and MathML element lists, for example `g`, `path`, `line`, `text`, `desc`, `filter`, `mask`, `view`, `set`, `list`, `sum`, `max`, `min`, `in` and `or`. The complete list is `AMMONIA_FOREIGN_TAGS` in `src/domain/rich_text/report.rs`. | ammonia 4.2.6 removes an element in the HTML namespace whose name is on those lists, unless it also accepts the name as HTML (`a`, `font`, `script`, `span`, `style`, `title`) (ammonia@4.2.6:src/lib.rs, `check_expected_namespace`). None of them is in content-v1, and the editor never emits them. The removal report counts them as `element_removed`. Mixed-case SVG names such as `clipPath` and `foreignObject` never name an HTML element, because the parser lower-cases tag names, so they are unwrapped like any other unknown tag. A pinned test checks every name on the list against ammonia's output (§13.6); an ammonia upgrade re-reads ammonia's lists for names it adds (research: DECISIONS R11), and neither 4.2.5 nor 4.2.6 added any. 4.2.6 left the check and the lists as 4.2.5 had them. 4.2.5 fixed RUSTSEC-2026-0533 by changing only the cases of the check whose parent is a MathML or SVG element: a MathML text integration point (`mi`, `mo`, `mn`, `ms`, `mtext`) keeps an SVG element only if it is `svg`, and SVG's `foreignObject` keeps a MathML element only if it is `math`. content-v1 never reaches those cases. ammonia removes `svg` and `math` with their content (the row above) before it checks the namespace, and the parser keeps every SVG and MathML element inside an `svg` or `math` (its repairs, the adoption agency and foster parenting, move only HTML elements and whole `svg` or `math` roots, each with all its content), so every element the check sees has an HTML parent. The move to 4.2.5 changed no output; the fixtures `mathml-text-point-holds-svg` and `svg-foreign-object-holds-math` keep the advisory's shapes. Because no test through content-v1 can tell 4.2.4 and 4.2.5 apart, a pinned test holds ammonia's fix itself, in ammonia's own test configurations (§13.6). |
| Never in the tag list | `noscript`, `template`, `style`, `script`, `xmp`, `noembed`, `noframes`, `plaintext`, `textarea`, `title`, `listing`, `select`, `option` | A manifest CI guard fails if any of them enters the tag list (§13.6). Their parsing depends on the scripting flag, on raw text or on quirks mode, which is exactly what differs along the live sink chain (§7.5). `iframe` is the only raw-text element allowed, and it stays childless. |
| Unwrapped, text kept | everything else: `div`, `center`, `font`, `b`, `i`, `mark`, `code`, `pre`, `thead`, `tfoot`, `caption`, `colgroup`, `col`, `h5`, `h6`, `o:p`, … | The editor never emits them. The import maps the ones whose meaning matters before it sanitises (`b`, `i`, `thead`, `caption`, `h5`, `h6`, `center`; §9). Unwrapping `thead` or `caption` can leave HTML that re-parses differently, and the fixed-point loop absorbs that within its three passes (§7.5). |

### 3.6 URL rules

| Attribute | Rule |
|---|---|
| `img[src]` | After WHATWG parsing and dot-segment normalisation: a root-relative path that starts with `/storage/uploads/`, with no query and no fragment, whose last segment ends in `.jpg`, `.jpeg`, `.png`, `.gif` or `.webp` (any case). Absolute URLs on backend3's own hosts (`verseghy-gimnazium.net`, `backend.microshift.verseghy-gimnazium.net`, `backend3.microshift.verseghy-gimnazium.net`, and the retired `backend.verseghy-gimnazium.net`) are rewritten to root-relative. `data:`, `blob:`, `file:`, `cid:` and every other host are dropped, and an admin write is rejected with `image_src_rejected`. The characters are not restricted beyond what the `url` crate serialises, because 9 legacy image paths contain `(` and `)`, with one exception: the source is dropped when a segment of the serialised path, once percent-decoded, is `.` or `..`, contains `/`, `\` or NUL, or is not UTF-8 (research: DECISIONS R11). A static server or renderer that decodes the path would otherwise reach a different file than the one the path names. All 74 distinct legacy `/storage` image sources passed the rule as it was before that exception; the import's dry run re-checks them. An `img` left without `src` is removed (§7.5). |
| `a[href]` | `http`, `https`, `mailto` and `tel`, plus relative URLs that resolve to the page's own origin. A custom same-origin check rejects `//host`, `/\host` and tab- or newline-obfuscated forms, which the `url` crate classifies as relative. `#fragment` links are allowed. **Rejected:** a link that resolves to `/storage/…` on an own host (relative included) whose last segment ends in `.svg`, `.svgz`, `.htm`, `.html`, `.xhtml`, `.xht`, `.xml`, `.xsl` or `.xslt`. "Resolves to" means the file a static server would serve: the path is percent-decoded, its dot segments are resolved and repeated slashes merged after decoding, and it is compared in lower case, so `/%73torage/x.svg`, `/x/..%2Fstorage/x.svg` and `/STORAGE/x.SVGZ` are all rejected (confirmed as built, item D87 of research: DECISIONS R15). The corpus has 0 such links. |
| `iframe[src]` | `https` only. The host is exactly `www.youtube.com`, `www.youtube-nocookie.com` or `padlet.com`, with no user info and no port. A YouTube path is `/embed/<videoId>`, where the video id matches `[A-Za-z0-9_-]{11}`, exactly 11 characters, the only length YouTube documents (D132), or the literal `/embed/videoseries` only together with `list`, which is a whole playlist (D129; both [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md)). A Padlet path is `/embed/<key>`, where the key matches `[A-Za-z0-9_-]+`. A YouTube URL may carry only `start=<integer>` and `list=<[A-Za-z0-9_-]+>` in its query, in that order; `listType` is never accepted, because the editor maps the one form it keeps (§4.3 row 9). A `list` value has no length bound beyond the body limit of §7.2, on the server or in the editor, because YouTube documents none: asked whether it should get one, on both sides or only in the insert dialog and the URL paste rule, the maintainer answered "No bound (as built)" on 2026-11-15 (research: DECISIONS R38 (D165)). A Padlet URL has no query. No fragment. The editor always writes `www.youtube-nocookie.com`. An `iframe` left without `src` is removed (§7.5; research: DECISIONS R69 (D326)). |

ammonia's same-origin check for relative URLs runs after `attribute_filter`, and the filter's output is never checked against the scheme list again. The rules above are safe under that order: `image_src` returns a root-relative path, `embed_src` returns an `https` URL, and `a[href]` is returned unchanged. The P0 oracle re-checks every rule on the output anyway (§13.6).

### 3.7 Canonical shapes

These are the shapes that the editor, the paste filter and the import emit. The sanitiser accepts them unchanged.

**Paragraphs, headings, lists and quotes.**

```html
<h2 style="text-align: center">Eredmények</h2>
<p>Szöveg <strong>félkövér</strong>, <span style="color: #c00000; font-size: 1.25em">piros és nagy</span>.</p>
<ol start="5" type="a"><li>első</li><li><p>két</p><p>bekezdés</p></li></ol>
<ul style="list-style-type: circle"><li>pont</li></ul>
<blockquote>Egy bekezdéses idézet</blockquote>
```

**Tightening.** A lone paragraph without attributes is stored without its `<p>` when it is the only child of `td`, `th`, `blockquote` or `li`, or the first child of an `li` whose other children are all lists. A lone cell paragraph whose only attribute is `style="text-align: …"` is tightened too, and the declaration moves to the cell. TipTap re-wraps such text in a paragraph on load. Without tightening, frontend2 would wrap every `nowrap` cell and add 21 px under every list item.

One paragraph is not tightened: an empty first paragraph of a list item whose other children are all lists is kept, as `<li><p></p><ul>…</ul></li>` (or `<ol>`). A TipTap list item must start with a paragraph (`paragraph block*`), and TipTap 3.32 loads `<li><ul>…</ul></li>` as an item without its nested list, which moves out of the item as a sibling list. The tightened form would change on the next save and would not be a fixed point ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §2), while the kept form loads back unchanged. Load and paste stay stock TipTap, so every writer writes the kept form itself: the serialiser (§6 step 2.3), the import ([data-migration.md](data-migration.md) N5b (4)), which writes a legacy `<li><ul>`, also one with only whitespace before the nested list, as `<li><p></p><ul>`, the only fixed point that keeps the nesting, and the Word list filter, which writes a skipped list level the same way (§5.2 step 5). The public HTML has an empty `<p></p>` at such items: it adds no space on Angular and a 21 px paragraph margin on frontend2 (§11.4).

**The maintainer's answer.** The serialiser was built with this exception before this section had it, and the register asked the maintainer about it (research: third decision register D148). The maintainer answered on 2026-11-15 (research: DECISIONS R31), with the recommended option. The register's question, the answer, and the consequence the register gave for that option:

- **D148**, "editor.md §3.7 'Tightening' stores a list item's first paragraph without its `<p>` when the item's other children are all lists, and data-migration.md N5b (4) applies that to imported bodies. When that paragraph is empty, the result, `<li><ul>…</ul></li>`, does not load back as the same item. Should the editor and the import keep the empty paragraph (`<li><p></p><ul>…</ul></li>`), as the serialiser does now? Or should they store `<li><ul>` and have the editor's load put the paragraph back?": "Keep the empty paragraph (as built); amend §3.7 and N5b". Its consequence: "No code change now. post-pass.ts stays, and so do the five fixed expectations that pin `<li><p></p><ul>`: two post-pass.test.ts cases, plus two canonical bodies and the U+0000 case in to-stored-html.test.ts. §3.7 'Tightening' and N5b (4) gain the exception and cite this answer. 'Provisional' goes from §6 step 2.3 and the code comments, and §16 item 7 closes. A §3 change bumps POLICY_VERSION (editor.md §3, which §16 item 7 points to). editor-images-embeds (wave 9) already bumps it to content-v2 for D129, D132 and D133 (ADR 0043). So this docs change lands by then and shares that bump, as ADR 0043's own docs changes do, and the content-v2 note in editor.md §3 names it. After that PR it needs a bump of its own. policy.json and the sanitiser do not change. Load and paste stay stock TipTap, so a `<li><ul>` from elsewhere still splits, and each writer must write the kept form itself. normaliser-tables (wave 22) writes a legacy `<li><ul>`, also one with only whitespace between, as `<li><p></p><ul>`, the only fixed point that keeps the nesting. If it misses a case, the editor round trip fails on that body, and editor-corpus-job and V13 report it. paste-word-lists (wave 12) writes a skipped Word level the same way. A filter that misses one loses the nesting, as stock TipTap does today, and no check reports it. editor.md §11.3's third tight-paragraph selector also matches the kept paragraph, so editor-surface-styling (wave 21) excludes it and the editor shows frontend2's spacing. The public HTML has an empty `<p></p>` at such items. It adds no space on Angular and a 21 px paragraph margin on frontend2."

**Table.** The cell styles come from an Excel paste:

```html
<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td colspan="2" style="background-color: #d9d9d9; border-bottom: 1px solid #000000; border-left: none; border-right: 1px solid #000000; border-top: 1px solid #000000; box-sizing: content-box; height: 20px; text-align: center; vertical-align: middle; white-space: nowrap; width: 128px"><strong>Eredmény</strong></td></tr></tbody></table>
```

There is no table width, no `colgroup`, no `thead` and no `caption`. Header cells are `th` inside `tbody`. Measured in Chrome 156, this shape gives identical table geometry on the live Angular article and on the frontend2 replica at a 1280 px window: a 579 px table, centred, with cells of 383 and 176 px (research: editor design §4.3).

**Image.** Always a paragraph of its own, at the top level:

```html
<p><img src="/storage/uploads/posts/612/kep.jpg" alt="A díjazottak a színpadon" width="350" height="495" style="display: block; height: auto; margin: 0 auto; max-width: 100%; width: 350px"></p>
```

`width` and `height` are the natural pixel size scaled to the display width, so the aspect ratio is known before the image loads. Angular moves the `img` in front of its paragraph and sets `max-width` from the inline width. frontend2 keeps it in place. With this shape both give the same box.

**YouTube.**

```html
<p data-youtube-video=""><iframe src="https://www.youtube-nocookie.com/embed/dQw4w9WgXcQ?start=30" width="640" height="360" title="Videó" style="aspect-ratio: 16 / 9; height: auto; max-width: 640px; min-height: 200px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>
```

The video id is exactly 11 characters of `[A-Za-z0-9_-]`, as on the server (§3.6). A whole playlist is stored as `https://www.youtube-nocookie.com/embed/videoseries?list=<id>`, with the same attributes. That is what YouTube's Share > Embed code gives a playlist once `si` is dropped, and `videoseries` is never stored without `list`. Query parameters other than `start` and `list` (for example `si`, `rel`, `feature`) are dropped by the editor; §4.3 row 9 says which drops it reports. A `t=<n>` or `t=<n>s` in a share, watch or shorts link becomes `start` (§4.3 row 9). `min-height: 200px` keeps the player at YouTube's minimum of 200 × 200 px: in a column at least about 356 px wide the player is exactly 16:9, as before, and in a narrower one it keeps the column width and is 200 px tall (343 × 200 instead of 343 × 193), never leaving its column. YouTube should letterbox the video inside the box; that was not tested (research: youtube-embed §6). All of this is [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md).

**Padlet.**

```html
<p data-padlet-embed=""><iframe src="https://padlet.com/embed/KEY" width="100%" height="608" title="Padlet" style="height: 608px; width: 100%" allow="accelerometer; autoplay; clipboard-write; encrypted-media; gyroscope; picture-in-picture; web-share" allowfullscreen="" referrerpolicy="strict-origin-when-cross-origin"></iframe></p>
```

**Link.**

```html
<a href="https://example.org/" target="_blank" rel="noopener noreferrer">link</a>
```

### 3.8 Serialisation dialect and whitespace

The stored string is what html5ever 0.40.1 writes, so the server's re-serialisation is byte-identical (html5ever@0.40.1:src/serialize/mod.rs, `write_escaped`). The server writes it with a serializer of its own, which proptests compare with html5ever's (§7.4):

- In text, only `&`, `<`, `>` and U+00A0 are escaped (`&amp;`, `&lt;`, `&gt;`, `&nbsp;`).
- In attributes, `&`, `"`, `<`, `>` and U+00A0 are escaped.
- Every other character is literal UTF-8. No other named entity remains.
- Attribute values are always double-quoted. An empty value is written `=""`. Void elements get no slash.
- There are no comments and no whitespace-only text nodes between block elements.
- **Whitespace inside textblocks.** Collapsible ASCII whitespace (space, tab, LF, CR, FF) is stripped at the start of a textblock, at its end and directly after a `<br>`. Each inner run is written as one space when it is one character long, and otherwise as (n − 1) U+00A0 followed by one space. This equals what prosemirror-model 1.25.12 keeps on the next load (`from_dom.ts`, `addTextNode` and `finish`). Without it, a paragraph split at an image or embed, or two typed spaces, would not be a fixed point.

### 3.9 The policy manifest

- `cargo loco task rich_text_manifest` writes two files from the Rust policy:
  - `policy.json`: the tags, the attributes per tag with their value rules, the CSS properties per element with their grammar and locked values, the border constants, the URL rules, the embed providers, the elements removed with their content, the forbidden-tag list and `POLICY_VERSION`. `urls.embed` carries the YouTube provider's id length (11) beside the shared id alphabet, and the rule that `videoseries` is a YouTube path only together with `list`, so the YoutubeEmbed node reads the server's rules instead of its own copy ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D129, D132);
  - `css-vectors.jsonl`: one line per test case, `{element, input, output}`, where `output` is the canonical string or `null` for a rejected declaration.
- Both are committed under `admin/src/rich-text/`. The admin's paste filter, `canonicalStyle` and the custom TipTap attributes import `policy.json`.
- CI fails if the committed copies differ from the task's output ([ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md)).

**The task.** It runs from the repository root, where it writes `admin/src/rich-text/`; `dir:<directory>` names another existing directory, and any other argument is refused. It never creates the directory, rewrites a file only when its bytes differ (through a temporary file that is flushed to disk and renamed into place, so a reader never sees half a file), and, like every task, works under its advisory lock and exits 0 when another run holds it ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md) §4). It renders from `SanitizePolicy::content_v1()`, never from deployment settings, because the committed copy must be the same everywhere; the work bounds of §7.2 are not part of the dialect and are not written. It refuses to render a tag list that holds a tag of §3.5's "Never in the tag list" row, and an element whose `style` attribute and CSS grammar do not come together. The Rust code is `src/domain/rich_text/manifest.rs` (pure) and `src/tasks/rich_text_manifest.rs`.

**The checks.** The `Contract` job runs the task after the ts-rs and OpenAPI tests, then `scripts/ci/check-contract-drift.sh`, which fails when either committed file changed, then `scripts/ci/check-rich-text-manifest.sh`, which reads the committed `policy.json` with jq and its own copy of the thirteen forbidden tags and fails when `tags` or the keys of `elements` hold one (in any case), or when `forbidden_tags` lacks one. `tests/rich_text/manifest.rs` gives the drift answer in every test run too, with the command that fixes it. A policy change therefore runs the task and commits both files in the same PR.

**`policy.json`, member by member.** The file is JSON pretty-printed with two spaces, ending in a newline. Every list and map keeps the order of the Rust table it comes from.

| Member | Content |
|---|---|
| `$comment` | where the file comes from, and that it is never edited by hand |
| `policy_version` | `POLICY_VERSION`, `"content-v3"` |
| `tags` | the §3.2 elements, in §3.2 order |
| `elements` | one entry per tag, in the same order: `attributes`, the §3.2 attributes in canonical order, each `{name, value}`; and `style`, the element's §3.3 properties, or `null` for an element without a `style` attribute |
| `removed_with_content` | the first row of §3.5: the elements removed together with their content through ammonia's `clean_content_tags` |
| `removed_by_namespace_check` | the second row of §3.5: the HTML-namespace names that ammonia's namespace check removes together with their content (`AMMONIA_FOREIGN_TAGS`). They are ammonia 4.2.6's lists, not a policy table, and are exported so that the admin's paste filter removes the same elements with their content instead of unwrapping them |
| `forbidden_tags` | the §3.5 "Never in the tag list" row |
| `css.alphabet` | every character a stored style may contain (§3.1 rule 6) |
| `css.border` | the cell border styles; the widths of the `thin`, `medium` and `thick` keywords; `initial`, the `{width, style, colour}` that `border` and `border-<side>` give each part they leave out (CSS's initial values, 3 px, `none`, `currentcolor`); `unset`, the parts a side keeps when no declaration sets them (the `border: 0` reset, 0 px, `none`, `currentcolor`; research: DECISIONS R23, D118); and the widest side. Widths are in px (§3.1 rule 2, §3.3, §7.3) |
| `urls.schemes` | the schemes a URL attribute may use |
| `urls.own_hosts`, `urls.storage_path_prefix` | backend3's own hosts and the `/storage/` prefix, for the image rewrite and the link rule of §3.6 |
| `urls.image` | the image path prefix and the image extensions |
| `urls.link` | the extensions a link into `/storage/` on an own host must not end in |
| `urls.embed` | the one scheme, the characters of an embed id and of a `list` value, and the providers: `hosts`, `path_prefix`, `id_length`, `list_only_id` and `query`. `id_length` is the exact length of an id, or `null` for any length (YouTube 11, Padlet `null`); `list_only_id` is the one id that is a path only together with `list`, whatever its length, or `null` (YouTube `videoseries`, Padlet `null`); `query` lists the parameters a URL may carry, in the order they must appear, each optional, with its value kind (`digits` or `id`), and an empty `query` allows no query at all. The YouTube node and the admin's `embedSrc` read the id rules from here ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D129, D132) |

An attribute's `value` is `{"kind": ...}` with the rule's parameters: `style` (the element's `style` list applies), `text` (kept as written), `marker` (always `""`), `integer` (`min`, `max`, and `omitted`, the value that is left out instead of stored, or `null`), `integer_or_full` (`min`, `max`, and `full`, the one other value, `100%`), `enumerated` (`values` and `omitted`), `forced` and `link_rel` (`value`, the only value, which the sanitiser writes when it is missing), and the URL rules `image_src`, `embed_src` and `link_href` (§3.6, with the data under `urls`).

A `style` entry is `{property, grammar, role, presence, provisional}`. `grammar` is `{"kind": ...}`: `keyword` (`values`, and `omitted`, a default that is accepted and left out), `px`, `auto_or_px` and `em` (`min` and `max`), `colour` (`opaque_only`), `border_side`, the input-only `border_widths`, `border_styles` and `border_colours`, or `locked` (`value`). `role` is `stored` or `input_only` (a shorthand that is expanded and never stored). `presence` is `optional`, `always` (a locked declaration the sanitiser adds when it is missing) or `when_sized` (present exactly when the style has a `width` or a `height`). `provisional` names the group of §3.3 that waits for the Windows captures (`excel_border_weights`, `excel_general_alignment`, `excel_vertical_alignment`), or is `null`. The reader rules for input spellings (units, named colours, `rgb()`, the declaration and component limits) are not in the file; `css-vectors.jsonl` pins them.

## 4. TipTap schema

### 4.1 Packages and pins

- Every `@tiptap/*` package is **3.35.2** (MIT, published 2026-12-07): `core`, `react`, `pm`, `starter-kit`, `extension-document` (for `Document.extend`, §4.2; StarterKit does not re-export it), `extension-heading` (for `Heading.extend`, §4.3 row 1a; not re-exported either), `extensions` (Placeholder, §4.3 row 14), `extension-table`, `extension-text-style`, `extension-text-align`, `extension-list`, `extension-link`, `extension-subscript`, `extension-superscript`.
- They sit on prosemirror-view 1.42.7, prosemirror-model 1.25.12 and prosemirror-tables 1.8.5, all MIT, through `@tiptap/pm`. `@tiptap/pm` only requires caret ranges (`^1.42.6`, `^1.25.12`, `^1.8.5`), so these three are pinned exactly through the package manager's overrides and the lockfile.
- Versions are pinned exactly. A Renovate or Dependabot PR for `@tiptap/*` or `prosemirror-*` must pass the private corpus job (§13.4), because the serialiser relies on a prosemirror-model internal (§6) and the paste filter relies on prosemirror-view's paste order (§5.1).
- The corpus job is not built yet. Until it is, the maintainer decides at review whether an update may merge on stand-ins. 3.35.2 was accepted on these: the Contract job regenerated the golden files of all 429 committed fixtures with no drift, the paste tests passed in Chromium, Firefox and WebKit, and the published diff was read for changes to the schema, the HTML parse rules, the serialiser and the paste order (there were none).

### 4.2 Document and the media group

- `Document.extend({ content: '(block | media)+' })`, with StarterKit's own document switched off.
- `SiteImage`, `YoutubeEmbed` and `PadletEmbed` are in the group **`media`**. That makes them legal only at the top level: never in a cell, list item, quote, heading or link. Toolbar buttons use `editor.can()` and disable themselves elsewhere.
- The reason is Angular's `processCustomTags`. It moves every `<img>` in front of its parent element. An image in a link loses the link, an image in a cell is moved above the table, and an image directly in the article jumps to its top (website_frontend@f74c765:apps/frontend/src/app/modules/shared/components/page-renderer/page-renderer.component.ts).

### 4.3 Extensions and custom attributes

| # | Extension | Configuration | Parse rules | Canonical output |
|---|---|---|---|---|
| 1 | `StarterKit` | `document: false`, `code: false`, `codeBlock: false`, `trailingNode: false` (otherwise `<p></p>` is appended after every final table), and `heading`, `bulletList`, `orderedList` and `link` switched off for the extended versions of rows 1a-1d. **No `HTMLAttributes.class` anywhere**: the kit's `text-node`, `heading-node`, `list-node`, `block-node` and `link` classes would be serialised into storage. | stock | `p`, `h1`-`h4`, `strong`, `em`, `u`, `s`, `br`, `hr`, `blockquote`, `ul`, `ol`, `li` |
| 1a | Heading | Levels 1-4. Heading's parse rules map only the configured levels, so `h1` must stay in the list or a legacy `h1` would become a paragraph. The paste filter maps Word's `h1` to `h2`, `h2` to `h3`, and `h3` and below to `h4`. `Heading.extend` limits the input rules and keyboard shortcuts, which stock derives from the same levels, to H2-H4 (`## ` to `#### `, Mod-Alt-2 to Mod-Alt-4), so typing `# ` or pressing Mod-Alt-1 makes no new `h1` (§3.2); the commands still accept level 1, so a legacy `h1` can be kept or changed. | stock | `<h2 style="text-align: center">` |
| 1b | Link | `openOnClick: false`. `autolink: true` applies to typing only: the load transaction carries `preventAutolink`, the URL paste rule is off, autolink skips transactions whose `uiEvent` is `paste` or `drop`, and `linkOnPaste: false` (stock's handler links a selection to a pasted URL without asking `isAllowedUri`, and, as a `handlePaste` of an extension with priority 1000, it would run before step 4 of §5.1 at TipTap's default priority). Protocols http, https, mailto and tel; linkifyjs knows the first three, and `tel` is registered as `{ scheme: 'tel', optionalSlashes: true }`. linkifyjs 4.4 finds no `tel:+…` URL, so that form is linked only through the link dialog. `isAllowedUri` also accepts relative URLs and `#`. `HTMLAttributes: { target: '_blank', rel: 'noopener noreferrer', class: null }`. The server keeps an empty `href` and an `a` without `href` (with `target` and `rel`), so the parse rule keeps an `a` whose `href` is missing, empty or allowed, and `renderHTML` writes `href` only when the rule allows it, never stock's `href=""` for a refused one. | `a` | `<a href="…" target="_blank" rel="noopener noreferrer">`, `rel` always last |
| 1c | OrderedList | Stock `start` and `type` attributes, narrowed to the §3.2 values: `start` is read with the server's integer rule, and `type` keeps only `a`, `A`, `i` and `I` (stock keeps any string and `parseInt`s `start`). 3.32 parses `type` from the `type` attribute, from `list-style-type` on the `ol`, or from the first `li`. It renders `type` only when it is not `1`, and `start` only when it is not 1. In the **editor view only**, a node decoration adds `data-vfg-list-type` (`lower-alpha`, `upper-alpha`, `lower-roman`, `upper-roman`), which the stylesheet maps to `list-style-type` after its reset (§11.2). `toStoredHtml` serialises the document, not the view, so the decoration is never stored. | stock | `<ol start="5" type="a">` |
| 1d | BulletList | `.extend` with the attribute `listStyleType`, `circle` or `square` (`disc` is the default and becomes `null`), read by the raw style reader | adds `ul[style]` | `<ul style="list-style-type: circle">` |
| 2 | `TextAlign` | `types: ['paragraph', 'heading']`, `alignments: ['left', 'center', 'right', 'justify']`, `defaultAlignment: null`. `parseHTML` is overridden to use the raw style reader instead of `element.style.textAlign`. When the selection is a cell selection or sits in a cell (the innermost cell that holds all of it, so a selection from a nested table's cell into the text around that table aligns the outer cell), the toolbar's align command sets the cell's `textAlign` and clears the paragraph's, so the cell stays tight (§3.7). The extension's own `setTextAlign`, `unsetTextAlign` and `toggleTextAlign` do this, so the keyboard shortcuts align a cell too: in a cell they set or remove the alignment of every selected cell and clear it on the paragraphs and headings in them, leaving those of a nested table to its own cells; `toggleTextAlign` removes it only when every selected cell has it. | — | `style="text-align: justify"` |
| 3 | `Underline` (in StarterKit), `Subscript` and `Superscript` (separate packages, added explicitly) | `Subscript.extend({ excludes: 'superscript' })` and `Superscript.extend({ excludes: 'subscript' })`. The stock 3.32.0 marks set no `excludes`, so toggling both on one run would store `<sub><sup>2</sup></sub>`, which the server's structural pass rewrites. With `excludes`, the mark applied last (or parsed innermost) wins. | stock | `u`, `sub`, `sup` |
| 4 | `TextStyleKit` (`@tiptap/extension-text-style`) | `fontFamily: false`, `lineHeight: false`. `color` and `backgroundColor` get a `parseHTML` override that sends the value through `canonicalStyle` (hex only, so `var()` is rejected and the kit's `var(--mt-accent-…)` palette is replaced by literal hex). `fontSize` is kept only as `em` from 0.5 to 3 (15c). A nested `span` inherits the declarations of the spans around it, its own winning, as stock `mergeNestedSpanStyles` gives; that option is off, because it writes every outer declaration into the inner `style` attribute, which pushes a deep span's own declarations past the reader's 32-declaration limit (§7.3), and the inheritance is computed from each `style` attribute read on its own. | `span[style]` | `<span style="background-color: #ffff00; color: #c00000; font-size: 1.82em">` |
| 5 | `Table` | `.extend`: `resizable: false`, `renderWrapper: false`, **`View: null`**. In 3.32, `addNodeView` installs its table view even when the table is not resizable, and that view writes a colgroup and `min-width`. With `View: null` the editor shows our `renderHTML`, which is the public shape. `renderHTML` is overridden, because the stock one always writes a colgroup and `width` or `min-width`. prosemirror-tables' `tableEditing` stays and keeps tables rectangular. A plugin of the table runs before it and does three things more. It first ends each `colspan` that runs into a rowspan from above before that rowspan, so `fixTables` never meets a collision: its own fix adds more cells than the rows lack, and the more rows the colliding cell spans, the more (5 rows of 5 cells in all were stored 12 columns wide instead of 3). In a table with a short row, which `fixTables` would add cells to, it then narrows each cell's `colspan` by the columns it crosses in which no cell starts, which HTML calls a table model error and a browser gives no width of its own: prosemirror-tables pads every row to the widest row's spans, so one `colspan="1000"`, which the server keeps (§7.3), turned each short row into a thousand empty cells (a 619-byte body was stored as 270 KB, and a body of a few KB passed the 2 MiB input limit after one load). A table that gets cells is then at most as wide as it had cells, so it is stored with at most its rows times its cells (`fixTablesFully` in `site-table.ts` has the proof). A rectangular table keeps its spans, so the §3.7 Excel cell keeps `colspan="2"`. The plugin then repeats `fixTables` and the narrowing until no table has a problem, because `fixTables` adds some cells at the start of a row, which moves the row's own cells, so a `colspan` can run into a rowspan again. One call runs at most 8 passes; in the editor the plugin and `tableEditing` take turns until neither changes anything, so a body with colliding spans reaches its fixed point in one load. | `table` | `<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group">…</tbody></table>` |
| 6 | `TableRow` | stock | `tr` | `<tr>` |
| 7 | `TableCell`, `TableHeader` | `.extend` with the attributes `backgroundColor`, `borderTop`, `borderRight`, `borderBottom`, `borderLeft`, `height`, `textAlign` (replaces the parent's `align`, which lacks `justify`: 17 cells **[500]**), `verticalAlign`, `whiteSpace` and `width` (px only). All are parsed from one memoised `readCellDecls(el)`, which reads the raw `style` plus the `align`, `valign`, `bgcolor`, `width` and `height` attributes and returns canonical declarations: the hints in the WHATWG rendering rules' meaning (`align` `left`, `right`, `justify`, and `center`, `middle` or `absmiddle` as `center`; `valign` `top`, `middle`, `bottom`, `baseline`; `bgcolor` as a named colour of CSS Color 4, `#rgb`, `#rrggbb` or `rrggbb`, never `transparent`, `currentcolor` or a system colour, which HTML's legacy colour rules do not read as named colours; `width` and `height` as px, never a percentage or zero). The hints and the `style` are each read through `canonicalStyle` on their own, so a hint never counts towards the style's 32 declarations, and the `style` wins, as an inline style wins over a presentational hint: a hint is left out whenever the `style` declares its property, a shorthand that sets it (`background`) or `all`, whether or not the declaration can be read and the server can store its value, so `<td width="120" style="width: 50%">` keeps no width. The attribute names are the policy's stored cell properties in camel case. `colspan` and `rowspan` come from the parent, read with the server's integer rule (§7.3; `1` omitted). `colwidth` is never read and `rendered: false`: content-v1 has no column widths. Each attribute has `renderHTML: () => ({})`, and a node-level `renderHTML` builds one sorted style string, so the order in which attributes are registered cannot change the bytes. It adds `box-sizing: content-box` whenever `width` or `height` is set. | `td`, `th` | see §3.7 |
| 8 | **`SiteImage`** (own node; nothing reused from the stock Image) | `group: 'media'`, `atom`, `draggable`. Attributes: `src` (required), `alt` (`null` means missing), `displayWidth` (px), `ratio` (height over width, from the natural size or a legacy style), `uploadState` (`pending` or `failed`; not rendered) and `localKey` (not rendered). React node view through `ReactNodeViewRenderer(SiteImageView, { as: 'p' })`, so the wrapper is a `p` and gets the paragraph margins of the stored `<p><img></p>`. Inside it the view renders phrasing elements only: `NodeViewWrapper as="span"`, plus `span`, `button` and `img`, with dialogs portalled out. The chrome carries `data-vfg-ui` (§11.2): upload progress, the red „Alt szöveg hiányzik” badge, the alt dialog, size presets of **175, 350, 525 and 700 px** (a quarter to the whole 700 px column), and a drag handle clamped to 50-700 px. | ① a `p` whose only content is one `img[src]`, optionally inside one `a`, `strong`, `em` or `span` chain, which is dropped and reported (priority 60); ② `img[src]` (priority 50), a fallback only. A paste brings no outside picture (§5.3), and the import moves legacy images out of cells, lists, quotes, headings and links (§9), because ProseMirror's own placement would cut a table or list in two around the image. | §3.7 |
| 9 | **`YoutubeEmbed`** (own node; the stock YouTube extension writes about 12 option attributes and parses only its own wrapper) | `group: 'media'`, `atom`. Attributes: `videoId` (`[A-Za-z0-9_-]{11}`, or `videoseries` only together with `list`; both rules come from `policy.json`, §3.9), `start` (the digits of the address as written, or null: §3.6 keeps any digits, so a stored `start=007` loads back unchanged), `list` (playlist id or null), `title`. An insert dialog that takes a URL or YouTube's embed code and has a title field, a paste rule for a lone URL, and the plain-text route for embed code (§5.1). These and the parse rules read YouTube input through one reader, whose rules follow this table. | `p[data-youtube-video]` (70), `div[data-youtube-video]` (70, other TipTap installs), a `p` with one allowed iframe (65, legacy), a bare `iframe[src]` on an allowed host (60, YouTube's "Share, Embed" code, from an HTML clipboard or from the plain-text route) | §3.7 |
| 10 | **`PadletEmbed`** (own node) | `group: 'media'`, `atom`. Attributes: `key` (`[A-Za-z0-9_-]+`), `height` (px, default 608), `title`. The paste filter reduces Padlet's embed snippet (a wrapper `div` and a "Made with Padlet" link) to the iframe. Row 9's plain-text route does not take the snippet, because it is wrapped in a `div`. The current snippet markup is unverified and must be captured as a fixture (§16 item 2). | `p[data-padlet-embed]`, a lone `iframe[src^="https://padlet.com/embed/"]` | §3.7 |
| 11 | **`OfficePaste`** (own extension; options `{ policy, notify, parser? }`: `parser` is the inert `DOMParser` of the clipboard HTML and of embed code, made at the first paste when left out; `filter` and `reportError` are test hooks, the paste filter and the fallback's error report) | Uses TipTap's extension-level `transformPastedHTML` (core 3.20 and later, chained) and a ProseMirror plugin with `handleDOMEvents.paste` and `drop`, `handlePaste` and `handleDrop`, and `clipboardTextParser` (the plain-text route of row 9). §5 is its specification. | — | — |
| 12 | **File drops** (classified by `ImageUploads` on the DOM `drop` event, before ProseMirror's `handleDrop`: §5.4, "As built"; neither the official `@tiptap/extension-file-handler` nor the kit's copy, which always base64-encodes) | §5.4. The 3.32.0 FileHandler consumes every drop that holds an allowed file before it calls `onDrop`, including a drop that also carries HTML (@tiptap/extension-file-handler@3.32.0:src/FileHandlePlugin.ts), so it cannot tell a dragged Word selection from a dropped file. | — | — |
| 13 | **`ImageUploads`** (own extension; options `{ notify, uploadFiles? }`. `uploadFiles({ view, files, pos }): void` is the image button's upload path: it gets the dropped files, of any type, and the place for their images. The image upload of §10.1 provides it, with `uploadImage(file): Promise<{src, width, height}>` behind it; left out, every dropped file is refused with `editor.image.upload_failed`) | Uploads only a `File` chosen in the image dialog or dropped from disk. An image picked from the media library is inserted with its existing `src`, which must pass the §3.6 image rule, and is not uploaded again. Nothing from a paste is ever uploaded. `setNodeMarkup(…, { addToHistory: false })` when an upload finishes. The pending count lives in the extension's storage. | — | — |
| 14 | UndoRedo, Dropcursor, Gapcursor, ListKeymap (StarterKit); Placeholder (the hint text of an empty editor) | stock | — | — |

**YouTube input rules (row 9).** [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) sets them (the maintainer's answers of 2026-11-01, research: DECISIONS R28), and [ADR 0049](adr/0049-youtube-mix-lists-dropped-from-links.md) adds the Mix rule (the answer of 2026-11-15, research: DECISIONS R38, item D164). One reader in YoutubeEmbed applies them to every input: the parse rules, the lone-URL paste rule, the insert dialog and the plain-text route. It reads an iframe's `src` only through a DOM parse, so `&amp;` is decoded, and the node always writes the canonical shape of §3.7.

- **Embed code as plain text (D128).** A paste that carries no `text/html` and whose trimmed `text/plain` is exactly one `<iframe …></iframe>` element is parsed in an inert `DOMParser` document and goes through the parse rules above as an HTML paste does (rule 60). Anything else stays text, including an iframe from a host outside §3.6 and Padlet's snippet (row 10). `editor-images-embeds` builds the reader, and the insert dialog uses it to take the code as well as a URL. `OfficePaste` (`admin/src/rich-text/extensions/office-paste.ts`) calls it from the `clipboardTextParser` hook of §5.1.
- **Lone URLs (D130).** The paste rule and the insert dialog accept exactly: `youtu.be/<id>`; `/watch?v=<id>`, `/shorts/<id>` and `/playlist?list=<id>` on `www.youtube.com`, the bare `youtube.com`, `m.youtube.com` and `music.youtube.com`; `/embed/…` on `www.youtube.com` and `www.youtube-nocookie.com`. A Short's link becomes the standard `/embed/<id>` player at 16:9, the Short pillarboxed, as YouTube's own Embed code gives a Short. A `/playlist` link becomes `/embed/videoseries?list=<id>`, unless its list is a Mix (below). `m.` and `music.` links have not been captured.
- **Playlists (D129).** `/embed?listType=playlist&list=<id>` becomes `/embed/videoseries?list=<id>`, with the list kept as given: the same URL a pasted Share > Embed playlist gives once `si` is dropped. `listType=user_uploads` (its list is a user name, not a playlist) and `listType=search` (a 4xx since 2020-11-15) are refused with an `editor.*` message.
- **Mix lists (D164).** A `youtu.be`, watch or shorts link whose `list` starts with `RD`, a YouTube Mix, embeds only its video: the list is dropped, and the dropped-options notice below says so. A `/playlist` link with such a list names no video, so it is refused with `editor.youtube.list_type`. An `/embed/` address, embed code and a stored iframe keep any list, as §3.6 does, so a stored body loads back unchanged.
- **Start time (D131).** On a `youtu.be`, watch or shorts link, a `t` that matches `^\d+s?$` becomes `start`. If the link also has `start`, `start` wins. `t=0` gives no start, as YouTube's Share panel writes no `t` at 0:00. An `/embed/` src reads only `start`, which is what YouTube writes there, and keeps its digits as written. Any other spelling of `t` (for example `1m30s`) is dropped like `si`.
- **http (D136).** `http` is accepted on the same hosts and paths, and the node writes its usual `https://www.youtube-nocookie.com/embed/<id>` address, with no message, so no http address reaches the server.
- **Video id (D132).** An id that is not 11 characters is refused at insert and at URL paste; the server refuses it too (§3.6). `videoseries` is taken only together with `list`.
- **Dropped options (D134).** When `controls=0`, `end`, `autoplay=1`, `loop`, `playlist` or a link's Mix list (D164) is dropped, the editor shows one notice per paste or insert, for example „A YouTube-videó néhány beállítása (például a vezérlők elrejtése vagy az automatikus lejátszás) nem marad meg, a videó a szokásos lejátszóval jelenik meg.” (one `editor.*` string). It shows on an HTML paste (§5.2 step 12), on a URL pasted on its own, under the insert dialog's URL field and on the plain-text route. `si`, `pp`, `feature`, `rel`, `showinfo` and the other tracking or deprecated parameters are still dropped silently.
- **Title (D135).** A missing or blank title, or exactly "YouTube video player" after trimming, becomes „Videó”. Any other title is kept as written. The insert dialog's title field starts as „Videó” and staff can edit it, the lone-URL paste rule writes „Videó”, and the paste filter (§5.2 step 11a) and the plain-text route apply the same rule. On load the node keeps whatever stored title it finds, or none, so P-fix and J hold.

`toStoredHtml` writes every element's attributes in the order of §3.2, so the stored order never depends on how TipTap merges attributes.

**Where rows 8-10 live** (`admin/src/rich-text/`). The nodes are `extensions/site-image.ts`, `extensions/youtube-embed.ts` and `extensions/padlet-embed.ts`; the readers of their input are `youtube-input.ts` (the one YouTube reader above) and `padlet-input.ts`; `media-src.ts` holds the server's `img[src]` and `iframe[src]` rules, read from `policy.json`, so no node loads or writes an address the server refuses. The image's stored `width` is its display width rounded to a whole pixel and its `height` follows from that and the ratio, so the shape loads back unchanged. The insert dialogs are `dialogs/YoutubeEmbedDialog.tsx` and `dialogs/PadletEmbedDialog.tsx`, and the image's view, with the alt dialog, `views/SiteImageView.tsx`; the toolbar that opens them is `SiteRichTextInput`'s (§4.5). The insert commands and the YouTube paste rule act only where `isMediaPlace` (`extensions/embed-frame.ts`) allows: between top-level blocks, or in a top-level paragraph, which the media node splits. In a list item, quote, table cell or heading ProseMirror would fit the node in by cutting the list, quote or table in two, so there the commands return `false`, `editor.can()` disables the toolbar buttons (§4.2), and a pasted YouTube link stays text with a notice. Media that arrive there in a pasted or dropped slice, embed code as text included, go after the enclosing top-level block instead (§5.3). The readers refuse a policy whose embed path prefix is not `/embed/`, the one the nodes write. The Padlet dialog takes a board's embed address, `https://padlet.com/embed/<key>`, which §3.6 stores, and no other Padlet link until the capture of §16 item 2 shows which links Padlet writes.

### 4.4 Not used, and what is paid

| Package | Licence | Used? |
|---|---|---|
| The `@tiptap/*` 3.35.2 packages of §4.1 | MIT | yes |
| `@tiptap/extension-youtube`, `-image`, `-highlight`, `-font-family`, `-typography`, `-code-block-lowlight`, `-file-handler`; Code; LineHeight | MIT | no. Own nodes replace YouTube, Image and FileHandler. A `span` `background-color` mark replaces Highlight. Typography's quote rules are English-style, while Hungarian uses „…”. |
| `@tiptap-pro/extension-paste-handler` (Word, Excel and Google paste) | **paid**: Tiptap Team plan and up, from a private registry (read 2026-10-24, research: editor design §7.2) | no |
| Tiptap Conversion (DOCX import and export) | **paid**: Start plan and up, in beta | no (DOCX import is a non-goal) |
| `@intevation/tiptap-extension-office-paste` 0.1.2 | MIT. Word lists only, no Excel, unmaintained since 2025-09. | no; reference only |
| CKEditor 5 `paste-from-office` 49.0.0 | GPL-2.0-or-later or commercial; version 49 marks it premium | no |
| TinyMCE PowerPaste | commercial | no |
| react-admin Enterprise `ra-history`, `ra-audit-log` | commercial | no ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)) |

**Nothing in this design depends on a paid package.**

### 4.5 The admin input: `SiteRichTextInput`

The kit's `rich-text-input` block is forked at shadcn-admin-kit@c1503dd into `admin/src/components/site-rich-text/`. It is registry source code, so copy-and-own is the intended way to extend it. The fork keeps its MIT notice and gets a `THIRD_PARTY.md` row ([ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) §4). It keeps the toolbar shell, the link bubble and the dialogs, and changes the following.

- **Loading.** The kit's `useMinimalTiptapEditor` is replaced. The kit's value-sync effect reloads with `preserveWhitespace: "full"` whenever `getHTML()` differs from the value, which is true for every legacy body. It turns source indentation into empty paragraphs (post 532: 12 to 24 `<p>`). The fork loads through `loadDocument(editor, html)`, which is `setContent` with default whitespace handling inside a chain that carries `preventAutolink`, `addToHistory: false`, so the first undo after loading does not empty the editor, and `preventClearDocument`, so TipTap's core keymap does not turn a body without text into one plain paragraph when the old selection covered the whole old document (a lone rule), which would make the load depend on what the editor showed before. It compares against `lastEmitted`, the last `toStoredHtml` output.
- **Updates.** `onUpdate` calls `field.onChange(toStoredHtml(editor.state.doc, { policy: CONTENT_V1_POLICY, document: editor.view.dom.ownerDocument }))`, throttled to about 150 ms. Bodies reach about 150 KB. `toStoredHtml` creates nothing in that document: it renders into an inert document made from it once (§6 step 1), so a save never fetches the body's images.
- **Validators**, through `useInput`'s `validate`, with Hungarian messages:
  - `requireImageAlt`: every `SiteImage` has an `alt` that is not empty after trimming;
  - `noPendingUploads`;
  - `noLegacyLoss`, the load-time loss guard: if the inventory of the stored body is not contained in the inventory of its canonical form, apart from the documented one-time normalisations, a banner names what would be lost and the save is blocked. This catches rows that were never imported or that were written through the API.
- **Toolbar** (Hungarian):
  - H2, H3, H4; bold, italic, underline, strike, sub and superscript;
  - text colour and highlight from a palette of literal hex values; font size presets 0.85, 1, 1.25, 1.5 and 2 em (15c);
  - align left, centre, right and justify (in a cell, the cell is aligned); bullet and numbered lists with type and start; quote, rule, link;
  - image (upload or media library), video (a YouTube URL or YouTube's embed code, with a title field that starts as „Videó”, §4.3 row 9), Padlet (a URL);
  - table: insert, add or remove a row or column, merge and split, header cell, cell fill, border presets (all, none, outer; `1px solid #000000`), vertical alignment, wrap toggle;
  - clear formatting.
- **Image button before the first save.** A post or page that has never been saved has no id and no upload folder. The image button's upload tab and file drops are disabled until the first save, with the hint „Képfeltöltés az első mentés után lehetséges.” ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §5). The media-library picker works at once.
- **Surface width.** The editing surface has a fixed `width: 960px`, frontend2's post box (15a), inside its own horizontally scrolling container. Line breaks and table widths therefore match frontend2's box at any window width. The kit's sidebar is 16 rem and the content column has `px-4`, which leaves at most 992 px at a 1280 px window. A „Teljes szélesség” toggle collapses the sidebar (`useSidebar().setOpen(false)`). The editor starts with the sidebar collapsed when the window is narrower than the surface, the sidebar and the padding together. That automatic collapse is undone when the editor unmounts, because `setOpen` also writes the kit's `sidebar_state` cookie.

**As built** (`admin/src/components/site-rich-text/`, the post form's „Tartalom” tab, parity POS-C02). How the code reads this section where it leaves room:

- **The fork.** It is made from shadcn-admin-kit v2.0.0 (commit `11983abe`), the kit version that the admin installs; its `src/components/rich-text-input/` is the same, byte for byte, at `c1503dd`. `LOCAL_CHANGES.md` there lists every forked file and its changes, and `THIRD_PARTY.md` has its row. The kit's extensions, bubble menus, image dialogs and styles are not copied: the site schema and backend3's dialogs replace them.
- **No link bubble.** Unlike the opening paragraph of this section, the fork does not keep the kit's link bubble (`link-bubble-menu.tsx`, the menu over a selected link with its address, edit and remove). The link form of the toolbar's link button takes its place: it edits and removes the link at the cursor, and checks every address with the server's `a[href]` rule, so a bubble would be a second form for the same link. The bubble would also make `@tiptap/extension-bubble-menu`, which `@tiptap/react` installs only as an optional dependency, a direct dependency under the pins of §4.1.
- **The value.** The form holds `undefined` while the document is the stored body's canonical form and the document's `toStoredHtml` once it differs, so a post saved without a change of its body sends no `content`, and the stored bytes stay as they were (§6, P-fix). The body stays optional on a save, as the content write service built it (research: DECISIONS R65 (D292), "until the editor unit decides otherwise"): this editor needs nothing else. An edit back to that form sends `undefined` again, also after the version moved: the version of a save of the other fields keeps the body that the form read, and a newer reading of the same stored body keeps the form that the editor worked out for it. In place of `lastEmitted` the editor compares with `lastSeen`, the last body that it loaded or sent, so neither the form's echo of an edit nor the server's answer to a save reloads the document under the cursor. The stored body after a save is the body that the editor sent, or the stored body that the drift canary names (§7.7), which the editor loads in its place, so after a save the form holds no change and the next save sends no body. A blur sends a waiting change at once.
- **Where the body comes from.** The post form reads the stored body from `GET /api/admin/posts/{id}/content` (`serve_content`, §8.2) when the edit page opens and for each newer version of the record that it shows, and the body editor loads that answer. The version of a save that the open form made itself is not read back when the form knows the body that the save stored: the sent body, the `content` of the drift canary (§7.7), or, for a save that sent none, the body that the form read for the version that the save was based on, which no other save changed or the server would have refused the save (ADR 0064). A read of the saved version would serve those same bytes, which verify, and would still be under way after the save. The form reads the saved version when it does not know that body: after a save over another one's version („Mentés így is”) that sent no body, which kept the other save's body, after a canary whose `content` cannot be read, and after a save that sent no body while the body of its basis was not read (its read still under way, or failed). A page keeps only its last save's body, and only for the form that made the save, which takes it at once: an edit page that opens reads the body, also at a version that this page saved (`admin/src/resources/posts/saved-bodies.ts`). While a body is read the editor is read only, and a read that failed says so with „Újra”, while the post's other fields stay savable. A save sends `content` with the other fields through the post's `PUT` only when the form holds a body. A new post has no editor: the server's create takes no body (research: DECISIONS R65 (D292)), so the „Tartalom” tab says that the body is written once the post is saved. The first-save hint of the list above therefore applies only where an editor is shown before the first save; a post has none. While the body is being read, or after its read failed, a save that would send a body (a version loaded meanwhile, §12.4) is refused at the field until the body is read or the load is undone (`editor.unread.blocked`): the version's copy goes through the editor's canonicalisation and guards like any other.
- **A refused body** (§8.2, ADR 0108 §5). Above an empty editor the input warns that the server refused the stored body, with its reason, and holds back a save that would store a new body over it until the editor ticks that it replaces the stored one (`editor.refused.*`; research: DECISIONS R69 (D325)). Each reading of the body asks again: a tick holds only until the body is read again, for a newer version or for a saved one whose body the form does not know (above), and the editor of another post, or of the same post opened again, starts without one. A save of the other fields keeps the stored body, and so the tick. The warning promises no copy of the refused body: the history serves it as `""` too (§12.4), so it sends the editor to the site's operator.
- **Validators.** `noLegacyLoss`, the refused body's question, the empty copy's question (§12.4, "As built") and the refusal while the body is read hold back only a save that sends a body: a post whose stored body would lose something keeps every other field savable while its body is unchanged. `requireImageAlt` and `noPendingUploads` come with the alt-text blocker and the uploads. The loss banner names each element, attribute and style property in HTML's own spelling (`<span>`, `span[style]`, `span[style] font-family`), the server's names of them: they are markup, not words to translate under ADR 0021 §1, and the banner sends the editor to the site's operator, who reads them. A body that the server refuses on a save (`422` on `content`, ADR 0094) shows the first finding's message under the editor and keeps the typed body; a save refused while another tab is open opens „Tartalom” and focuses the editor.
- **Toolbar.** Every button's name is its Hungarian label (`editor.toolbar.*`), which its tooltip shows, and every button is closed where its command cannot run and while the input is read only (a published post that a writer opens). Sub- and superscript each take the other away, so the one applied last wins (§4.3 row 3). The colour, highlight, size, list marker and cell fill menus offer only the values of `toolbar-values.ts`, each checked against the policy. A `tel:+…` link is set only through the link form, which checks every address with the server's `a[href]` rule. The image button is offered only to an account that may list the media library (`manage media`) and picks a file from it, measured and inserted without alt text; a file that the image rule refuses is offered as a link instead; the upload tab, file drops and the first-save hint come with the uploads. The video button opens the YouTube dialog with the title „Videó” (§4.3 row 9). The media buttons are closed where a media node cannot go. A new table has three rows of three cells and a header row, as the E1 golden file `command-table-insert` stores it.
- **The hint of an empty editor** is TipTap's stock `Placeholder` (§4.3 row 14), `editor.placeholder`, shown only while the editor may be changed; it is added beside `siteExtensions`, which is also the headless editor of `J`.
- **Not yet built:** the 960 px surface, „Teljes szélesség” and the surface's styling come with the editor's styling slice, and the preview with its own.

## 5. Paste pipeline

### 5.1 Hooks and order

1. `handleDOMEvents.paste` stores the clipboard's `types` and the number of files, and returns `false`, so ProseMirror continues. It never reads `text/rtf`.
2. ProseMirror reads `text/html` and calls `transformPastedHTML`, which runs `normalizePastedHtml(html, { policy, parser })`, with an inert `DOMParser` as `parser`.
3. prosemirror-view 1.42.7's `readHTML` runs its own `<style>` inliner. It finds nothing, because step 2 has removed every `<style>`. The schema's parse rules build the slice.
4. `handlePaste` applies the file and placement rules of §5.3 and shows the notices.

**A paste with no `text/html`** takes ProseMirror's text path instead of steps 2 and 3: `transformPastedHTML` does not run (prosemirror-view@1.42.7:src/clipboard.ts, `parseFromClipboard`). On that path a `clipboardTextParser` hook calls YoutubeEmbed's reader (§4.3 row 9, [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D128). The reader parses the trimmed text in an inert `DOMParser` document. When the text is exactly one `<iframe …></iframe>` element whose `src` is on a host and path that §3.6 allows (for YouTube, `http` too, D136), the schema's parse rules build the slice as for an HTML paste (rule 60), with the title rule and the dropped-options notice of §4.3 row 9. Where `isMediaPlace` refuses media (a list item, quote, table cell or heading), and over a selection that ends there, step 4 places the embed after the enclosing top-level block (§5.3). Otherwise the hook declines, and ProseMirror pastes the text as paragraphs, as before. That includes an iframe from a host or path outside §3.6, and Padlet's snippet, which is wrapped in a `div` (§4.3 row 10). ProseMirror calls the hook only on its text path, so an HTML paste still takes rule 60. The hook also declines when ProseMirror flags a plain-text paste (Shift held, as in Ctrl+Shift+V), so that paste keeps the code as text. Step 4 runs after either path.

### 5.2 Steps of `normalizePastedHtml`

The filter runs on every HTML paste.

- **Source-specific rules** exist only for Windows desktop Word and Excel (15e). Every source that step 1 does not detect as Word or Excel desktop runs the same steps without the Word- and Excel-only rules (§5.5).
- **The editor's own clipboard.** For HTML that ProseMirror wrote (marked `data-pm-slice`), only steps 1, 3 and 8 to 12 (11a included) run, and steps 8 and 9 keep its sizes and colours as copied: step 8 neither rounds widths, heights and border widths to whole px nor gives a cell `white-space: normal`, and step 9 keeps `em` sizes as they are and drops neither black text nor a white or transparent highlight. That HTML holds the editor's own content-v1 values, so a copy or cut inside the editor keeps a table's exact sizes and a run's colours (the maintainer's answer of 2026-11-15, research: DECISIONS R40 (D172); §5.5). The copied HTML carries Chrome's CSSOM spelling (`rgb()`, grouped borders), which `canonicalStyle` reads back.

| # | Step | Rules |
|---|---|---|
| 1 | Detect the source | **Word desktop**: `xmlns:w="urn:schemas-microsoft-com:office:word"` or `<meta name=ProgId content=Word.Document>`. **Excel desktop**: `xmlns:x="urn:schemas-microsoft-com:office:excel"`. **The editor's own clipboard**: `data-pm-slice`. **Anything else: generic.** macOS Office writes the same dialect as Windows, so its HTML may be detected as Word or Excel desktop. That is best effort, not a supported setup. |
| 2 | Pre-clean the string | Cut everything after `</html>`. **Never slice on `<!--StartFragment-->`**: Excel desktop places it inside `<table>`. |
| 3 | Parse | `DOMParser` with `text/html` on the whole string. A `DOMParser` document runs no scripts and loads no images. Right after the parse, every `name` and `id` that would shadow a DOM property is dropped: a form answers `form.children` with its control or image of that name, and a document `document.body` with its image, form, embed, iframe or object of that name, so a later step would throw or lose text. Other names and ids stay for the selectors of step 6 (`paste/parse-pasted-html.ts`, which the fallback of §5.5 and the plain-text route of §5.1 use too). |
| 4 | Stash Office-only CSS | Copy raw `mso-list`, `mso-highlight`, `mso-spacerun` and `mso-ignore` from the **raw** `style` attribute into `data-office-*` attributes before any CSSOM access, because CSSOM drops them. |
| 5 | Lists | Word paragraphs with `mso-list:lN levelM lfoK` become nested `ul` and `ol`. The list type comes from the raw `@list lN:levelM { mso-level-number-format }` rule. The bullet glyphs `·`, `o` and `§` map to disc, circle and square, and `mso-level-start-at` becomes `start`. The `span[style*="mso-list:Ignore"]` marker is deleted. The base is Quill 2.0.3's `msWord.js` (BSD-3-Clause, §13.1), extended with nesting and continuation. **Headings are never list items**: an `h1`-`h6`, or a `p` whose Word class maps to a heading, that carries `mso-list` stays a heading after the level shift. Its marker text (for example `1.`, with non-breaking and other whitespace collapsed) is prepended to the heading text with one space. TipTap's list item content is `paragraph block*`, so `ol > li > h2` would otherwise parse into empty items, drop the numbering and turn the next list into a `ul`. |
| 6 | Inline `<style>` | Collect the rules from the **whole** document, `<body>` included. Sort by specificity, then source order. Append the element's own `style` last. Normalise through a scratch element. Then **remove every `<style>`**, which makes prosemirror-view's inliner a no-op. |
| 7 | Hidden content | Remove elements whose effective style has `display: none` or `visibility: hidden`: hidden Excel rows and columns. |
| 8 | Declarations to content-v1 | Per element, keep only the §3.3 properties. Units become px. **Paste-time rounding**: widths and heights to whole px. **Borders**: from Excel desktop, its discrete weights map to Excel's on-screen widths instead of being rounded (`.5pt` thin to `1px`, `1.0pt` medium to `2px`, `1.5pt` thick to `3px`, `2.0pt double` or `2.25pt` to `3px`), so medium and thin stay different. From other sources, widths are ×4/3, rounded to whole px, at least 1 px. **Cell `%` widths** are resolved to px against the source table's width (`<table width=N>`, or a px `width` in the table's `style`, or else 700 px, the content column) before the table width is dropped. **Wrapping**: a Word cell, and on the generic path any cell without its own `white-space`, gets `white-space: normal`, so it wraps as in the source. Only Excel desktop cells rely on their explicit value or on the sites' `nowrap`. `windowtext`, `auto` and `currentcolor` text colours become `#000000`. `background` becomes `background-color`, `border` becomes four sides. Values equal to the source's base rule (Excel's `td {}`) are dropped, **except** `vertical-align` and `white-space`, which stay on every Excel cell (6,214 `white-space` declarations **[500]**). **Excel "General" alignment**: a cell with no effective `text-align` after inlining is General. Until the captures decide the rule (§16), the fallback right-aligns a General cell only when the source is Excel desktop and the cell's text looks numeric **and contains a digit**: `^[−+-]?[\d\s.,]*\d[\d\s.,]*%?$`, extended with the captured currency and date shapes. JavaScript's `\s` matches U+00A0, so without the digit every `&nbsp;`-only cell would be right-aligned. |
| 9 | Marks, per text run | First `font[class=fontN]` becomes `span`. Then, inside each textblock (`p`, `h1`-`h6`, `li`, `td`, `th`), each text node's **effective** weight, style, decoration, vertical alignment, colour, background and size is computed from the inlined chain of ancestors up to and including the block. **An element's own tag counts as its lowest-precedence declaration**: Word writes bold as a bare `<b>`, and ProseMirror's clipboard writes a bare `<strong>`. So `b` and `strong` mean `font-weight: 700`, `i` and `em` italic, `u` and `ins` underline, `s`, `strike` and `del` line-through, `sub` and `sup` vertical alignment, and `font[color]` a colour. An explicit declaration on the same element or a nearer one overrides the tag: `<b><span style="font-weight:400">` is not bold. The block's own browser defaults (bold headings and `th`) are not counted, because the site styles those. Every inline formatting element in the block is unwrapped, and each run is re-wrapped only in the marks it actually has: weight 600 or more to `strong`, italic to `em`, underline to `u`, line-through to `s`, super and sub to `sup` and `sub`, a colour other than black to `span[color]`, a highlight or background to `span[background-color]` (`transparent` and white are dropped). Links and `br` stay where they are, and adjacent runs with identical marks are merged. **Font size** becomes `em`, clamped to 0.5-3 and dropped within ±10 % of 1 (15c). The reference is the source's base size (Excel's `td { font-size: 11pt }`, Word's `p.MsoNormal`), except inside `h1`-`h6`, where it is the heading's own source size, because the site applies its own heading scale. |
| 10 | Structure | Delete comments and `head`, `meta`, `link`, `title`, `xml`, `script`, `v:*`, `w:*` and `m:*`. Unwrap `o:p`, `font`, `center` (which becomes `text-align: center` on its child blocks) and `div` (except embed wrappers). `mso-spacerun` runs become U+00A0 for every space but the last, because ProseMirror collapses ASCII space runs. `colgroup` and `col` widths move to the first-row cells (span- and colspan-aware), then are removed. A `tr` height moves to its first cell. `thead` and `tfoot` rows move into `tbody`. A cell whose only child is one paragraph takes that paragraph's `text-align`, and the paragraph loses it. Strip `class`, `id`, `lang`, `xml:lang`, `dir`, `v:shapes`, `x:*`, `aria-*`, `role` and every other attribute outside §3.2. `align`, `valign` and `bgcolor` become styles. Word bookmarks (`a[name]` without `href`) are unwrapped. Word-for-the-web table handles are `div`s and are unwrapped like any other. |
| 11 | Pictures | §5.3 |
| 11a | Media placement | Pasted outside pictures are already gone, so at paste this step meets embed iframes and images from the editor's own clipboard. An embed or image inside `td`, `th`, `li`, `blockquote`, `h1`-`h6` or `a` moves into its own top-level paragraph **before** the enclosing top-level block, and a link around it is dropped. One inside running text **splits the textblock**: both halves keep the block's attributes (alignment), the halves are trimmed at the split, a half with no text and no `br` is dropped, and the media paragraph goes between them. Every move is listed in the report. The import's rule N5b applies the same placement to legacy images and embeds (§9). A YouTube iframe on an allowed host and path counts as an embed also when its address is `http`, which the node upgrades (D136). A YouTube iframe whose title is missing, blank or exactly "YouTube video player" after trimming gets „Videó” (D135; both [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), §4.3 row 9). |
| 12 | Return | `body.innerHTML` and the report `{ source, pictures: { removed, kept }, moved: { media[] }, dropped: { hiddenRows, fontFamilies, embedParams, … } }`. `handlePaste` adds `files: { ignored }` from the stash of §5.1. `embedParams` lists the YouTube player parameters that change playback and were dropped: `controls=0`, `end`, `autoplay=1`, `loop` and `playlist`. When it is not empty, `handlePaste` shows the notice of §4.3 row 9 (D134, ADR 0043). |

### 5.3 Pictures, and the editor's own clipboard

**Pictures from outside sources are removed** (15d, 15f). In step 11, every picture in HTML from an outside source (Word, Excel, a web page or any other generic-path source) is removed and counted, whatever its `src`:

- `img` with a `file:`, `blob:`, `data:`, `cid:`, `http(s)` or relative source;
- `picture`, an inline `svg`, `object` and `embed`;
- the `<img>` of Word's `<![if !vml]>` fallback (the VML itself is a comment or a `v:*` element, both deleted in step 10).

Further rules:

- An inline element (`a`, `span`, `strong`, …) or a paragraph whose only content was the picture goes with it, so no empty link or paragraph is left. A table cell keeps its place and is left empty.
- **List items (D185).** An item whose only content was the picture goes from a bulleted list and stays, empty, in a numbered one, so that the numbers after it do not shift. Asked whether the empty item should stay when the list also has text, the maintainer answered "Remove it from bulleted lists, keep it in numbered ones" on 2026-12-08 (research: DECISIONS R41). A list that held only pictures goes as a whole, bulleted or numbered.
- Nothing is uploaded, fetched or read: no RTF, no `blob:` fetch and no `data:` decoding. Neither the `src` nor the `alt` of a removed picture is kept, so Word's file paths and alt texts, which can contain user names, never reach storage.
- `handlePaste` never inserts `clipboardData.files`. A paste whose only content is files (a screenshot, for example) is consumed with nothing inserted. Otherwise the HTML or text is pasted without the files.
- **The notice.** When step 11 removed at least one picture, or the paste carried files and no HTML, `notify` shows one short Hungarian notice per paste, for example „A más programból vagy weboldalról beillesztett képek kimaradtak. Képet a Kép gombbal tölthet fel, vagy választhat a médiatárból.” Excel's "picture of the range", which arrives in `files` next to its HTML, is ignored without a notice.

**Images from the editor itself are kept** (15f). When step 1 detected the editor's own clipboard, step 11 keeps an `img` whose `src` passes the §3.6 image rule, with its `alt`, `width`, `height` and `style`. It parses as a `SiteImage`. An image in that HTML whose `src` fails the rule is removed and counted like an outside picture. So:

- copy and paste duplicates an image, and cut and paste moves it, inside a document or between documents (the file stays where it was uploaded);
- a page that forges `data-pm-slice` gains nothing: an image it keeps must already be a `/storage/uploads/` image, which is the same as inserting it from the media library;
- when the slice is pasted into a cell, list item, quote or heading, `handlePaste` places the slice's top-level images and embeds after the enclosing top-level block, never through ProseMirror's fitting, which could split the table. The editor then says so with one short Hungarian notice, because below a long table the media can be off the screen: the maintainer's answer of 2026-12-08, "Yes, show a short Hungarian notice" (research: DECISIONS R41, D186).

**As built** (`paste/pictures.ts`, `extensions/office-paste.ts`, `extensions/media-after-block.ts`). How the code reads this section where it leaves room:

- **Step 11 runs between steps 7 and 10.** A picture the source hid is not counted, and `svg`, `object`, `embed` and VML are counted before step 10 removes them. Live VML (`v:imagedata` outside a comment) counts as a picture. An `img` in a `noscript`, or in the fallback content of a `video`, `audio` or `canvas`, does not: the source page did not show it.
- **What goes with a picture.** A paragraph, heading, quote, list, table caption or block container goes when nothing but whitespace, U+00A0 and `br` is left in it, and so does an item of a bulleted list. `menu`, `dir` and an item outside every list count as bulleted, because they are pasted so. An inline element is unwrapped rather than removed, so a space or line break beside the picture still parts the words around it. Where such a block alone parted the text before it from the text after it, the two stay apart: as paragraphs in a container, cell, list item or quote, and with a `br` in a heading or an inline element (`paste/block-break.ts`; step 10 does the same for a container that holds nothing). An item of a numbered list that shows anything else keeps its place, like a cell. So does an item with a list of its own that has text, and an item that the source left empty, unless nothing else is left in its list or in the block around it. Step 11a still leaves an item, empty, whose media it moves out, in either kind of list, as the import does (§9).
- **A paste with nothing left to insert**, because it held only files or removed pictures, is consumed and leaves the selection as it was. ProseMirror would replace the selected text with nothing. After a removed picture, that includes a paste of which only empty paragraphs, list items or cells are left (a web page's gallery in a table). A range of empty Excel cells, whose picture comes as a file, is pasted.
- **Files and HTML.** "No HTML" means that the clipboard's `types` lack `text/html`. A plain-text paste of an Excel range (Shift held) is therefore silent too. Files beside HTML that holds nothing to paste get the notice.
- **Media pasted into a cell, list item, quote or heading** go after the top-level block in which the replaced selection ends, in their order, and the rest of the slice is pasted in place, through prosemirror-tables' own handler for cells. It is one transaction, so one undo takes it back. TipTap's paste rules do not run on it, because they would also rewrite the text between the cell and the end of the table. The same holds for a slice dropped from outside the editor, and for a drag inside it that carries text too (§5.4). The move is listed in the report, with the tag of the place (`td`, `li`, …), and the notice `editor.paste.media_below` is shown once per paste or drop: „A kép vagy beágyazás (például videó) a táblázat, lista, idézet vagy címsor alá került, mert azon belül nem állhat.” Media that step 11a takes out of the pasted content itself get no notice.

### 5.4 File drops, the image button and the media library

| Way in | Behaviour |
|---|---|
| Image button, "Feltöltés" tab | A chosen file of type PNG, JPEG, GIF or WebP (checked by `File.type` and its first bytes) becomes a pending `SiteImage` and is uploaded through `uploadImage` (§10.1). Any other file is refused with „Csak JPEG, PNG, GIF vagy WebP kép tölthető fel.” and never sent. |
| Image button, "Médiatár" tab | Inserts the root-relative `/storage/uploads/…` URL of the chosen file as a `SiteImage`, with no new upload ([ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §5). Files whose extension fails the §3.6 image rule (for example `.jfif`) cannot be inserted as images. The picker says why, and offers to insert a link instead. |
| A file dropped from disk | Uploaded through the image button's path (15f). Every file of the four types becomes a pending `SiteImage` at the drop position, or after the enclosing top-level block when that position is inside a cell, list item, quote or heading. Any other file is refused with the Hungarian message. A drop that carries files is always consumed, so the browser never navigates to a dropped file. |
| A drag inside the editor | A drag that started in this editor (ProseMirror's own drag state) is left to ProseMirror, which moves the content, or copies it while the copy key is held. The exception is a selection of text and media dropped into a cell, list item, quote or heading: it follows the rule of a paste (§5.3), so the text goes there and the media after the enclosing top-level block, with the notice. |
| A dropped selection from Word, a web page or another editor tab | A drop that carries `text/html` goes through `transformPastedHTML` like a paste. Outside pictures are removed and the notice is shown. Images from the editor's own clipboard format are kept (§5.3). |

`ImageUploads` and `OfficePaste` classify a drop in this order: a drag from this editor, then a drop with `text/html`, then a drop with files. An image dragged from a web page usually carries both HTML and a file, so it takes the HTML path and is refused like any outside picture.

Pending uploads block the save (`noPendingUploads`). A failed upload leaves a red, removable placeholder with the server's message.

**As built** (`extensions/image-uploads.ts`). `ImageUploads` classifies a drop on the DOM event, before ProseMirror's `handleDrop`, which prosemirror-view does not call for a drop it finds no position for; such a drop would reach the browser. A read-only editor refuses dragged files at `dragenter` and `dragover`, which ProseMirror cancels only in an editor that can be edited; without that the browser would open the file. `ImageUploads` hands the files and the place for their images to `siteExtensions`' `uploadFiles` option, the image button's upload path (§4.3 row 13). The place is the one of the table above, or the document's end for a drop that the editor has no position for. That path (the type check, the pending images and `uploadImage`) comes with the image upload of §10.1. Until then the option's default refuses every dropped file with `editor.image.upload_failed`.

**Drags inside the editor** (`extensions/media-after-block.ts`). ProseMirror fits a dragged selection of text and an image into a table cell by cutting the table in two. Asked whether such drags should follow the same rule as a paste, with the image placed below the table, the maintainer answered "Yes, same rule as a paste" on 2026-12-08 (research: DECISIONS R41, D187). As built:

- The text is moved or copied and the media placed in one transaction, so one undo takes the drag back.
- A drag of media alone stays ProseMirror's: it puts them before or after the block, where its drop cursor shows, and cuts nothing. No notice is shown.
- A moved selection of text and media that is dropped on itself changes nothing. The rule would otherwise take the media out of it, and ProseMirror throws on such a drop when the selection starts in a table cell.
- A move whose selection ends in the block of the drop joins the rest of that block to the block in which the selection starts, so the place of the drop can change:
  - to a top-level paragraph: the drop is ProseMirror's, because media may split a paragraph. A table, list or quote in whose first cell, item or paragraph the selection ended can end up as two;
  - from a top-level paragraph to a table cell: the drag follows the rule, because ProseMirror's own drop throws there, or loses the media and the text after them;
  - from a top-level paragraph to a heading, list item or quote: the drop is ProseMirror's. It puts the media after that block, which ends there, and cuts nothing.
- The text is fitted in as a paste fits it. A selection that starts in a list item or quote can therefore still divide the list or quote it is dropped into; the text does that, not the media.

### 5.5 The generic path and the fallback

- Every source that step 1 does not detect as Word desktop, Excel desktop or the editor's own clipboard takes the generic path: Microsoft 365 web, Safari, LibreOffice, Google Docs and Sheets, and web pages. It runs every step without the Word- and Excel-only rules. macOS Office HTML may be detected as Word or Excel desktop (step 1) and then runs those rules, best effort, with no fidelity promise (15e). Its output is sanitised content-v1, and the filter never throws on it. The "degrade safely" suite checks that (§13.5). v1 promises no fidelity for these sources (§15.1).
- **Last line of defence.** `transformPastedHTML` wraps `normalizePastedHtml` in `try`/`catch`. On an unexpected exception it returns the parsed input's text content, escaped, as plain paragraphs: no tags, attributes or styles, so trivially content-v1. It logs the error with the detected source. `handlePaste` then shows „A beillesztett tartalom formázását nem sikerült feldolgozni, ezért csak a szövege került be.” No clipboard content can break the paste or the editor.

**As built for the generic path** (`admin/src/rich-text/paste/`, `extensions/office-paste.ts`). The filter's first slice builds the generic path and the source detection; Word and Excel desktop HTML run the same steps until their own rules land. How it reads this section where the table above leaves room, with the maintainer's answer cited where one settles a reading:

- **Order.** Step 1 reads the parsed document: the root element's `xmlns:w` and `xmlns:x`, a `<meta name=ProgId>` and an element with `data-pm-slice`. So it runs after steps 2 and 3, and a URN in the text or in an attribute value never selects the Office rules (`paste-source.ts`).
- **Step 6** sorts the rules by specificity, then by source order, with the element's own `style` last, and writes them into the element's `style`; the element's CSSOM is the scratch element. Rules of `@page`, `@media` and other at-rules, and selectors that name a pseudo-element, are skipped. So is a whole `<style>` that the source page did not apply on screen: one whose `media` is not empty, `all` or `screen` (`print`, or a condition such as `screen and (max-width: 600px)` that the clipboard cannot evaluate), and one inside a `<noscript>`, which the source page showed as text but the inert parser reads as markup. Step 7 therefore never removes content that was visible (`inline-styles.ts`).
- **Step 8** reads, from the CSSOM, only the cascaded values of the properties the element may store, so the forty-odd computed properties of Word for the web never reach the 32-declaration limit of §7.3 (`paste-declarations.ts`). The editor's own clipboard goes through `canonicalStyle` as written and is neither rounded nor given `white-space: normal`, so an internal copy keeps its stored values (`128.25px`) and §13.5's round-trip test holds. That is the exception of §5.2's own-clipboard bullet for steps 8 and 9, and the maintainer's answer of 2026-11-15: asked whether the paste-time rounding of step 8 and the colour drops of step 9 should run on the editor's own clipboard, as §5.2 read, the maintainer answered "Confirm as built: keep the editor's own clipboard as copied" (research: DECISIONS R40 (D172)). The answer's consequence: "Copy and cut inside the editor keep a table's exact sizes and a run's colours, so §13.5's table round trip also holds for imported tables with `0.7px` borders or `37.8px` heights." It also names the cost: "A clipboard from another ProseMirror editor, or a forged marker, also keeps black text, white highlights and fractional sizes, all valid content-v1."
- **Step 9, until the Word runs slice.** Marks are read element by element, not per text run: a formatting element's tag counts as its lowest-precedence declaration and its own `font-weight`, `font-style`, `text-decoration-line` and `vertical-align` override it, so Google Docs' `docs-internal-guid` wrapper is not bold; a colour, highlight and `em` size go onto a `span`, without black text and without a white or transparent highlight. Font sizes in other units are dropped until the base-size rule lands. The editor's own clipboard keeps its marks and spans as written, black text and white highlights included (`inline-marks.ts`), under the same answer of 2026-11-15, "Confirm as built: keep the editor's own clipboard as copied" (research: DECISIONS R40 (D172)).
- **Step 10.** Block containers outside content-v1 (`div`, `section`, `dl`, `pre`, …) are unwrapped and each run of inline content in them becomes a paragraph, so separate `div` lines stay separate paragraphs, and a container that holds nothing still parts the text on its two sides (`block-break.ts`); a `caption` becomes a paragraph before its table; `h5` and `h6` become `h4`, as the import maps them (data-migration.md N5), and `menu` and `dir` become `ul` (the filter's own mapping); an `ol`'s `list-style-type` becomes its `type`. Every `iframe` is rewritten to the node's canonical address (YouTube on `www.youtube-nocookie.com`, D136; the dropped playback options go into the report), and any other `iframe` is removed and counted. An `img` that step 11 kept is written with the address the server stores. The editor's own clipboard keeps ProseMirror's `data-pm-slice`, which tells prosemirror-view how far the slice is open; no parse rule reads it, so it is never stored. The filter keeps only its open depths and wrapper count, with an empty context, and drops a malformed marker: prosemirror-view builds the context's nodes from their JSON attributes outside the parse rules, any web page can write the attribute, and a context that does not match its slice made the paste throw in prosemirror-transform's fitting (`paste-source.ts`, `keptSliceMarker`; `paste-structure.ts`). That reading of step 10, which strips every other attribute outside §3.2, is the maintainer's answer of 2026-11-15: asked whether the filter should keep the marker's open depths with an empty context, strip the marker as step 10 reads, or keep its context too, the maintainer answered "Keep the open depths, drop the context (as built)" (research: DECISIONS R40 (D173)). The answer's consequence names the cost: "Text copied from inside one list item or quote and pasted into an empty paragraph, or at the start of one, lands as plain text instead of bringing its list item or quote back."
- **Step 12, the report.** `normalizePastedHtml` returns `{ html, source, report }`: the source sits beside the report, not inside it. `report.dropped` holds `hiddenRows`, `hiddenCells` (the cells of hidden columns), `hiddenOther`, `fontFamilies` (the distinct `font-family` values the pasted elements carried, in document order), `frames` (the iframes removed), `youtubeRefusals` (why the YouTube iframes among them were refused: `video_id`, `list_type`) and `embedParams`; `report.moved.media` lists step 11a's moves, and `report.pictures` counts the pictures `removed` and `kept` (`paste-context.ts`). The report of the whole paste, with `files.ignored` and the media that `handlePaste` placed (§5.3), is in the extension's storage, `editor.storage.officePaste.report`.
- **Notices.** `handlePaste` shows the fallback's notice alone, or the picture notice of §5.3, the dropped-options notice and then the message of each kind of refused YouTube address (`editor.youtube.video_id`, `editor.youtube.list_type`), as the plain-text route and the lone-URL paste rule show them (§4.3 row 9). The notice about media placed after the block (`editor.paste.media_below`, §5.3) comes last. An iframe from another host is removed without a notice.
- **The plain-text route outside a place for media.** Embed code pasted or dropped as text where `isMediaPlace` refuses media (a list item, quote, table cell or heading), or pasted over a selection that ends there, becomes an embed after the enclosing top-level block (§5.3). A lone YouTube link pasted there stays text with `editor.youtube.not_top_level` (§4.3, "Where rows 8-10 live"). That difference is the maintainer's answer of 2026-11-15: asked whether a YouTube link pasted into a list item, quote, table cell or heading should stay text with a notice, or have its video placed after or before the enclosing top-level block, the maintainer answered "Keep the link as text, with the notice (as built)" (research: DECISIONS R38 (D167)). The answer's consequence names it: once `handlePaste` has §5.3's placement, "a link and YouTube's embed code pasted at the same place behave differently: the code becomes a video after the block, and the link stays text with the notice."
- **Cost.** Pass 3 of step 10 rewrites an element by moving its children, and a moved child moves its whole subtree, so `n` elements nested `d` deep cost about `n × d` node visits (jsdom, under `npm test`, about `n × d²`). A `span` or mark element that already is the one wrapper it needs is rewritten in place and moves nothing. Browsers' HTML parsers cap the nesting (Chromium and WebKit at 512 levels), which bounds `d` for a real paste.
- **Not yet built:** the stash of step 4, the Word lists of step 5, the Word and Excel rules of step 8, the per-run marks and the relative font size of step 9, and `mso-spacerun`. Each paste slice adds its own.

### 5.6 What "keeping the styling" means

"Kept" is promised for Windows desktop Word and Excel pasted into Chrome, Edge or Firefox (15e). Every other source is sanitised content-v1, with no promise.

| Kept: stored, and rendered on both sites | Not kept: the site's own look applies |
|---|---|
| Cell borders per side (width, style, colour; Excel's thin, medium and thick weights), cell fill, horizontal and vertical alignment, wrap or no-wrap (Word cells keep wrapping), column widths (Word `%` widths become px against the source table width), row heights, merged cells | `font-family` (Calibri, Times New Roman, …): it renders only where Office is installed |
| Bold, italic, underline, strike, sub and superscript (also when Excel puts them on the cell), resolved **per text run**, so a plain run inside a bold red cell stays plain | Paragraph `margin`, `text-indent` and `line-height`: Word's box model breaks the sites' 700 px column centring |
| Text colour, highlight or background colour on text | Cell `padding` (Word's `0cm 5.4pt`, legacy `cellpadding`): the sites pad 5 px |
| Font size, as a relative `em` (Excel's 20 pt title row stays large) | Number formats as formats. Excel puts the *displayed* text on the clipboard, and that text is kept. |
| Bullet and numbered lists rebuilt from Word's `mso-list` paragraphs: nesting, `start`, `a`/`A`/`i`/`I` types, `circle` and `square` bullets | Patterned fills, conditional-format icons, charts, shapes, text boxes, comments, tracked changes |
| Headings (Word Heading 1-3 become `h2`-`h4`, because the post title is the page's `h1` on both sites; outline-numbered headings stay headings with their number as text) and paragraph alignment | **Hidden rows and columns**: they are dropped, because they would otherwise become visible (`display` is not allowed) |
| Links (http, https, mailto, tel, relative) | Exact Excel geometry: columns sized for Calibri 11 pt grow when the site renders 16 px Roboto with `nowrap` |
| — | **Pictures from outside sources**: removed, with the notice (§5.3). Images copied inside the editor are kept. |

## 6. Stored-HTML serialiser

`toStoredHtml(doc, { policy, document })` produces the stored string, with `policy` the `CONTENT_V1_POLICY` and `document` a DOM document such as `editor.view.dom.ownerDocument`. It never uses `editor.getHTML()`, which returns the browser's CSSOM re-serialisation (`rgb()` colours, grouped `border-width`) and differs between engines.

1. **Verbatim DOM serialiser.** `DOMSerializer.fromSchema(schema).serializeFragment(doc.content, { document: verbatimDoc })`. `verbatimDoc` creates its nodes in an inert document that `inertDocument` makes once from `document` with `implementation.createHTMLDocument("")`: an `img` of the page's own document starts fetching as soon as its `src` is set, attached or not, while a document without a browsing context loads nothing (prosemirror-view parses pasted HTML in such a document for the same reason). In `verbatimDoc`, `createElement` returns elements whose own `style` property is shadowed with `undefined`. prosemirror-model 1.25.12 then takes its `setAttribute` branch for `style` instead of assigning `dom.style.cssText` (prosemirror-model@1.25.12:src/to_dom.ts), so no CSSOM re-serialisation happens. This relies on a prosemirror-model internal. The version is pinned, and a guard test fails if `rgb(` or `border-width:` ever appears in the output, or if the installed `style` branch changes. The rendered nodes are copied at once into a plain tree of tags, attributes and text, so no later step touches a DOM object.
2. **Post-pass on the fragment:**
   1. every `style` goes through `canonicalStyle(policy, tag, value)`;
   2. a `span` without attributes is unwrapped, because a bare text-style span does not survive a reload, and two inline mark elements side by side with the same tag and the same attributes are merged, because a reload reads them as one mark;
   3. lone paragraphs are tightened as §3.7 says, including the move of a lone cell paragraph's `text-align` to the cell. A paragraph without content in front of a list item's lists is kept, as §3.7's exception says (the maintainer's answer of 2026-11-15, item D148), because `<li><ul>` would load as an item without its nested list, which moves out of it, so the next save would change the bytes;
   4. attributes are reordered per element into the §3.2 order;
   5. an empty `style` is removed;
   6. whitespace follows the rule of §3.8. It is applied to the document's textblocks before step 1, where a textblock is one node with its text runs and hard breaks; it changes only text, which steps 2.1 to 2.5 do not look at. U+0000 is dropped from the text first: every HTML parse ignores it in text, so the server and the next load would drop it anyway, while a plain-text paste can put it into the document. Dropping it here, before tightening, lets step 2.3 see a paragraph that held only U+0000 as the empty paragraph it reloads as.
3. **html5ever-dialect writer.** A string writer of about 40 lines that depends on no engine's `innerHTML`, with the escaping and quoting of §3.8. It writes each value as an HTML parse reads it back: a lone surrogate becomes U+FFFD, CR LF and a lone CR become LF, and U+0000 is left out of text and becomes U+FFFD in an attribute value, as html5ever does. Only attribute values, such as an `href` set from a dialog, still reach it with CR or U+0000.

**Fixed-point requirements:**

| Id | Property | Where it is tested |
|---|---|---|
| P-fix | `toStoredHtml(load(z)) == z` for every canonical `z`. Loading and saving a body without changes leaves the form clean and writes no revision. | L2 (§13.4) |
| P-paste | The output of `normalizePastedHtml` holds only content-v1 tags, attributes and properties, and no `<style>` | L1, L3 (§13.3, §13.5) |
| P2 | `S(e) == e` for every editor output `e`: the server is the identity on editor output | §13.6 |
| P3 | `inventory(S(e)) == inventory(e)`: the server removes nothing the editor emits | §13.6 |
| J | For every imported body `c`: `J(c) == c`, where `J` is the admin's `loadDocument` plus `toStoredHtml` run headless under Node and jsdom 30.1.3, and `J_chromium(c) == c` in Playwright Chromium | §9, §13.4 |

## 7. Server sanitiser

### 7.1 Module layout

Everything that decides what HTML is allowed is pure and lives in `src/domain/rich_text/` ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)). Only controllers, workers, tasks and initializers touch `AppContext`.

```text
src/domain/rich_text/
  mod.rs          module docs: why the module exists, the invariants (allow-list == editor output; S(S(x)) == S(x))
  policy.rs       SanitizePolicy, POLICY_VERSION, validation of the policy itself
  sanitize.rs     Sanitizer: the ammonia Builder, the fixed-point loop, SanitizedHtml
  report.rs       the removal report: counts per rule, derived from a parse identical to ammonia's (§7.2)
  attrs.rs        attribute_filter dispatch, integer and enum helpers
  url_rules.rs    same-origin relative URLs, image_src, embed_src, the /storage link rule
  css/            the per-element grammar, value parsers, canonical form, alphabet guard, and the cases of css-vectors.jsonl
  structure.rs    the structural pass (§7.5)
  attribute_count.rs  the scan of the attributes per tag, and of the <html> tags together, that runs before any parse (§7.2)
  depth.rs        the nesting-depth scan that runs before any parse (§7.2)
  depth/oracle.rs its test oracle: html5ever's tree builder, recording what it tells the tokenizer
  validate.rs     validate_content (§7.6)
  search_text.rs  html_to_search_text, the plain text that search matches (ADR 0020 §2)
  serialize.rs    HtmlWriter: writes a tree in the dialect of §3.8, searching each text once (§7.4)
  integrity.rs    ContentIntegrity: compute and verify content_mac with a key ring (§8)
  manifest.rs     policy.json and css-vectors.jsonl (§3.9)
src/tasks/rich_text_manifest.rs   writes the manifest files
```

The importer's normaliser of [data-migration.md](data-migration.md) §7 is a sibling pure module, and it calls `Sanitizer::sanitize` as its rule N7.

### 7.2 Policy and builder configuration

- `SanitizePolicy` is plain data built at boot from Loco settings and passed in explicitly. It holds:
  - the embed providers: YouTube (`www.youtube.com`, `www.youtube-nocookie.com`) and Padlet (`padlet.com`), each with its path prefix `/embed/`;
  - the image path prefix `/storage/uploads/`;
  - backend3's own hosts, for rewriting absolute image URLs;
  - `max_input_bytes`, 2 MiB by default, above the largest legacy body;
  - `max_nesting_depth`, 256 by default: the deepest element nesting accepted, because html5ever's tree builder searches its stack of open elements for most tags, so its cost grows with the depth (research: DECISIONS R11);
  - `max_output_bytes`, 8 MiB by default: the largest output of one pass, because the output can be many times the input (every link gains `target` and `rel`) (research: DECISIONS R11).
- `MAX_ATTRIBUTES_PER_TAG`, 256, is no setting: the most attributes that one start or end tag may carry, each counted as written, so a repeated name counts each time. content-v1 allows at most eight on an element (`iframe`). The maintainer set it ([ADR 0093](adr/0093-at-most-256-attributes-on-one-tag-of-a-rich-text-body.md); research: DECISIONS R41 (D181)), so `SanitizePolicy` has no key for it. All the `<html>` start tags of a body may carry no more together, because the parser gathers their attributes on one element, the fragment's root ([ADR 0093](adr/0093-at-most-256-attributes-on-one-tag-of-a-rich-text-body.md) §6; research: DECISIONS R63 (D283)).
- `SanitizePolicy::validate` fails at boot with a message that names the bad key: prefixes must start and end with `/` and contain no `//` or `..`, hosts must parse as lower-case domains, the input limit must be between 1 KiB and 16 MiB, the depth limit between 32 and 1024, and the output limit between the input limit and 64 MiB (confirmed as built, item D87 of research: DECISIONS R15). An output limit below the input limit would refuse an unchanged canonical body of the largest accepted size.
- An initializer builds the `Sanitizer` once and puts it in Loco's shared store. Handlers and tasks receive it as an argument.

The builder configuration below is a sketch against ammonia 4.2.4 (research: editor design §3.5), not compiled code. The editor PR pins each call against the 4.2.4 API documentation.

```rust
// content-v1 tags only; everything else is unwrapped or, for CLEAN_CONTENT_TAGS, removed with its content.
const TAGS: &[&str] = &[
    "p", "h1", "h2", "h3", "h4", "strong", "em", "u", "s", "sub", "sup", "br", "hr",
    "blockquote", "ul", "ol", "li", "a", "span", "img", "table", "tbody", "tr", "td", "th", "iframe",
];

let mut b = ammonia::Builder::empty();       // empty() clears only `tags`: every other field is set below
b.tags(TAGS.iter().copied().collect())
    .clean_content_tags(CLEAN_CONTENT_TAGS.iter().copied().collect())   // §3.5
    .generic_attributes(HashSet::new())
    .generic_attribute_prefixes(HashSet::new())
    .allowed_classes(HashMap::new())
    .tag_attributes(tag_attributes())        // §3.2, without the enumerated and forced attributes
    .tag_attribute_values(tag_attribute_values())
    // forced: iframe allow / allowfullscreen / referrerpolicy, a target, table and tbody style. Each is ALSO listed in
    // tag_attribute_values with its one canonical value, so a correct value is kept in place (§7.4).
    .set_tag_attribute_values(forced_attributes())
    .url_schemes(HashSet::from(["http", "https", "mailto", "tel"]))
    .url_relative(ammonia::UrlRelative::Custom(Box::new(url_rules::same_origin_relative)))
    .link_rel(Some("noopener noreferrer"))
    .strip_comments(true)
    .id_prefix(None);
// filter_style_properties is never called: CSS is validated by css::sanitize_style inside the filter.
let p = Arc::clone(&policy);
b.attribute_filter(move |element, attribute, value| attrs::filter(&p, element, attribute, value));
```

- **Enumerated attributes** (`ol[type]`, `a[target]`, the forced iframe attributes, the forced `style` of `table` and `tbody`) are listed **only** in `tag_attribute_values`. ammonia admits an attribute listed in both maps with any value. `tag_attribute_values` matches values case-insensitively and keeps them verbatim, so the filter canonicalises them.
- **`rel`** is never in `tag_attributes`, because `link_rel` asserts that it is not.
- **`Sanitizer::sanitize(input)`** first bounds the work, before anything is parsed into a tree: an input above `max_input_bytes` is refused (`content_too_large`), then one with a tag of more than `MAX_ATTRIBUTES_PER_TAG` attributes, or with `<html>` start tags that carry more together (`content_too_large` too, ADR 0093 and its §6), then one nested deeper than `max_nesting_depth` (`content_too_deep`). Then it cleans, runs the structural pass, and repeats until the output equals the input of the pass, at most three passes. A pass whose output is above `max_output_bytes` is refused (`content_too_large`). A non-converging input is refused (`content_not_normalisable`) and logged as an error, because it means a parser or serialiser mismatch. It returns `SanitizedHtml`, a newtype that only this function constructs, plus a removal report: counts per rule over every pass, which the drift canary, the import, revert and `content_normalize` use.
- **The attribute scan** (`attribute_count.rs`) runs before the depth scan, so html5ever's tokenizer never reads a tag over the bound. It is no parser: it starts a reading of a tag at every `<` or `</` followed by an ASCII letter, whatever state the tokenizer would be in there, and follows the tokenizer's rules for a tag (the name, white space and `/` between attributes, names, `=`, quoted and unquoted values), counting the attribute names. Readings that reach the same state are merged, keeping the higher count, so it keeps at most eight and its work is linear. Every tag the tokenizer emits starts at such a place, so the count is never below the attributes that the parser keeps on a tag; a proptest over tag soup checks it against html5ever's count, driven by the tree builder and by a sink that never switches the tokenizer's state, and another that it is exact for tags in the data state with distinct names. It counts too high only after a `<` and a letter in a comment, raw text, a CDATA section or a quoted value, when more than 256 words follow before a `>` outside a quoted value of its reading (R27). In the same pass it keeps one count over all the `<html>` start tags of the body together (ADR 0093 §6): a reading that leaves the tag name state as an `<html>` start tag, in any ASCII case, is marked, and each byte at which a marked reading starts an attribute adds one, so the work stays linear. End tags add nothing to it, and every written attribute counts, a name that another `<html>` tag had included, so the count is never below the attributes that the root element receives; a proptest over tag soup with several `<html>` tags checks it against html5ever's root. It is too high also for an `<html>` tag in SVG or MathML content or inside a `template`, which gives the root nothing (R27). The refusal names the most attributes counted on one tag, or on the `<html>` tags together, and, for the log, the line of the attribute that went over.
- **The depth scan** (`depth.rs`) is one pass of html5ever's tokenizer, with a model of the stack of open elements whose own work is linear. The tokenizer reads raw text after `<style>`, and a CDATA section rather than a comment after `<![CDATA[`, only when the tree builder tells it to, so the model gives it the tree builder's answers: a scan that answered differently would read markup as text and count too little. In HTML content a start tag pushes its name unless the element is void, raw-text elements switch the tokenizer's state (except in a `template` whose content starts with `col`, where the tree builder ignores them), `/>` is ignored, and an end tag pops only the element on top of the stack (`</template>` closes the nearest `template` with everything in it, as the tree builder does whatever the scope), so an implied or misnested end tag never lowers the count, which errs on the high side (an unclosed `<p>` per paragraph counts once each). In SVG and MathML the model follows html5ever's rules for foreign content: a namespace and an integration-point kind per entry, the HTML breakout tags, `/>` closing a foreign element, an end tag closing through to the nearest foreign element of its name, and CDATA only in foreign content. Where the tree builder's answer depends on state the model does not keep (an end tag that the foreign rules hand to the HTML rules, HTML content inside an integration point, `mglyph` and `malignmark`, and an `annotation-xml` with an HTML `encoding`, which ammonia's tree treats as an integration point and scraper's does not), the scan stops modelling and counts every later `<` followed by an ASCII letter as an element that stays open. Every start tag begins that way, so that count is never too low; it can refuse a body with SVG or MathML of such a shape that is not deep, if more tags follow than the limit allows. Both cases where the count can be too high, implied end tags (more unclosed `<p>` or `<li>` than `max_nesting_depth` count as that many levels) and this simpler count, are refused with `content_too_deep`; there is no separate code. The refusal names the line of the start tag that went too deep, or, after the switch to the simpler count, the line where the scan switched. The maintainer confirmed this as built (item D87, research: DECISIONS R15). content-v1 has no `svg` or `math`, and the editor and the paste filter close every element they write. The import never hands the sanitiser legacy HTML as it stands: its normaliser parses each legacy body first (rule N0 of [data-migration.md](data-migration.md) §7.1) and gives rule N7 markup serialised from that tree, which closes every element, so implied end tags cannot count too high there. A legacy body can still be refused for its real depth, or for the simpler count after legacy SVG or MathML of such a shape, and the import's dry run reports any `content_too_deep` refusal before anything is stored (§14, R26). Implied end tags count too high only in raw input that skips the editor and the normaliser: a hand-made admin API request, or a row that reached the database outside the write path (§14, R19). The tree can be deeper than the count only by the elements the parser inserts without a tag of their own (`tbody` and `tr` around a bare cell, re-opened formatting elements): a proptest over tag soup, heavy on SVG, MathML, tables and CDATA, checks that it stays within twice the count plus two, and another checks every answer the model gives the tokenizer against html5ever's tree builder, for both trees. For markup that closes every element, as the editor, the paste filter and the importer's normaliser write it, the count is the tree's depth.
- **The removal report** is derived, because ammonia reports nothing about what it removes and its allow-list step runs before any callback. `report.rs` parses the input as ammonia does (html5ever 0.40.1, a fragment in a `div` context, into scraper 0.29's tree through a sink that, like ammonia's own tree, treats an `annotation-xml` with an HTML `encoding` as an integration point; scraper's sink alone does not, and would let HTML inside such an element break out of the `math` that ammonia removes) and walks it with the same tables and rules, in ammonia's order. Proptests compare its counts with ammonia's real output. When a pass's ammonia output equals its input byte for byte, nothing was removed, so that part of the report is empty and the second parse is skipped. The structural pass records its own removals while it runs (§7.5).

### 7.3 Attribute filter and the CSS grammar

| Element, attribute | Filter |
|---|---|
| `table`, `tbody`, `style` | forced to the locked declarations of §3.3, like the iframe attributes (§7.4), so that every table carries them; the attribute filter only sees attributes that exist |
| any other, `style` | `css::sanitize_style(element, value)`: canonical string or `None` |
| `a`, `href` | returned unchanged (scheme and same-origin rules: §3.6), except own-host `/storage` links to the forbidden extensions, which are dropped |
| `a`, `target` | `_blank` |
| `a`, `rel` | passed through: `link_rel` pushes it |
| `img`, `src` | `url_rules::image_src`: own hosts rewritten to root-relative; anything outside §3.6 is `None` |
| `iframe`, `src` | `url_rules::embed_src` |
| `img`, `width` and `height` | integers from 1 to 5000 |
| `iframe`, `width` | an integer from 1 to 4000, or `100%` |
| `iframe`, `height` | an integer from 1 to 4000 |
| `td`, `th`, `colspan` and `rowspan` | 2-1000 and 2-65534; `1` becomes `None` |
| `ol`, `start` | a non-negative integer of at most 4 digits; `1` becomes `None` |
| `ol`, `type` | trimmed; `1` becomes `None` |
| `p`, `data-youtube-video` and `data-padlet-embed` | `""` |
| anything else that passed the allow-list (`alt`, `title`, forced values) | unchanged |

`css::sanitize_style` parses with the cssparser 0.38 tokenizer that ammonia already depends on:

- **Recovery** is per declaration: on an error it skips to after the next top-level `;`.
- **Names.** Property names are matched case-insensitively against the element's list in §3.3.
- **Values** are read component by component. Functions other than `rgb()` and `rgba()`, blocks, strings, `url()`, bad tokens, at-keywords, commas outside `rgb()` and delimiters other than `/` are rejected. A comment rejects the declaration it is in: no writer emits one, and a browser reads it as a token break. A trailing `!important` is stripped. A value has at most 8 components. Keywords match regardless of ASCII case.
- **Colours.** `rgb()` and `rgba()` take the comma syntax (three numbers or three percentages) or the space syntax with an optional `/ alpha`. A channel outside 0-255 or 0-100 %, or an alpha outside 0-1 or 0-100 %, rejects the declaration instead of being clamped. The range is checked on the number as read, and each channel and the alpha are then rounded to a whole byte, half away from zero: a number as it is, a percentage as `p × 255 / 100`, an alpha as `a × 255`, each computed in double precision in that order (`rgba(0, 0, 0, 0.7)` becomes `#000000b3`).
- **Limits.** At most 32 declarations are read. The last valid occurrence wins; a later invalid one leaves it in force, as in a browser. A default (`list-style-type: disc`) is accepted and left out. Values are re-emitted in canonical form (§3.1). The alphabet guard runs last.
- **Numbers** are read from their source text as a double, not from cssparser's `f32`, so the TypeScript side parses the same digits with `Number()`. Outside `rgb()` and `rgba()` they are rounded to 2 decimals as `round(x × 100)`, half away from zero (`Math.round` for the non-negative values allowed), before any bound is checked, and formatted without trailing zeros or a trailing dot (`20.00` becomes `20`, `0.67` stays).
- **The canonical writer** (`css/canonical.rs`) turns the declarations the grammar accepted into the string of §3.1. The TypeScript `canonicalStyle` follows the same readings:
  - Every accepted declaration, in source order, sets the longhands it names; a rejected one sets nothing. On a cell the border properties set a width, a style and a colour for each side: `border` all twelve, `border-<side>` the three of its side, and `border-width`, `border-style` and `border-color` one of each side, with CSS's one-to-four value rule (top, right, bottom, left). `border` and `border-<side>` set each part they leave out to its CSS initial value: the width of `medium` (3 px), the style `none` and the colour `currentcolor`. This also replaces an earlier width, so `border: 1px solid red; border-top: dashed` gives `border-top: 3px dashed currentcolor`. A part that no declaration sets keeps what the `border: 0` reset of both sites and the editor gives it (§3.2, §11.2): width 0, style `none`, colour `currentcolor`. A stored style is rendered against that reset, so `border-style: solid` alone, which draws no border there, gives four `0px solid currentcolor` sides; CSS's initial width would add a 3 px border that the input never drew. A `background` sets `background-color`.
  - Once any border declaration is accepted, all four sides are written, and a side that no declaration gave a style is `none`. A side whose style is `none` is written `none`, and one whose style is `hidden` is written `hidden`, both without width or colour, because neither draws a border; every other side is written as its full triple. So `border: 1px` gives four `none` sides, and `border-top: solid` gives `border-top: 3px solid currentcolor` beside three `none` sides.
  - `box-sizing: content-box` is written on a cell exactly when the result has a `width` or a `height`. One in the input without a size is dropped and not counted as rejected, because it changes nothing.
  - Declarations are sorted by property name in code-unit order, which is what JavaScript's default `sort()` uses.
  - The alphabet guard runs on the written string. A string outside it is dropped and recorded as `style_outside_alphabet`, which the write path logs as an error. The grammar never writes one, and a proptest checks that.

### 7.4 ammonia mechanics that the byte-exact output depends on

These were read in ammonia@4.2.4:src/lib.rs (research: editor design §3.5), and neither ammonia@4.2.5:src/lib.rs nor ammonia@4.2.6:src/lib.rs changed any of them. 4.2.6, by its release notes, brings two URL fixes and a performance fix. It checks the URLs in `srcset` and in the `cite` of `blockquote`, `q`, `ins` and `del`, and URLs nested in CSS functions in its own style filter. content-v1 admits none of those attributes (§3.2), and ammonia checks an attribute's URL only after its allow-list admitted the attribute; the sanitiser never calls that style filter (§7.2). So neither fix reaches content-v1, and the move to 4.2.6 changed no output. The performance fix is for quadratic parsing time on tables with many foster-parented children: 4.2.6 keeps a node's children as links between siblings instead of a list (ammonia@4.2.6:src/rcdom.rs); the last item below says why the sanitiser's own writer still sees the same tree.

- **The allow-list check keeps attribute order.** It uses `attrs.retain(…)`.
- **`set_tag_attribute_values` overwrites a value in place** when the attribute is still present. Otherwise it **appends** it, iterating a `std::collections::HashMap` with a per-instance random seed. If a forced attribute were not also admitted by the allow-list, `retain` would drop it, and it would be re-appended in an order that differs between server processes. The fix has two parts:
  - each forced attribute is admitted in `tag_attribute_values` with its one canonical value, so a correct value stays in place;
  - the structural pass writes every element's attributes in the §3.2 order (§7.5), so an appended attribute lands in the same place in every process.
- **`link_rel` pushes `rel` after `retain` has removed the existing one.** The canonical order puts `rel` last, so editor output stays byte-identical.
- **`attribute_filter` drops with `swap_remove`**, which reorders. The structural pass's canonical order makes that harmless.
- **The `UrlRelative::Custom` same-origin check runs after `attribute_filter`**, and only on relative filter output. P0 therefore re-checks every URL rule on the output (§3.6).
- **`frameborder`** is not stored (§3.2).
- **The sanitiser writes ammonia's document itself.** `Document::to_string` uses html5ever 0.40.1's serializer, which at every `&`, U+00A0 and other character whose UTF-8 form starts with the byte C2 searches the rest of the text or attribute value for the next `<` or `>` (in an attribute also `"`), so its cost is the length of the value times the number of such characters. `serialize.rs` writes the same bytes and searches each value once; the structural pass (§7.5) and the import's N8 use it too. It implements html5ever's public `Serializer` trait, and ammonia's tree reaches it through `Document::to_dom_node`, which ammonia compiles only under the compiler flag `--cfg ammonia_unstable`. `.cargo/config.toml` sets that flag for every build; without it the crate does not compile. The method is outside ammonia's stability promise, which the exact version pin covers. Since 4.2.6 the tree keeps each node's children as links between siblings; `SerializableHandle`, through which the writer receives the tree, still walks them in document order, so the writer sees the same tree as before. Three alternatives were rejected: a newer release (the newest html5ever, 0.40.1, keeps the search, and ammonia 4.2.6's own `to_string` still writes with it), splitting long text nodes before ammonia writes them (it needs the same flag and leaves the attribute values), and a limit on such characters (it would refuse content). Measured in a release build under a 2 CPU limit, on a slow and busy machine, a text or attribute value with as many such characters as `max_input_bytes` and `max_output_bytes` allow takes about 5 seconds, nearly all of it parsing.

### 7.5 The structural pass

ammonia's `attribute_filter` sees one element, attribute and value at a time, never the ancestors, and ammonia keeps an element whose URL attribute it dropped. `structure.rs` therefore runs a tree-level pass inside the same fixed-point loop. It works on a fresh html5ever 0.40.1 parse of ammonia's output, as a fragment in a `div` context like ammonia's own, and serialises with `serialize.rs` (§7.4), so the dialect does not change.

| Rule | Why | Changes editor output? |
|---|---|---|
| Remove every child node of an `iframe` | html5ever writes iframe text raw, and ammonia keeps text children. That text is inert to an HTML5 parser, but it is live markup for an XML or feed consumer, a regex rewriter or another sanitiser, and DOMPurify on frontend2 deletes the whole embed because of it. An admin write that carried such children gets `422 iframe_content`. | no: embeds are atoms |
| Remove an `img` that has no `src` | ammonia keeps the element when it drops the `src`. Angular's image rewrite calls `new URL()` on every image's `src` and needs a valid one (website_frontend@f74c765:…/page-renderer.component.ts). This matters for the read fallback (§8) and for the import. | no: the editor never emits an `img` without `src`. An admin write that loses an `img` here is refused with `422 image_src_rejected`, taken from the removal report (§7.6). |
| Remove an `iframe` that has no `src`, together with its child nodes | ammonia keeps the element when the filter refuses its address (§3.6), and an embed that loads nothing shows as an empty box. It goes whole, as an `img` without `src` does (research: DECISIONS R69 (D326), below). A marker paragraph around it stays, empty. | no: the editor never emits an `iframe` without `src`. An admin write that loses an `iframe` here is refused with `422 embed_rejected`, taken from the removal report (§7.6), and with `422 iframe_content` first when it had child nodes. |
| Drop `font-size` from a `span` that has an ancestor `span` with `font-size` | Otherwise the per-element `em` bound would compound: ten nested `3em` spans are about 59,049 em. | no: one text-style mark per run, and nested spans are merged on parse |
| Give an `img` without a `style` its locked declarations, `display: block; height: auto; margin: 0 auto; max-width: 100%` | §3.3 makes them always present, but ammonia calls `attribute_filter` only for attributes that exist, so an `img` without `style` never reaches the CSS grammar. `table` and `tbody` need no such rule: their whole style is locked, so it is forced (§7.3). Unlike the nested-link rule below, this rule needs no amending ADR, because it decides no new output: ADR 0013 §1 has the server sanitiser enforce content-v1, whose Image shape carries these declarations, §3.3 makes them always present, and the grammar already adds them to an `img` whose `style` lacks them, an empty `style` included. The rule gives an `img` with no `style` that same output. | no: the editor always writes them (§3.7) |
| Unwrap a `sub` or `sup` inside another `sub` or `sup` | Each level is smaller again. | no: Subscript and Superscript exclude each other (§4.3) |
| Unwrap an `a` inside another `a`, unless a table cell lies between them | A link inside a link never parses back as written: at the inner `<a>` the parser runs the adoption agency algorithm, which closes the open link and moves content, except across a `td` or `th`, where its list of formatting elements starts again. A parse builds the nesting in two ways. Foster parenting does, when a link stands in a table inside another link. The adoption agency's limit does too: it stops after eight rounds and moves one block per round, so with eight or more blocks between the two links a copy of the outer link stays open around the inner one, even in markup that closes every element. Left in place, every later parse moves content, eight levels at a time: a link around eight or more nested blocks changed again in each parse, and one around 24 was refused with `content_not_normalisable`. Unwrapping the inner link removes the cause, and its text then links to the outer address. [ADR 0037](adr/0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) adds this rule to ADR 0013 §5 (research: DECISIONS R21, item D112). | no: links are marks on text, so the editor never nests them |
| Write every element's attributes in the §3.2 order | Makes the output byte-identical across processes whatever ammonia appended (§7.4). | no: the editor already writes this order |
| **Assert**: no `table` has a `p` ancestor; every element is a content-v1 tag; no raw-text element other than a childless `iframe` | These pin the invariants the live sink chain relies on. On Angular that chain is a quirks-mode, scripting-disabled `DOMParser` in `processCustomTags`, then `innerHTML` into a no-quirks document, and domino 2.1.6 for server-side rendering. html5ever in no-quirks mode always closes a `p` before a `table`, and no output contains `noscript`. | never, by construction. A violation is a bug: a write fails with `500` and an error log; a read serves an empty body and raises the alert metric, never a body that breaks an invariant. |

The pass records what it removes in the removal report, once per element: `iframe_content_removed` for an `iframe` whose children it removed, `image_without_src_removed` for a removed `img` (an `img` whose `src` the filter dropped is also counted as `image_src_rejected`), `iframe_without_src_removed` for a removed `iframe` (one whose `src` the filter dropped is also counted as `embed_src_rejected`, and one that had child nodes as `iframe_content_removed`), `nested_sub_sup_unwrapped`, `nested_link_unwrapped`, and `nested_font_size_removed` for a `span` whose `font-size` it dropped (a `style` left empty is removed). Giving an `img` its locked declarations removes nothing and is not recorded, like the forced `table` and `tbody` styles that ammonia adds. Writing attributes in canonical order is not recorded either: the order ammonia leaves depends on its hash seeds, and the report must be the same in every process. The assertions also cover every attribute, which must be one that §3.2 lists for its element.

Because the pass parses ammonia's output afresh, most inputs that re-parse differently (text left in a `table` by an unwrapped `caption`, a heading left inside a heading by an unwrapped `div`, an `li` that a `table` fosters inside another `li`) reach their final shape in the first pass, and the second pass only confirms it. Three things can leave a tree that the second pass's first parse changes once more, always by closing an element: the pass's own unwrapping (in `<sub><h2><sub><h2>x`, unwrapping the inner `sub` makes the two headings parent and child, which the next parse closes); the adoption agency in the pass's parse, when ammonia's parse left a link inside another link with a heading between them, by fostering it out of a table or because eight or more blocks stood between them (the inner heading moves into the outer one); and foster parenting in the pass's parse, of what an unwrapped `caption` left in a table (a heading in the caption of a table inside a heading). The third pass confirms these. Nothing changes after that: the pass unwraps every link left inside a link, and a parse of what remains only closes elements, which builds a tree that parses back into itself. That argument is a sketch over the parser rules that content-v1's elements reach, written out in `structure.rs`; proptests check it over tag soup and over nesting of up to 240 levels, and the loop still refuses an input that keeps changing. So every input settles within the three passes with one parse to spare (the second pass's second parse never changes anything), and the structural pass applied to its own output settles after two applications. The permanent fixtures of these cases are in `tests/fixtures/regressions/` (§13.6, P1).

**Editorial note (the refused iframe).** The row "Remove an `iframe` that has no `src`" and the counts of `iframe_without_src_removed` follow the maintainer's answer of 2026-12-20 under [ADR 0001](adr/0001-record-architecture-decisions.md) §5 and §6 (research: DECISIONS R69 (D326)). The register asked: "When the sanitiser refuses an iframe's address (anything other than the allowed YouTube and padlet embeds), it removes the address but keeps an empty iframe with the standard embed attributes, which shows as an empty box. It removes an image without an address entirely. Should it remove a refused iframe entirely too?" The maintainer answered "Remove it entirely", the recommended option, whose consequence reads: "A refused iframe leaves nothing behind, like an image without an address. A small policy unit with a new policy version." Until then the pass kept such an `iframe`, empty and with the forced embed attributes, and `embed_rejected` was read from the sanitised output. The removal is a policy change, so it came with `POLICY_VERSION` `"content-v3"` and its migration note (§3).

### 7.6 Validation and errors

`validate_content(original, &clean, &report, &policy)` uses scraper 0.29, which shares html5ever 0.40 and cssparser 0.38 with ammonia. It checks admin writes. It takes the sanitiser's removal report (§7.2), because the sanitised output alone cannot show every case: the structural pass removes an `img` without `src`, an `iframe` without `src` and the children of an `iframe` (§7.5). `image_src_rejected`, `embed_rejected` and `iframe_content` come from the report's per-rule counts, `content_too_large` from the length of the input or of a pass's output, or from the attribute scan, `content_too_deep` from the depth scan and `content_not_normalisable` from the fixed-point loop. `image_alt_missing` is checked on the **sanitised** output. Until `"content-v3"`, `embed_rejected` was checked there too, on an `iframe` left without `src`; the pass now removes that `iframe` (research: DECISIONS R69 (D326), §7.5). The original input is read only to explain a rejection. Admin writes answer `422` with the error envelope of [ADR 0021](adr/0021-hungarian-only-admin-ui.md) §4 on the field `content`, whose `error`, `description` and `params` are the first finding's (`params` holds its `index` and its `detail` values), and one more member, `problems`, the list of every finding as `{code, index, detail}` (`ContentErrorEnvelope` in `src/dtos/admin/content.rs`; [ADR 0094](adr/0094-refused-rich-text-bodies-the-envelope-with-every-finding.md); research: DECISIONS R23 (D117)). A reader that knows only the envelope shows the first finding; the editor shows each entry of `problems` next to the editor, in Hungarian.

- **One finding per image.** `image_src_rejected` counts the images that the structural pass removed (`image_without_src_removed`), whether the filter dropped the `src` or there was none. An `img` whose `src` the filter dropped is also counted as `image_src_rejected` in the report; that count is not added, so each image is refused once.
- **One finding per embed.** `embed_rejected` counts the embeds that the structural pass removed (`iframe_without_src_removed`) in the same way: an `iframe` whose `src` the filter dropped is also counted as `embed_src_rejected`, and that count is not added either.
- **`index`** is the 1-based position of the image among the body's images, or of the embed among its embeds, in document order, as the editor shows them. It is `null` for the three whole-body codes. To find it, `validate_content` parses the original input as ammonia does and walks it as the removal report does, skipping what ammonia removes with its content, and decides each source with the report's own function. It uses that walk only where it agrees with the authority for the finding: the removed images, the removed embeds and the emptied embeds must match the report's counts, and the kept images (`src` and `alt`) and the kept embeds (`src`) must be the output's, in any order (the parser can move an image, for example out of an unwrapped `caption`). They always agree by construction, and a proptest over tag soup checks it; where they do not, the finding keeps its code without an index rather than point at the wrong image. A body with no finding is not parsed again.
- **`detail`** holds the values that explain the finding and fill its message: `src` for `image_alt_missing` (as stored), `image_src_rejected` and `embed_rejected` (as submitted, cut after 100 characters); nothing for `iframe_content`; `limit`, `actual` and `measured` for `content_too_large`; `limit` and `line` for `content_too_deep`; and `passes` for `content_not_normalisable`. `measured` is `input` when the submitted body is over `max_input_bytes`, `output` when a pass wrote more than `max_output_bytes`, and `attributes` when a tag, or the `<html>` start tags of the body together (ADR 0093 §6), have more than `MAX_ATTRIBUTES_PER_TAG` attributes: one code covers the three limits (research: DECISIONS R11, R41 (D181)), and a body under the input limit can still expand past the output one, so the message names the measured number beside its limit rather than a limit alone. The admin shows `limit` and `actual` as sizes ([ADR 0021](adr/0021-hungarian-only-admin-ui.md) §5), and as plain numbers, counts of attributes, for `attributes` (ADR 0093). The DTO is `ContentError` in `src/dtos/admin/content.rs`; the seven codes are in `ErrorCode`, with their messages under `errors.<code>` in `hu.ts`. The image and embed messages need `index`; the editor shows a finding whose `index` is `null` without a position.
- **At most 100 findings** (`MAX_FINDINGS`), the first ones in the order above (images, then embeds, each in document order). A body within the input limit can hold hundreds of thousands of images (`<img>` is five bytes), and a `422` that listed every one would be many times larger than the request. The editor blocks every finding before it saves, so only a request that skipped the editor reaches the cap.
- **Alt text is trimmed as the editor trims it**: an `alt` is blank when it holds only the code points that ECMAScript's `String.prototype.trim` removes, which differ from Rust's white space by U+0085 and U+FEFF. The editor and the server therefore never disagree about a blank alt.

| Code | When | Message (indicative) |
|---|---|---|
| `image_alt_missing` | an `img` with no `alt`, or with an empty one after trimming | „A(z) 3. képnek nincs alternatív szövege.” |
| `image_src_rejected` | an `img` whose `src` the sanitiser dropped (`data:`, `blob:`, `file:`, a foreign host, outside `/storage/uploads/`) | „A(z) 2. kép forrása nem engedélyezett. Képet a Kép gombbal töltsön fel.” |
| `embed_rejected` | an iframe from a host or path outside §3.6 | „Csak YouTube- és Padlet-beágyazás engedélyezett.” |
| `iframe_content` | an iframe with child nodes in the input | „A beágyazás nem tartalmazhat szöveget.” |
| `content_too_large` | input above `max_input_bytes`, a tag of the input, or its `<html>` start tags together, with more than `MAX_ATTRIBUTES_PER_TAG` attributes, as the attribute scan counts them (§7.2, ADR 0093), or the output of a pass above `max_output_bytes` | names the size, or the count of attributes, and the limit it passed |
| `content_too_deep` | elements nested deeper than `max_nesting_depth`, as the depth scan counts them; the count can be too high for implied end tags and for SVG or MathML of an unusual shape (§7.2) (research: DECISIONS R11, R15) | names the limit and the line |
| `content_not_normalisable` | no fixed point within three passes | asks the user to report it; the server logs an error |

The JSON route limit of 4 MiB applies first ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §5). The importer and `content_normalize` never call `validate_content`. They record the same findings in their reports, and the importer's save-time exemptions apply ([data-migration.md](data-migration.md) §4.3).

### 7.7 The write path

```mermaid
sequenceDiagram
  autonumber
  participant E as Editor (admin)
  participant B as backend3 handler
  participant S as Sanitizer (pure)
  participant P as PostgreSQL
  E->>B: PUT /api/admin/posts/{id} with content = toStoredHtml(doc)
  B->>B: permission check (ADR 0007), DTO validation
  B->>S: sanitize(content), on the blocking pool under a permit
  S-->>B: SanitizedHtml + removal report
  B->>B: validate_content: 422 envelope with every {code, index, detail} in problems on failure
  B->>P: one transaction: content, content_policy, content_mac, content_text, revision, activity entry
  B-->>E: 200 with the stored record, plus normalized {content, rules, removals} if S(x) != x
```

- **One service writes bodies.** The content write service, `src/models/content.rs`, takes `SanitizedHtml`, never `String` (`StoredContent`). It writes `content`, `content_policy` (the current `POLICY_VERSION`, `'content-v3'`), `content_mac` (§8.1) and, for posts, `content_text` ([ADR 0020](adr/0020-search-and-hungarian-ordering.md)) in one statement, the record's save. The revision, which holds the body, and the activity entry of [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), which names `content` among the changed fields, go in the same transaction; the history lists the body as a changed field and never shows it (§12.3). Model `before_save` hooks do not sanitise, because they cannot receive the policy explicitly. As built, a `StoredContent` carries the deployment's key ring, so the columns that it sets always hold the tag of the body for the row that the save writes (`StoredContent::post_columns`, §8.1, "As built"). Page bodies do not go through the service yet; a page's copy writes its source's body untagged until they do (ADR 0018 §2.4, `models::pages`).
- **The sanitiser's turn.** A body is sanitised and checked before the write's transaction opens, on Tokio's blocking pool, under one of `settings.rich_text.permits` permits (1 to 8; 2 in every committed configuration). A write that gets none within `settings.rich_text.wait_secs` (1 to 20; 5) is refused with `503 server_busy` and `Retry-After`, as a password hash is, and its body is never sanitised. The same section holds the policy's limits, `max_input_bytes`, `max_nesting_depth` and `max_output_bytes` (§7.2), checked at boot.
- **Optional on an edit.** `PUT /api/admin/posts/{id}` takes `content` as an optional member: left out, the save keeps the stored body and its columns; `null` or any value that is not text is `422 invalid_body`. A create takes no body. The body is checked after the other fields and before the record is read.
- **Drift canary.** If `S(x) != x` for an admin write, the response carries `normalized`, `ContentNormalized` of `src/dtos/admin/content.rs` ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)): `content`, the stored body; `rules`, the count of each removal rule that fired, `{rule, count}`, by the names of `RemovalRule`; and `removals`, what was removed, `{rule, element, attribute, count}`, at most 100 entries, element and attribute names cut after 100 characters. Without a change the member is left out. A rewrite that removed nothing (`<br/>` written as `<br>`) carries it with empty lists. The server logs a canary as a warning with its rule counts, and a style that the CSS alphabet refused (`style_outside_alphabet`) as an error. The admin replaces its form value with the stored bytes, so the form is not left dirty, and shows a non-blocking toast. backend3 counts the canary in `backend3_rich_text_normalized_total{rule}` (ADR 0013 §5; `CanaryMetrics` in `src/models/content.rs`): once for each rule that removed something, or once as `unrecorded` for a change that no rule recorded, so the values count writes, not removals. It counts when the sanitiser accepts the body, as the log line does, also when the save then fails on something else, and every series exists from the start. When the editor and the server agree, this never fires. When it fires, a P2 or P3 golden file is missing.
- **Metrics.** Besides the canary, backend3 exports `backend3_rich_text_read_resanitized_total{entity}` (§8.2) and `backend3_rich_text_sanitize_failed_total{reason}`, beside the minimum set of [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9. The three families carry the prefix `backend3_` because a new family that only backend3 has takes it (`AGENTS.md`, "Metrics"; research: DECISIONS R43 (D195)). The other two belong to the read path and came with `serve_content` (§8.2, "As built"), with the prefix; [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §6 names the first without it, as it was written before the answer.

## 8. Integrity and the read path

### 8.1 The integrity tag

`posts` and `pages` gain two columns:

| Column | Type | Content |
|---|---|---|
| `content_policy` | `text NULL` | the policy the body was sanitised under: the `POLICY_VERSION` of the write, `'content-v3'` now |
| `content_mac` | `text NULL` | `"k<key id>:" + hex(HMAC-SHA256(key, policy ‖ 0x00 ‖ entity ‖ 0x00 ‖ id ‖ 0x00 ‖ content))`. `entity` is `posts` or `pages`, `id` is the decimal row id, and `content` is the UTF-8 bytes. |

- **Who writes it.** Only the content write service sets both columns, in the same `UPDATE` as `content`. That covers admin writes, reverts, `import_mysql` and `content_normalize`. Nothing else in backend3 writes them, and nothing outside backend3 can compute the tag without the key.
- **Why it is bound.** Binding the policy, entity and id means a valid tag cannot be replayed onto another row, another entity or another policy.
- **NULL bodies.** A NULL `posts.content` keeps NULL in both columns, and the API serves `""` as before ([public-api.md](public-api.md) DEC-5a).
- **The key ring.** `ContentIntegrity::new(keys)` takes the ring as an argument and never reads the environment ([ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)). The ring is a list of `{id, key}`: the first entry is current and signs, and every entry verifies. Verification is constant-time (`Mac::verify_slice` of the `hmac` crate). The crates are `hmac` 0.13.0 and `sha2` 0.11.1 (MIT OR Apache-2.0, checked on crates.io on 2026-10-24).
- **Where the key comes from.** Production reads the key in `config/production.yaml` through `get_env` ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §11). It is a new key of the shared `backend-secrets` ExternalSecret, proposed as `backend3-content-mac-key`: at least 32 random bytes, base64-encoded. It is listed with backend3's other keys in ADR 0023 §11. Phase 1 of the cut-over window, the credential rotation, sets its production value before the import ([ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md), [cutover.md](cutover.md) §11), so the import tags every body with the production key. Staging has its own key.

**As built** (`src/domain/rich_text/integrity.rs`, `settings.content_integrity`, `models::content`). How the code reads this section where it leaves room:

- **The key id is the key's own.** A key's id is the first 8 lowercase hex digits of HMAC-SHA256(key, `"backend3 content-mac key id v1"`), so the ring is a list of keys, `MacKey`, and no operator configures or tracks an id. A rotation needs no bookkeeping: the old key keeps its id as the previous key. The ring refuses two keys with one id (the same key twice, or a collision with a chance of one in four billion), and boot reports it at the previous key.
- **The stored form is strict.** A tag is `k`, the 8 digits, `:` and 64 lowercase hex digits, 74 characters. Any other spelling is malformed and takes the fallback, as a tag that no key of the ring made does.
- **Where the tag is made.** An admin write names its row (`ContentSanitising::check_admin_write`), so the tag of an accepted body is made with its search text on the blocking thread that ran the sanitiser (`StoredContent::for_row`), not on the async executor while the save holds the row lock: it is a pass of HMAC-SHA256 over a body of up to 8 MiB. A save into any other row makes that row's own tag when it writes (`StoredContent::tag`), so the stored tag is always the one of the row written.
- **One verdict for every reader.** `integrity::verify(row, ring)` takes a `StoredBody` (the entity, the id, the body, its policy and its tag; `posts::Model::stored_body` and `pages::Model::stored_body` build one) and answers `Current`, `OlderKey` (a tag of the previous key: served verbatim, re-tagged by `content_normalize`), `NoBody` (a NULL body), or `Unverified` with its reason: `missing_tag`, `missing_policy`, `malformed_tag`, `unknown_key`, `mismatch` (a stale or copied tag, or another policy than the one the tag was made under) or `older_policy` (a tag that verifies under a policy that is not the current one). `serve_content` serves the body verbatim for the first two (`Verdict::serves_verbatim`), and `content_normalize` selects, beside the bodies off the fixed point, every row whose verdict needs a new tag (`Verdict::needs_retag`: `OlderKey` and every `Unverified`, §8.3).
- **The keys in the settings.** `settings.content_integrity.key` is the current key, `CONTENT_MAC_KEY` in production with no default. `settings.content_integrity.previous_key` is the previous key during a rotation, `CONTENT_MAC_PREVIOUS_KEY` in production, whose default, the empty string, means none. Every command refuses to start when the key is missing, not base64 or under 32 bytes, when a previous key is set and unusable or equal to the current one, and, in production, when either is the public throwaway key of the local configuration files ([ADR 0034](adr/0034-test-hashes-and-throwaway-keys-refused-in-production.md) §3), naming the key and never its value.

### 8.2 `serve_content`

Every handler that returns a body uses one function, `serve_content(row)`:

- `GET /api/v1/posts/{id}`, including the token-gated draft preview, and `GET /api/v1/pages/{slug}` ([public-api.md](public-api.md) §7.3, §7.12);
- any later public response that embeds `content`;
- the admin API's reads of a post or page for editing, so a body that backend3 did not write never reaches the editor raw either.

The rule:

| Condition | Body served |
|---|---|
| The tag verifies with a key in the ring **and** `content_policy` is the current `POLICY_VERSION` (`'content-v3'`) | the stored bytes, verbatim |
| Anything else: a stale tag (the content was changed outside the write service), a tag copied from another row, entity or policy, an unknown key id, a missing tag, an older policy | `S(content)`. The result is cached by `(sha256(content), POLICY_VERSION)` in Loco's in-memory cache ([ADR 0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md)), because `S` is pure and idempotent. `backend3_rich_text_read_resanitized_total{entity}` is incremented, and the row id is logged once per process. |
| `content` is NULL | NULL, served as `""` |

Raw bytes that backend3 did not write never reach a renderer. The fallback also removes an `img` without `src`, which keeps the Angular page renderer working, and an `iframe` without `src`, the empty box that a refused embed would leave (§7.5; research: DECISIONS R69 (D326)).

**As built** (`src/domain/rich_text/serve.rs`, `models::content_serve`, [ADR 0108](adr/0108-sanitised-copies-of-unverified-rich-text-bodies-cached-in-me.md)). How the code reads this section where it leaves room:

- **Where it is used so far.** The admin's edit read of a post, `GET /api/admin/posts/{id}/content`, answers `{"content": ...}`, `ContentResponse` of `src/dtos/admin/content.rs`, with `edit posts` (ADR 0007): the record answer holds no body, so the editor loads it from this route. A NULL body answers `{"content": null}` there, as the table above has it, and the editor opens it empty; the public routes serve `""` in its place ([public-api.md](public-api.md) DEC-5a). A body that the sanitiser refuses answers `""` (below) with `"refusal"`, its reason as `ContentRefusal`, beside it, so that the body editor warns and asks before a save replaces it (§4.5, "As built"): asked ADR 0108 Q6, the maintainer answered "Tell the editor and warn before saving" on 2026-12-20 (research: DECISIONS R69 (D325)). Every other answer leaves the member out. A page's record answer holds no body either; the page body slice adds its read, and the public routes come with their slices, each through `ContentServing::serve_content`.
- **The fallback's turn.** `S(content)` runs as a write's does (§7.7): on Tokio's blocking pool, under one of the same `settings.rich_text.permits` permits, so reads and writes share the bound on the sanitiser's CPU. A burst of fallback reads, such as after a lost key, can therefore make an editor's save wait for a permit and answer `503` too. A read that gets no permit within `settings.rich_text.wait_secs` answers `503 server_busy` with `Retry-After`, as a write does: never the stored bytes, which did not verify, and never an empty body, which an editor could save over the real one. A verified body, a NULL one and a copy that the cache holds need no permit. ADR 0108 Q2 asks the maintainer to confirm both.
- **A refused copy.** When the sanitiser refuses the stored body (`content_too_large`, `content_too_deep`, an invariant violation) or does not settle (`content_not_normalisable`), the read serves the empty body, as §7.5 says of an invariant violation (research: DECISIONS R15 (D97)), and counts it in `backend3_rich_text_sanitize_failed_total{reason}` with those four reasons. Both read families have every series from the start, at 0, so an alert can fire on the first increase.
- **The count and the log.** Every read that falls back counts once in `backend3_rich_text_read_resanitized_total{entity}`, `posts` or `pages`, whether the copy comes from the cache or not, and also when the read then answers `503`. The first fallback of a row in a process logs a warning with the entity, the id and the verdict's reason, and a refused copy an error with the reason; never the body. The process remembers at most 16,384 rows and revisions (`ONCE_LOG_CAPACITY`, about 1.6 MB); after that it logs no further one, once with a warning that says so, and the counts go on. A restart forgets them. ADR 0108 Q4 and Q5 ask the maintainer to confirm this bound and what counts.
- **The hashing.** Checking the tag is one HMAC-SHA256 pass over the body, and a fallback's cache key one SHA-256 pass more, both on the async executor's thread: about 1.3 ms each for a body of 150 KB on a CPU without SHA instructions, about 35 ms at the admin API's 4 MiB request limit. The admin's reads are rare; the public routes, which read on every request, decide with a measurement whether a large body is hashed on a blocking thread instead (ADR 0108, follow-up work).
- **The cache.** The copy is cached by `rich_text_copy:<kind>:<POLICY_VERSION>:<hex SHA-256 of the stored body>`, where the kind is `sanitised` (`S(content)`) or `normalised` (a display copy of an `import_original` revision, §12.4), for 60 seconds, and only when its serialized value is at most 32 KiB, a refusal included. With the `Null` cache, as in `config/test.yaml`, every read makes the copy again and answers the same. A cache read that fails is logged as a warning and taken as a miss; a failed insert is logged at `debug`, because the `Null` cache refuses every insert. ADR 0108 records why and how the cache is used.

### 8.3 Re-normalisation, key rotation and restores

`content_normalize` ([data-migration.md](data-migration.md) §7.3, `mode:dry-run` by default) selects every row that matches any of:

- the body is not at the normaliser's fixed point;
- its tag does not verify with the current key;
- its `content_policy` is not the current policy.

For each selected row it computes `c' = S(normalise(content))`:

| Case | What the task writes |
|---|---|
| `c' == content` | only `content_policy` and `content_mac`, with the current key. No revision. One activity entry per run counts these rows. |
| `c' != content` | `content = c'`, the policy, the tag and `content_text`, plus a revision with reason `update` and `created_by` NULL, and an activity entry with actor kind `system` whose details hold the SHA-256 of the replaced bytes and the rule counts ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md)). The dry run shows each diff first, and the run report keeps the replaced bytes privately, like the import report. |

Every `UPDATE` is a compare-and-set on the bytes the task read, so an editor's save that happens meanwhile is never overwritten.

- **After a policy change:** bump `POLICY_VERSION` and run `content_normalize`. Until a row is re-normalised, the read fallback covers it.
- **Key rotation:** put the new key first in the ring and keep the old one second. Run `content_normalize`, which re-tags every row. Then remove the old key. As built, that is: set `CONTENT_MAC_KEY` to the new key and `CONTENT_MAC_PREVIOUS_KEY` to the old one, roll out, run `content_normalize`, then empty `CONTENT_MAC_PREVIOUS_KEY` and roll out again (§8.1, "As built").
- **Lost key:** every body takes the read fallback, which is safe and slower. Create a new key and run `content_normalize`.
- **Restoring a backup into another environment** (for example production data on staging): the tags do not verify under staging's key, so the bodies take the fallback until `content_normalize` re-tags them. No bytes change if they are at the fixed point.
- **The metric** `backend3_rich_text_read_resanitized_total` is non-zero only after an out-of-band write or one of the cases above, and `backend3_rich_text_sanitize_failed_total` only after a read met a body that the sanitiser refuses (§8.2, "As built"). backend3 exports both with the minimum metric set of [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §9. The planned hub monitoring alerts on any non-zero value, and the operator then runs `content_normalize`. [ADR 0112](adr/0112-hub-monitoring-of-the-edge-scrapes-through-its-api-server-pr.md) §4 reads this as any increase of either family, because a counter stays non-zero until the pod restarts and an alert on its value would keep firing after `content_normalize`.

**As built** (`src/tasks/content_normalize.rs`, `src/domain/content_normalize/`, `models::content_normalize`). How the code reads this section where it leaves room. Six of these readings wait for the maintainer's answer; each is marked "(reading N, awaiting the maintainer)" and listed at the end of this block, and none is settled until that answer comes:

- **The commands.** `backend3-cli task content_normalize` is the dry run, `backend3-cli task content_normalize mode:apply` the run that writes; both take `report:<directory>`, an absolute path of a new or empty directory outside `settings.media.root`. Without it, a run makes `/tmp/content_normalize/<start>-<mode>`, in the pod's `emptyDir` (ADR 0023 §8), readable by the owner only (reading 3, awaiting the maintainer). That `emptyDir` holds 64 MiB and the kubelet evicts the serving pod when it holds more, so a run in the default directory stops before its row files (the replaced bytes and the diffs) pass 32 MiB (`DEFAULT_REPORT_BUDGET`), before it writes that row, and names the argument `report`; a run with `report` has no such bound, because its operator chose the volume. Any other argument, one given twice or an empty value is refused by name before anything is read. The task runs under its task lock, and a run that finds it held prints one line and exits 0.
- **Which rows.** Every row of `posts` and `pages` with a body, live or in the trash, read in batches of at most 100 rows and 16 MiB (reading 4, awaiting the maintainer). The test of the fixed point is `c' == content` itself, so the task computes `c'` for every such row, also for one whose tag verifies: `normalise` (data-migration.md §7.1), then the sanitiser, whose output is the type that the write service stores. A row is selected when `Verdict::needs_retag` (§8.1, "As built") or `c' != content`. A NULL body is never selected and keeps NULL in its two columns. A trashed row is written as a live one, with its revision and entry, and stays in the trash: `deleted_at` and `deleted_by` are left as they are.
- **What it writes.** For `c' == content`, only `content_policy` and `content_mac`; `updated_at` and `updated_by` stay, and the run's one entry is an `update` by the system about no record, whose details count these rows per table (`{"task": "content_normalize", "retagged": {"posts": n, "pages": m}, "policy": ...}`), written after the last row and only when the count is not zero (reading 5, awaiting the maintainer: the activity log shows it without a record type, so its type filter does not find it). For `c' != content`, the body with its policy, tag and, for a post, `content_text`, `updated_at` from PostgreSQL's clock and `updated_by` NULL (reading 6, awaiting the maintainer: an admin form opened before the run then answers `409 record_changed` on its save, ADR 0064), with a revision of reason `update` by the system and its `update` entry, labelled with the title, whose details hold, beside the changed field names, `replaced_sha256`, the verdict on the replaced row's tag (`replaced_tag`), the policy, the normaliser's counts per rule (`rules`), the removals of its sanitiser that no step planned, by the sanitiser's rule (`removals`), and how many images of the new body have no alt text (`images_without_alt`) or were wider than the bound (`wide_images`). A page's revision snapshot (`PageRevision`) holds no body yet, so its revision does not show the new body, only its entry's details do, until the page body slice adds the body to the snapshot.
- **The compare-and-set.** Each write is one statement, or for a new body one transaction with its revision and entry, whose `WHERE` compares the row's `updated_at` and its bytes with what the task read. An admin save that committed after the read, or that holds the row's lock while the write waits, has changed `updated_at`, and a write outside the write service has changed the bytes, so the write finds no row: the row is reported as skipped, the save stands, and the next run looks at its body.
- **Refused bodies.** A body that the normaliser or the sanitiser refuses (`content_too_large`, `content_too_deep`, `content_not_normalisable`, an invariant violation) keeps its bytes and its tag; the run reports it with the reason, goes on with the other rows, and exits non-zero at its end (reading 1, awaiting the maintainer; ADR 0013 §5: `content_normalize` "reports it"). The sanitiser's removals that no normaliser step planned do not stop the run, as they stop the import: they are reported and counted, because the body was stored under another policy or outside the write service (reading 2, awaiting the maintainer).
- **The report.** For every body that it rewrites, or in a dry run would rewrite, a run writes the replaced bytes as `<table>-<id>.before.html` and a unified diff as `<table>-<id>.diff` before it writes the row, and `summary.json` last: the mode, the policy, the start, whether it went through every row (`complete`), the counts per table, what became of its entry for the new tags (`retag_entry`: `written`, `not_needed` or `failed`), and every selected row with its verdict, plan, outcome, the SHA-256 of both bodies, its counts, any refusal, and the findings of §7.6 that the task records instead of calling `validate_content`: the images without alt text or with a blank one (`images_without_alt`: position, `src` and `missing` or `blank`), which block the body's next admin save, and those wider than the bound (`wide_images`: position, `src` and the width in px; data-migration.md §7.2). A row that the task leaves alone is not listed: its bytes carry the current tag, which only the write service, the import and this task give, and the write service's checks or the import's report had its findings. The diff cuts each body before every tag, one line per tag, with a line feed written as `\n` and every other control character as an escape (`\r`, `\t`, `\u{1b}`), so that the diff can be read in a terminal, and compares the lines, with three lines of context; a changed middle of more than about 2,000 by 2,000 lines is shown as removed and added whole. The files are created new, mode `0600`, and synced. The lines on stdout name each selected row by its table and id, never by its title or its bytes, and count its images without alt text and its wide images, without their `src`.
- **An interrupted run** leaves every row either as it was or as the run wrote it, and the next run takes up the rest. The entry that counts the new tags is written after the last row, or after the error that stopped the run; a run killed between the two leaves the tags that it wrote without that entry. When that entry, or the summary, cannot be written either, the run's error names the error that stopped it first and then the others, and its last line says that the entry could not be written.
- **The readings that wait for the maintainer**, built as the minimal reversible choice until the answer comes:
  1. A refused body fails the run with a non-zero exit after the other rows; the alternative is to exit 0 and only report it.
  2. A removal of the sanitiser that no normaliser step planned is counted and reported, and the run goes on, unlike the import, which stops on one.
  3. The default report directory is under `/tmp`, the pod's `emptyDir`, which goes with the pod and holds 64 MiB, so the operator copies the report out after a run; the alternative is a private directory on the uploads volume outside `settings.media.root`, or making `report` required, as the import's is.
  4. Every run reads every body and computes `c'` for it, a verified one included, because the fixed-point test needs it; trashed rows are selected and rewritten like live ones.
  5. The run's entry for the new tags is one `update` by the system about no record, with the counts per table; the alternative is one entry per table about that table, as the import's entries are.
  6. A new body moves `updated_at` forward and sets `updated_by` to NULL, so an admin form opened before the run answers `409 record_changed` on its next save.

## 9. Import normalisation to content-v1

The importer's normaliser ([data-migration.md](data-migration.md) §7, [ADR 0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md)) writes content-v1 directly, in Rust. The admin's editor round trip is the check, not a step: data-migration.md N9 and V13 require that loading and saving every imported body returns it byte for byte. **The normaliser must therefore reproduce every load-time normalisation the editor makes.** The list below is the known set. The L2 corpus job (§13.4) finds any missing rule before the first `apply` rehearsal relies on it.

| data-migration step | content-v1 rule |
|---|---|
| N0 Parse | html5ever fragment parse. Character references decoded, tags lower-cased, `\r\n` normalised. |
| N1 oEmbed wrappers | YouTube becomes the canonical YouTube embed (§3.7), Padlet the canonical Padlet embed. Any other provider becomes a paragraph with a link. The wrappers' YouTube iframes have no title, so each of the 6 YouTube embeds **[500]** gets „Videó” ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D135). |
| N2 Bare YouTube iframes | The canonical YouTube embed. The video id, `start`, `list` and `title` are kept, except that a missing or blank title, or exactly "YouTube video player" after trimming, becomes „Videó” (D135). The host becomes `www.youtube-nocookie.com`. Every legacy attribute (the fixed 560-853 px `width` and `height`, `frameborder`, `allow`, `referrerpolicy`, `style`, `tabindex`, `scrolling`) is replaced by the canonical markup. Here and in N1, a video id that is not 11 characters fails §3.6, and the import reports the embed (D132); all 19 YouTube ids of the harvest **[500]** have 11. |
| N3 `<center>` | `text-align: center` on each child block, and unwrapped around embeds ([data-migration.md](data-migration.md) §7.4 gives the cases, confirmed as built: item D139, research: DECISIONS R29) |
| N4 Inline `data:` images | Extracted to files, then shaped by N5b like any other image |
| N5 Legacy presentational markup | `p[align]` becomes `text-align`. `table[align]` is dropped: both sites centre every content-v1 table. `span.marker` becomes `<span style="background-color: #ffff00">`. `big` is unwrapped. `ins` becomes `u`. `b` becomes `strong`, `i` becomes `em`, and `strike` and `del` become `s`. `h5` and `h6` become `h4`. An `h2` with `font-style: italic` becomes `<h2><em>`. `span[dir]` is unwrapped and `p[lang]` is stripped. |
| N5b content-v1 layout | **Images:** every image becomes the canonical image paragraph (§3.7). Its `width` is kept, also above 700 px (15b). A legacy `height: Npx` becomes `height: auto`, with `width` and `height` attributes from the stored ratio. A float or `img.left`/`img.right` is removed, so the image is centred. An image inside a heading, a link, inline formatting, a cell, a list item or a quote moves into its own paragraph **before** the enclosing top-level block, which is also where Angular shows it today. A link around it is dropped and reported. An image inside running text splits the paragraph as §5.2 step 11a says. [data-migration.md](data-migration.md) §7.4 gives how the import reads these image rules (`src/domain/normalise/image_layout.rs`). **Embeds:** the canonical markup of §3.7. An embed inside a cell, list item, quote, heading or link moves into its own top-level paragraph before the enclosing block, as §5.2 step 11a says. **Tables:** the canonical table: no table width, `border-collapse: collapse; max-width: fit-content` on `table`, `display: table-row-group` on `tbody`, `thead` rows moved into `tbody`, ragged rows padded with empty cells to the full column count, and `box-sizing: content-box` on sized cells. Cell layout is kept (15c). **Tightening:** lone paragraphs in cells, list items and quotes, as §3.7 says. **Structure:** empty links are dropped. Top-level inline content left by unwrapping is wrapped in a `p`, as the editor would on load. A `caption` becomes a paragraph before its table. Marks get the structure the editor gives them on load ([data-migration.md](data-migration.md) §7.1 N5b (4), item D147, research: DECISIONS R31): a mark inside the same mark is unwrapped, and a span inside a span becomes one span, the inner span's value winning where both set the same property (§4.3 row 4, `mergeNestedSpanStyles`); marks nest in the editor's order, outermost first `a`, `span`, `strong`, `em`, `s`, `u`, then `sub` or `sup`, and an outer mark is split where that order needs it; equal marks side by side are joined; empty marks are dropped. These mark rules run after the image and embed moves, which can leave a mark empty, and each change counts as a rule hit. **Whitespace:** the §3.8 rule. |
| N6 Dead-host links | `https://backend.verseghy-gimnazium.net/storage/` and its `http` form become `/storage/` |
| N7 Sanitise | `Sanitizer::sanitize`. It drops the table attributes that content-v1 does not keep: `border` (both sites already suppress its grid, so no visible line is lost), `cellspacing` and `cellpadding` (cells fall back to the sites' 5 px). Style values are re-spelled canonically (§3.1): about 11,500 `black` become `#000000`, `medium` and other style-less border sides become `none`, `cm` and `pt` become px, and invalid values such as `100%px` are dropped. These are planned N7 changes, counted per rule. |
| N8 Serialise | the §3.8 dialect |
| N9 Fixed point | `normalise(out) == out`, `S(out) == out`, `J(out) == out` under Node and jsdom, and `J_chromium(out) == out` in CI (§6) |
| Tag | The importer writes `content_policy` and `content_mac` (§8.1) for every body in the same insert. |

Expected one-time changes on the live site, accepted by 15b **[500]**: 114 tables stop stretching to 1000 px, 82 tables lose their table width, 7 floated images are centred, 19 legacy YouTube players become the responsive player of at most 640 px, about 11 images move out of headings, inline formatting or links, and 8 `thead` sections become ordinary rows. One ragged table gains 3 empty cells. Empty links are dropped in 3 bodies. The dry run re-takes every count on the real dump ([data-migration.md](data-migration.md) §13).

**Images without alt.** Imported images without `alt` (9 **[500]**) or with an empty `alt` (14) keep that state. The editor loads them without changing any bytes, shows the red badge, and blocks the next save until each has an alt text. The import report lists them for the content owners.

## 10. Uploads and /storage

### 10.1 The editor image upload

The editor's image upload is a media upload under [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §6 and §7. It runs through the media model (`src/models/media.rs`, [ADR 0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md)), with these editor rules.

| Rule | Value |
|---|---|
| Endpoint | One multipart file per request to an endpoint scoped to the entity being edited. Indicative paths are `POST /api/admin/posts/{id}/editor-images` and `POST /api/admin/pages/{id}/editor-images`; `POST /api/admin/posts/{id}/images` is a different route, the upload of a post's gallery (parity POS-F02). The admin API's route table (`src/controllers/admin/routes.rs`) and its ts-rs bindings are authoritative: it has no OpenAPI document ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). |
| Permission | `manage media`, plus the permission to update that post or page, `publish posts` included for a published post ([ADR 0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md)). The admin session and the `Origin` check of every admin write apply ([ADR 0006](adr/0006-admin-authentication-and-account-lifecycle.md) §3). |
| Types | JPEG, PNG, GIF and WebP only. The type is sniffed from the magic bytes, and the extension must agree with it (ADR 0015 §6). The extension must be `.jpg`, `.jpeg`, `.png`, `.gif` or `.webp` in any case, because only those pass the §3.6 image rule. The client's `Content-Type` is ignored. SVG, XML, HTML, PDF, HEIC and everything else are refused with „Csak JPEG, PNG, GIF vagy WebP kép tölthető fel.” Documents go through the media library and are linked, never embedded as images. |
| Size and pixels | The global upload limit (ADR 0015 §6) and the pixel budget, by default 50 megapixels, read from the header before any decode (research: DECISIONS 27b). Also before any decode, the CPU limits of [ADR 0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) §4 refuse a WebP, GIF or APNG animation of more than 4096 frames or of more than 256 Mi pixels summed over its frames, and a JPEG of more than 100 scans, each with its own message. An image that does not decode as its sniffed type is rejected as corrupt; the readers follow the reference decoders, so they refuse only what those refuse, with one exception: a GIF with no image, which shows no picture, is rejected as corrupt even where the `gif` crate decodes it (ADR 0033 §3). |
| Processing | ADR 0015 §7 per format, as [ADR 0033](adr/0033-image-optimisation-ssim-floor-reference-parsing-cpu-limits-a.md) amends it. JPEG: metadata strip, GPS and every EXIF field except Orientation included; then a greyscale or YCbCr image is re-encoded at quality 85 with 4:2:0 chroma, and the re-encode is kept only when it is at least 5 % smaller and reaches a luma SSIM of 0.98 against the stripped original; RGB, CMYK and YCCK images keep the stripped original. Lossy WebP: the same strip and keep rule for a still image; an animated one is stripped only. PNG: lossless recompression, keeping the colour chunks, the APNG animation chunks (`acTL`, `fcTL`, `fdAT`; a broken animation keeps its frames before the first defect, ADR 0033 §6) and the HDR chunks (`cICP`, `mDCV`, `cLLI`). GIF: metadata removed. Format, extension, dimensions and URL never change, and the image is never resized (research: DECISIONS 27). **Editor rule:** the stored bytes are always the output of the parser-based strip or of the encoder, so nothing after the image's end marker (JPEG EOI, PNG IEND, GIF trailer, the RIFF length of WebP) and no unknown chunk survives. A JPEG or GIF with appended HTML or script is stored without the appended bytes. |
| Folder | `uploads/posts/<post id>/` or `uploads/pages/<page id>/` (ADR 0015 §5). Unavailable until the first save (§4.5). |
| Name | The client's file name, normalised as ADR 0015 §6 says (NFC, no `/`, `\`, NUL, control characters, leading `.` or `..`). From the editor, a name conflict always keeps both files, with the ` (1)` suffix. Replacing a file is a media-library action. Written atomically (temporary file, then rename) and never over an existing file. |
| Response | `{ src, width, height }`. `src` is the root-relative, percent-encoded `/storage/uploads/…` path. `width` and `height` are the stored pixel size, which the client copies into the `SiteImage`. |
| Audit | One `media_upload` activity entry ([ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §5) |

The client-side checks (§5.4) are for faster feedback only. The server's check is the control.

### 10.2 `/storage` response headers

The content-v1 policy trusts `/storage/uploads/` for `img[src]` and trusts same-origin paths for `a[href]`. `/storage/**` is served on `verseghy-gimnazium.net`, on `backend.microshift.verseghy-gimnazium.net`, and on `backend3.microshift.verseghy-gimnazium.net`, which is the host of `/admin` and the cookie-authenticated admin API ([ADR 0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §2). Whatever is under `/storage` must therefore be unable to run script in any of these origins. 15g keeps the one host (research: DECISIONS 16) and makes these headers the control.

These rows extend the media contract of ADR 0015 §1. Both the nginx media server and the fallback router meet them, and the media contract suite tests them for both:

| Header | Responses | Value |
|---|---|---|
| `X-Content-Type-Options` | every response (already in the contract) | `nosniff` |
| `Content-Security-Policy` | every response, errors included, except `application/pdf` | `default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; sandbox` |
| `Content-Disposition` | `200` and `206` responses whose type is outside `image/jpeg`, `image/png`, `image/gif`, `image/webp` and `application/pdf`, except `/storage/sitemap.xml`, which backend3 writes itself | `attachment` |

- **Why PDF is exempt from `sandbox`.** A browser may refuse to show a PDF in a sandboxed document, and 183 links in content point at PDFs. P9 checks in all three engines whether `sandbox` can be added for PDF too (§16). Browsers' PDF viewers do not run document script in the serving origin. `nosniff` and the content type still apply. The Diáktoll viewer fetches its PDF through pdf.js, which a response CSP does not affect.
- **Office documents** (`.doc`, `.docx` and the others of ADR 0015 §6) are downloaded, as browsers already do.
- **The result.** Together with `sandbox`, this neutralises any file on the volume, however it got there: such a file is downloaded, or rendered in an opaque origin without scripts, never in the site's or the admin's origin.

A sketch for nginx; the deploy PR's contract tests are the authority:

```nginx
map $sent_http_content_type $storage_csp {
    ~^application/pdf  "";
    default            "default-src 'none'; img-src 'self'; style-src 'unsafe-inline'; sandbox";
}
map "$uri|$sent_http_content_type" $storage_disposition {
    ~^/storage/sitemap\.xml\|                                   "";
    ~\|(image/(jpeg|png|gif|webp)|application/pdf)(;|$)         "";
    default                                                     "attachment";
}
# inside location /storage/, next to the existing add_header lines:
add_header Content-Security-Policy $storage_csp always;     # an empty value sends no header
add_header Content-Disposition $storage_disposition;        # without "always": only 2xx and 3xx responses
```

The fallback router (ADR 0015 §4, `src/controllers/storage.rs`) sets the same headers. A `SetResponseHeaderLayer` closure sees only the response, not the request path, so the router sets the headers of every answer (`Access-Control-Allow-Origin`, `Access-Control-Expose-Headers`, `nosniff`) with `SetResponseHeaderLayer::overriding`, and the ones that depend on the answer in its handler, from the pure rules of `src/domain/storage_rules.rs`, which read the status, the content type and the requested path. A `304` sends no type, so the file's type comes from its extension, as `ServeDir` derives it for the `200`.

## 11. Editor stylesheet

### 11.1 Scope and origin

`admin/src/rich-text/vfg-content.css` styles `.vfg-content`, which is put on the ProseMirror root through `editorProps.attributes.class` and on the preview surface (§12). It is a port of **website_frontend2's content rules** (15a): `src/components/PageRenderer.module.scss`, plus the parts of `global.scss` and modern-normalize 3.0.1 that reach into content (website_frontend2@8108c88). `.content` is replaced by `.vfg-content`, and the tokens are resolved to literal values.

### 11.2 Reset, editor chrome and list types

**Reset first.** The reset is unlayered, so it beats Tailwind 4's layered preflight. It has zero specificity, so ProseMirror's own `.ProseMirror-*` rules still win. It **exempts editor chrome**:

```css
:where(.vfg-content) :where(*):not(:where(.vfg-content [data-vfg-ui], .vfg-content [data-vfg-ui] *)) {
  all: revert; box-sizing: border-box; margin: 0; padding: 0; border: 0;
}
```

- **What the reset removes.** Tailwind's preflight (`img { display: block; max-width: 100% }`, headings at `font-size: inherit`, `list-style: none`) and the kit's `typography.css` (`p { margin: 0 }`, `.text-node` spacing). Both would make the editor look *better* than the sites and hide real problems.
- **`box-sizing: border-box`** is frontend2's own global rule, so boxes such as the quote match frontend2. A sized cell overrides it with its locked `content-box` (§3.3).
- **Editor chrome is exempt.** Unlayered rules beat every Tailwind 4 layer whatever their specificity, so without the exemption the reset would also wipe the utilities of React node-view chrome. In a Chrome 156 measurement, a `bg-red-500 px-2 absolute` badge inside the surface computed a transparent background, 0 px padding and static position. Every node-view UI element therefore carries `data-vfg-ui`: upload progress, the „Alt szöveg hiányzik” badge, the alt button, the size presets, the resize handles and the table cell-selection UI. The exemption is scoped to `[data-vfg-ui]` **inside** `.vfg-content`, so marking an ancestor of the editor cannot switch the reset off for the whole surface.

**List types after the reset.** `all: revert` rolls the author origin back to the browser's stylesheet, and HTML presentational hints (`<ol type="a">` meaning `lower-alpha`) belong to the author origin. Without help the editor would show 1, 2, 3 where both sites show a, b, c. A selector on `[type]` is not portable: `type` is matched ASCII case-insensitively by selectors, so `[type="a"]` also matches `A`. The OrderedList view carries a decoration instead (§4.3 row 1c), and the stylesheet maps it:

```css
.vfg-content ol[data-vfg-list-type="lower-alpha"] { list-style-type: lower-alpha; }
.vfg-content ol[data-vfg-list-type="upper-alpha"] { list-style-type: upper-alpha; }
.vfg-content ol[data-vfg-list-type="lower-roman"] { list-style-type: lower-roman; }
.vfg-content ol[data-vfg-list-type="upper-roman"] { list-style-type: upper-roman; }
```

`ul style="list-style-type: …"` and `ol start` already survive the reset.

### 11.3 The ported rules

| Area | Rule |
|---|---|
| Text | `color: #202124`, `line-height: 1.55`, `word-break: break-word`, the font stack `-apple-system, BlinkMacSystemFont, 'Roboto', sans-serif`, base 18 px. A „telefon” toggle switches to 16 px and to the phone heading sizes. Both sites switch on the *viewport* at 992/993 px, which an editor pane cannot reproduce. |
| Paragraphs | **Every** `p`: `width: min(700px, 100%); margin: 0 auto 21px; text-wrap: pretty`. Also `li { text-wrap: pretty }`. |
| Headings | `margin: 2em auto 15px; max-width: 700px; font-weight: 700; text-wrap: balance`. `h1`-`h4` are 26, 22, 20 and 19 px (phone: 21, 17, 15, 14 px). |
| Quote | `max-width: 700px` (border-box), `padding: 20px`, `margin: 0 auto 21px`, `background: #f5f5f5`, `border-radius: 8px`, `border-left: 2px solid #525252`, `color: #525252`, `font-style: italic` |
| Sub and superscript | `font-size: 75%; line-height: 0; position: relative` (from modern-normalize) |
| Table block | `display: block; overflow-x: auto; white-space: nowrap; max-width: fit-content; background: #f5f5f5; padding: 10px; border-radius: 8px; font-size: 16px; margin: 0 auto 21px; border-collapse: collapse`. `th, td { padding: 5px; border-right: 1px solid #e5e5e5 }`, `tr { border-bottom: 1px solid #e5e5e5 }`, `:last-child` without them, `table p { margin: 0 }`. |
| Lists | `max-width: 700px; margin: 0 auto 21px; padding-left: 24px`. Nested lists get `margin-bottom: 0`. |
| Links, rules, images | `a { text-decoration: underline; color: inherit }`, `hr { max-width: 700px; height: 2px; background: #e5e5e5 }`, `img { width: 100%; border-radius: 8px }` |

frontend2's own content quirks are **reproduced on purpose** for HTML that is stored as it is. A `<p>` that stays in a cell wraps, because `text-wrap: pretty` resets the table's `nowrap`. A `<p>` in a multi-paragraph list item or quote gets 21 px below it. Legacy content then looks in the editor as it does on frontend2.

**Tight paragraphs are shown tight.** In the editor's DOM, TipTap always wraps the text of a cell, list item or quote in a `p`, but the serialiser stores the single ones without it (§3.7). A tight cell keeps the table's `nowrap` on both sites. Under frontend2's `p` rules the editor would wrap every Excel cell and add 21 px under every list item, which the stored page does not do. These rules undo the `p` rules exactly where the serialiser tightens. `:has()` ships in Chromium, Firefox and WebKit, and L3 runs the rules in all three.

```css
.vfg-content :is(td, th) > p:only-child,
.vfg-content :is(li, blockquote) > p:only-child:not([style]),
.vfg-content li > p:first-child:not([style]):not(:has(~ :not(ul, ol))) {
  width: auto; margin: 0; text-wrap: inherit;
}
```

**The box.**

- The editing surface has a fixed `width: 960px`, frontend2's post box, inside its own horizontally scrolling container (§4.5).
- It keeps `background: #fff` and `color-scheme: light`, even when the admin's dark theme is on. Neither site has a dark mode, and pasted `#000000` text would otherwise disappear.
- Angular's box is 1000 px. The difference shows only for content wider than 700 px (wide tables, images over 700 px, Padlet), and the Angular preview shows it.

**Fonts.**

- Load what frontend2 loads for content: Roboto 400 and 700, **with no italic face**, so italics are synthesised as on frontend2.
- The files are self-hosted, because the admin CSP allows fonts only from `'self'` ([ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §6).
- No other Roboto face may be declared anywhere in the admin, or the editor would stop synthesising italics.
- On Apple devices `-apple-system` resolves to the system font, as on frontend2.

### 11.4 What differs between the two sites, and how it is handled

| Area | Angular (live) | frontend2 | Handled by |
|---|---|---|---|
| Inline table `width` | ignored: stretched to the 1000 px box | honoured, with a scroll box when the content is wider | **content shape**: no table width, `max-width: fit-content` |
| `tbody` | `display: table; min-width: 100%`, so colgroup widths are ignored and `thead` misaligns | normal | **content shape**: `tbody { display: table-row-group }`, no `thead`, no colgroup |
| `td > p` | `nowrap` holds | `text-wrap: pretty` makes it wrap | **tightening** (§3.7) |
| Cells without `white-space` (Word, toolbar-aligned) | inherit `nowrap` from the table: a Word table becomes a one-line, page-wide strip | wrap when the text is in a `p` | **content shape**: Word and generic cells get `white-space: normal`, `%` widths become px (§5.2 step 8) |
| Cell box sizing | content-box: `width: 64px` gives a 75 px column | border-box: 64 px | **content shape**: locked `box-sizing: content-box` on sized cells (measured 396 against 341 px for five short columns before the fix) |
| `li > p`, `blockquote > p` | margin 0 | 21 px | tightening for single paragraphs. **Multi-paragraph** items, quotes and cells still differ. Documented; the editor shows frontend2's spacing. |
| Images | moved out of the parent; `max-width` set from the inline width, `width: 100%`, centred block | inline in the `p`, honouring the inline width | **content shape**: the lone-image paragraph with the locked declarations (§3.7); measured identical |
| Iframes | inline at the column start; a fixed width overflows on phones | the same, and DOMPurify strips `allow`, `allowfullscreen` and `referrerpolicy` | **content shape**: the `p` wrapper and the responsive style. Fullscreen on frontend2 needs a frontend2 fix (§15.2). So does YouTube playback: YouTube requires the HTTP Referer and blocks playback with error 153 without it. The stored `referrerpolicy` sends it whatever Referrer-Policy the page sends, but where DOMPurify strips the attribute, the page's own policy decides. Every public renderer that shows backend3's content must therefore keep the attribute, and frontend2's fix is required before it shows that content ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D137). |
| Links | `target` set in the browser only, not in server-side rendering | `target="_blank"`, `rel` overwritten to `noopener` | `target="_blank" rel="noopener noreferrer"` stored |
| Image host | rewritten to the media host | rewritten to the retired legacy host | stored root-relative; a frontend2 fix (§15.2) |
| Headings `h1`-`h4` (from 993 px) | 36, 27, 21.06, 18 px | 26, 22, 20, 19 px | **not fixable from content**. The editor shows frontend2's; the Angular preview shows the live site's. |
| Font stack, italics | Roboto, Roboto Light Italic for `em` | `-apple-system, BlinkMacSystemFont, Roboto`; synthesised italic | not fixable from content; the editor follows frontend2 |
| Sub and superscript, quote box | browser metrics; a 742 px content-box quote | 13.5 px with line-height 0; a 700 px quote | not fixable from content; the editor follows frontend2 |
| Content box | 1000 px | 960 px | matters only for content wider than 700 px |
| `border-*: none` sides | the site's `#e5e5e5` row and column lines **show through** (collapsed borders: `none` loses the conflict) | the same | the same on both sites, and the editor reproduces it. A fidelity limit against Excel (§14). |
| Phone width (500 px) with a table wider than the screen | the whole page scrolls sideways; a one-line Angular fix exists (§15.2) | the table scrolls inside its own box | not fixable from content. The editor's „telefon” width behaves like frontend2, and the Angular preview at 500 px shows the page scroll. |

## 12. Preview and revision view

### 12.1 The preview

An **„Előnézet”** tab renders the stored HTML through the exact pipeline of one site, with a toggle between the two (15a):

| Option | Pipeline | Default |
|---|---|---|
| frontend2 | website_frontend2's `sanitize.ts` with DOMPurify 3.4.14, plus its compiled SCSS. The image-host rewrite points at the admin's own origin, because the host frontend2 rewrites to is retired. | yes: it is the editor's own look |
| „Élő oldal (Angular)” | `processCustomTags`, copied verbatim, plus the Angular content CSS compiled from website_frontend at the commit of the promoted website_frontend REST build (ADR 0003), whose page renderer and content CSS are those of website_frontend@f74c765 (ADR 0013). This is what readers of the live site see. | no |

- Each option has an „asztali” (1280 px) and a „telefon” (500 px) width.
- The token-gated draft preview link (`/posts/preview/{id}?token=`) of the live site stays the authoritative preview for drafts.
- **A limitation of the sandbox.** Embedded players do not play in the preview: a nested frame inherits the sandbox of its parent, which forbids scripts (§12.2). The embed's box and position are shown correctly.

### 12.2 Isolation rules

These rules are shared by the preview and the revision view:

- **Sandbox tokens.** The preview iframe has `sandbox="allow-same-origin"`, because the preview measures geometry. The revision view measures nothing and uses an **empty** token list. Neither ever gets `allow-scripts`: together with `allow-same-origin`, it would let the framed document remove its own sandbox (MDN, `<iframe>`).
- **Where the pipelines run.** `processCustomTags`, and DOMPurify for the frontend2 option, run **in the parent**, on an inert `DOMParser` document: no scripts run and no images load. The result is written into the iframe's document. Its `<head>` carries `<meta http-equiv="Content-Security-Policy" content="script-src 'none'; object-src 'none'">`.
- **The admin CSP** of [ADR 0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md) §6 applies unchanged. `srcdoc` documents inherit it. Its `frame-src` already lists YouTube and Padlet, and `img-src 'self'` covers the `/storage` images on the backend3 host.
- **What is not ported.** The measurement harness of the research (a replica page that assigns `innerHTML` in its live document) is a prototype of the CSS and the pipeline only. Its injection code is not used.

### 12.3 The revision view

The history panel („Előzmények”) of [ADR 0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md) §8 follows these rules:

| Part | Rule |
|---|---|
| Rendered view | The revision endpoint returns the server's sanitised display copy of each rich-text field (ADR 0011 §4). The panel shows it in an `<iframe sandbox srcdoc=…>` with an **empty** token list: an opaque origin, no scripts, no popups. The preview's site pipeline (§12.1, frontend2 by default, with the same toggle) runs in the parent first, on a `DOMParser` document. |
| Raw bytes | Only for an `import_original` revision, which holds the legacy bytes, and only as a download: `text/plain; charset=utf-8`, `Content-Disposition: attachment`, `nosniff`. An indicative path is `GET /api/admin/<resource>/<id>/revisions/<no>/raw`, with the same permission as the history panel. |
| Diff | A word-level text diff of the two texts, plus a line diff of the pretty-printed source, rendered as React text nodes. Never an HTML diff assigned through `innerHTML`. |
| Label | An `import_original` revision is labelled „nem ellenőrzött”, because it is the only snapshot kind that has not been through the sanitiser. |

### 12.4 Revert

"Visszaállítás erre a változatra" loads the server's display copy of each rich-text field into the edit form (ADR 0011 §4):

- **The display copy** is `S(content)` for ordinary revisions, and `S(normalise(raw))` for an `import_original`, where `normalise` is the importer's normaliser.
- **Before saving**, the editor canonicalises the loaded copy. The loss guard (§4.5) and the server's removal report list what changes.
- **Saving** is an ordinary write: sanitiser, `validate_content`, tag, revision `revert`.

**As built** (`controllers::admin::history`, `models::content_serve`). The revision endpoint, `GET /api/admin/<resource>/<id>/revisions/<no>`, sends each rich-text field of `RICH_TEXT_FIELDS` as its display copy and never the stored bytes: `S(content)`, or `S(normalise(raw))` for an `import_original` revision, through `ContentServing::display_copy`, under the sanitiser's permits and with the cache of §8.2 ("As built"; `503 server_busy` when no permit is free in time). A copy that the sanitiser or the normaliser refuses is `""`, counted in `backend3_rich_text_sanitize_failed_total{reason}` and logged once per revision, as §8.2 serves such a body; `null` stays `null`. A display copy does not count as a read fallback: a revision carries no tag. The panel still shows the copy as text; the rendered view, the raw download and the diff above come with the history's rich-text view. „Visszaállítás erre a változatra” loads the copy into the post form's values like any other field (`content` is not in the post form's `keepOnRevert`), and the body editor loads it through the loss guard: the form holds the editor's canonical form of the copy at once, which the save sends with `revert_of`, and when that form would lose something of the copy, the banner of §4.5 names it and every save that sends a body is held back until the load is undone. A copy whose canonical form is the stored body's sends no `content`. A version without a body (`null`, the first version of a post, whose create stored none) loads as the empty body, which the save sends over a stored body that is not empty, and also over one that the server refused to serve (its question of §4.5 then asks): a refused body is not the empty document that the editor shows in its place. A copy of `""` cannot be told from one that the sanitiser refused, which the endpoint also sends as `""`: loaded over a stored body that holds something, it shows a warning (`editor.empty_copy.*`), and a save that would empty the body is held back until the editor ticks that it may, or types something; over a refused stored body the refused body's question asks instead. A version loaded while the stored body is being read, or after its read failed, is not saved until the editor has loaded it (§4.5, "As built"). „Betöltés visszavonása” puts the stored body back.

## 13. Test plan

### 13.1 Fixtures, copied material and their licences

The repository is AGPL-3.0-only ([ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) §4). Third-party material comes in only where its licence allows that combination. It keeps its notice, and it is indexed in `THIRD_PARTY.md` with the upstream URL, the version or commit, the SPDX identifier and whether the copy is modified. Material under GPL-2.0-only or GPL-2.0-or-later (the CKEditor test captures) may be studied but is not copied. The only copyleft material copied is website_frontend2's AGPL-3.0 code, which has this repository's licence.

**Test fixtures:**

| Source | Licence | What is allowed here |
|---|---|---|
| **Own captures**, made with a dev-only admin route „Vágólap-rögzítő”. It records the clipboard `types`, `getData('text/html')`, `getData('text/plain')`, and each file's type and size, as one JSON file. It keeps no RTF and no file bytes, because v1 reads neither and a screenshot can show personal data. | AGPL-3.0-only. The captured documents are synthetic, written for the capture by the project, never real school documents. The staff who run the recorder contribute the captures under the repository licence (inbound equals outbound, [ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) §4). | **The primary fixtures.** Before commit, scrub `file:///C:/Users/<name>` and `/Users/<name>` paths, other user names and student names. |
| **Output of a third-party service, captured by the project**: YouTube's Share > Embed code, its share links and the player menu's copies, from the research's live capture and from the recorder run of §16 item 2 | The markup is YouTube's, not the project's, so the AGPL row above cannot cover it, and no licence is claimed. One `THIRD_PARTY.md` row lists the YouTube fixtures: YouTube as the generator, the capture dates, „not under the repository licence”, and modified (each live `si` replaced). Padlet's snippet gets the same kind of row when it arrives. | **May be committed** (D25, research: DECISIONS R9), with that row in the same PR ([ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) §4; [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D138). The recorder scrubs only profile-folder names, so before commit each live `si` is replaced by hand with an invented token (public-safety rule 3). |
| Microsoft roosterjs `test/paste/e2e/*` (Excel desktop, Excel for the web, Word for the web), HEAD `fc2d5c29` | MIT | **May be copied** into `admin/test/fixtures/third_party/roosterjs/`, with its licence notice and a `THIRD_PARTY.md` row. The Excel desktop samples are fidelity fixtures. The Excel and Word for the web samples feed only the degrade-safely suite, with no snapshot of their output (15e); four of them are copied there (its README lists them). |
| Quill 2.0.3 `modules/normalizeExternalHTML/normalizers/msWord.js` | BSD-3-Clause | **May be adapted**: the Word list converter (§5.2 step 5) derives from it. The derived file keeps Quill's copyright notice and licence text, and gets a `THIRD_PARTY.md` row. |
| CKEditor 5 `paste-from-office` 49.0.0 test captures | GPL-2.0-or-later or commercial. Version 49 marks the plugin premium. | **Study only. Not copied.** GPL-2.0-or-later material can in principle be combined with AGPL-3.0 code through GPL-3.0, but that would bring GPL-licensed files into this repository and would need a maintainer decision, which has not been made. Our own captures make it unnecessary. |
| CKEditor 4.22.1 `pastefromword` test captures | GPL-2.0-or-later, LGPL-2.1-or-later or MPL-1.1-or-later, at the user's choice | **Study only. Not copied.** The licence would allow taking the files as MPL-2.0 (through "MPL 1.1 or later"), but our own Windows captures make them unnecessary, and copying them would need a `THIRD_PARTY.md` row and a maintainer decision. Later CKEditor 4 releases are commercial (LTS) and are not read at all. |
| The production corpus | school content; drafts are not public | **Never committed.** A deleted post must not live on in git history. A private CI job fetches a scrubbed snapshot. Committed fixtures are synthetic or scrubbed, and they never copy rows from a dump ([data-migration.md](data-migration.md) §12). |

**The capture file.** The recorder (`admin/src/recorder/`) writes one JSON object per paste, with these fields:

- `format` (`backend3-clipboard-capture`) and `version` (1). A fixture loader checks both before it reads the rest, and a change to the shape bumps `version`.
- `capturedAt`, the instant of the paste in UTC, and `userAgent`, which tells the browsers of §13.2 apart.
- `types`, every clipboard format in the browser's order.
- `html` and `text`: the `text/html` and `text/plain` data, or `null` when the clipboard had none.
- `files`: each file's `type` and `size`.
- `scrubbedPaths`: how many profile folder names the recorder replaced with `USER`. The review before commit still looks for the other names.

**Material copied into the admin code:**

| Material | From | Licence | Rule |
|---|---|---|---|
| The `rich-text-input` block fork | shadcn-admin-kit@c1503dd | MIT | as for the other kit files ([ADR 0012](adr/0012-delivery-review-commits-and-licensing.md) §4) |
| `processCustomTags` and the compiled Angular content CSS, for the Angular preview | website_frontend, at the commit of the promoted REST build (page renderer and content CSS as at website_frontend@f74c765) | MPL-2.0 | Copied verbatim into its own directory, `admin/src/rich-text/preview/angular/`, which keeps the MPL-2.0 notice. MPL-2.0 is a file-level licence that allows the combination. Modified MPL files would stay MPL-2.0. The repository's `LICENSE` (MPL-2.0) governs. Its `package.json` says MIT, and `THIRD_PARTY.md` records MPL-2.0 with that discrepancy noted. |
| `sanitize.ts` and the compiled `PageRenderer` styles, for the frontend2 preview and as the base of `vfg-content.css` | website_frontend2@8108c88 | AGPL-3.0-only (upstream ships only the licence text, with no "or later" notice) | Compatible with this repository's licence. A header in each copied file names website_frontend2@8108c88 and, for modified files, states that the file was modified and when (AGPL-3.0 §5(a)). One `THIRD_PARTY.md` row per file. |
| The content-relevant rules of modern-normalize 3.0.1 | npm `modern-normalize` | MIT | Notice kept in `vfg-content.css` |

DOMPurify 3.4.14 (MPL-2.0 OR Apache-2.0) and domino 2.1.6 (BSD-2-Clause) are npm dependencies, checked by the admin's licence job, not vendored.

### 13.2 Capture matrix for v1

These captures are needed before the paste filter and the §3.3 table are frozen (§16). They follow 15e.

- **Excel 365 desktop on Windows, in Chrome, Edge and Firefox.** One results table with:
  - a merged header, wrapped text, fills, bold and italic, and thin, medium, thick, dashed and double borders, plus a screenshot of Excel's on-screen border widths, which decides the step 8 weight map;
  - date, currency and percentage cells in General alignment, and a formula, which decide the General-alignment rule;
  - a hidden row and a hidden column, text that overflows into empty cells, rich text inside one cell, and a black normal-weight run inside a bold red cell.
- **Word 365 desktop, in the same browsers:**
  - bullets, a numbered list starting at 5, a nested a/b/c list, a skipped level, a heading list, and outline-numbered Heading 1 and 2;
  - colour, highlight, a 20 pt line, a 20 pt run inside a heading, and `mso-spacerun` spacing;
  - a centred, shaded table with `%` widths and long text, and merged cells;
  - pictures, to show that each is removed and the notice fires: an inline picture, two pictures with text, a picture in a cell and in a list item, and one picture copied on its own.
- **Not captured for v1:** macOS Office and Safari, Word and Excel for the web, Google Docs and Sheets, LibreOffice. A later version that targets one of them starts with its own captures (§15.1).
- **Also:** the Padlet embed snippet, and YouTube's embed code and links: three copies pasted into the recorder in Chrome, Edge and Firefox (Share > Embed > Copy, Share > Copy and the player menu's "Copy embed code"), with the re-takes of §16 item 2. They need no Office.

### 13.3 L1: unit tests (Vitest 5.1.2, jsdom 30.1.3)

- The pure steps that do not use CSSOM: source detection, Word lists from raw text, declaration normalisation and `canonicalStyle`.
- Table-driven cases, plus fast-check properties: `canonicalStyle(canonicalStyle(x)) == canonicalStyle(x)`, and the output stays inside the policy.
- `canonicalStyle` matches every line of `css-vectors.jsonl`.
- **YouTube input** ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md)), over the research's YouTube fixtures: the dialog fixtures fed as text become embeds (D128); both captured share links, the Short and the playlist, embed (D130); the `t` fixtures give `start=90` (share link), `start=97` (player menu), `start=8&list=PLMOZDTW7ZvXM` (player menu inside a playlist) and `start=90` (the typed `t=90s` watch URL) (D131); `listType=playlist` maps to `videoseries`, and `user_uploads` and `search` show the message (D129); an id that is not 11 characters is refused (D132); `youtube-help-start-http.html` gives `https://www.youtube-nocookie.com/embed/UkWd0azv3fQ?start=90` (D136); the dropped-options notice shows on each route with the controls-off, all-options, playlist-all-options, start-end, loop and autoplay fixtures (D134); the Mix link gives only its video, with the notice, a link to a whole Mix is refused, and an embed address keeps a Mix list (D164, [ADR 0049](adr/0049-youtube-mix-lists-dropped-from-links.md)); the title rule holds on each route, and a stored title is kept on load (D135).

### 13.4 L2: editor fixed points and the corpus

- `siteExtensions(fakes)` in a headless `Editor` under jsdom.
- **Over every committed fixture, and over all 615 bodies in a private job**:
  - `J(J(x)) == J(x)`;
  - the multiset of style facts is preserved;
  - the load-time inventory report equals a committed snapshot.

  This job is the content-v1 measurement of the editor fixed point over the corpus. It must pass before an `apply` rehearsal relies on V13 (§16).
- **Tables:** every canonical table shape is a fixed point of `J`, every table input the editor rewrites (ragged rows, overlong and colliding spans, spans past the columns in which a cell starts, legacy cell attributes and hints under a `style`, Office cells, CSSOM spellings) reaches its pinned fixed point in one load, a `colspan="1000"` over 250 short rows loads within a size and time budget, and fast-check builds rectangular tables with merged cells and any cell declarations (`toStoredHtml(load(toStoredHtml(d))) == toStoredHtml(d)`) and random table HTML with spans up to 1000 (`J(J(x)) == J(x)`, and at most as many cells per row as the input has cells), each stored with canonical cell styles only, and rows of cells with random small spans, which collide often, become rectangular within the same bound (`admin/src/rich-text/serialize/tables.test.ts` and `tables.property.test.ts`).
- **Images and embeds:** every canonical image, YouTube and Padlet shape is a fixed point of `J`, a stored title included; legacy and other editors' shapes (an image in a link, a cell, a list item or running text, an absolute own-host image address, TipTap's `div` wrapper, a legacy `<p><iframe>`, `http` and `listType=playlist` addresses, a Padlet iframe with its legacy style) reach their pinned fixed point in one load; every YouTube fixture of `admin/test/fixtures/youtube/` becomes one embed; and fast-check checks that every address the readers make, and every image size the node writes, is one the server keeps unchanged (`admin/src/rich-text/extensions/*.test.ts`, `youtube-input.test.ts`, `media-src.test.ts`).
- **fast-check over random documents** with leading, trailing and doubled spaces, tabs and hard breaks: `toStoredHtml(load(toStoredHtml(d))) == toStoredHtml(d)`.
- **A guard test** fails if `toStoredHtml` output ever contains `rgb(` or `border-width:`, or if prosemirror-model's `style` output branch changes.
- **The importer's fixtures.** The admin suite loads the importer's fixture outputs and asserts byte equality, including a body with an image without `alt` ([data-migration.md](data-migration.md) §12). CI also runs `J` over every importer fixture output in Playwright Chromium.

### 13.5 L3: paste tests in real browsers (Vitest 5 browser mode, `@vitest/browser-playwright` 5.1.2, Playwright 1.66.0)

**Fidelity fixtures** run in Chromium and Firefox, the engines of v1's paste targets (Edge is Chromium-based). For every fixture:

- dispatch a real `ClipboardEvent('paste', { clipboardData: DataTransfer })` with the HTML and any files (a synthetic PNG stands in for a captured file), or `view.pasteHTML(html)` where an engine cannot construct that event;
- snapshot `toStoredHtml` with `toMatchFileSnapshot('__snapshots__/<fixture>.html')`;
- assert that **the snapshot is identical in Chromium and Firefox**, and that `J(snapshot) == snapshot`;
- assert the report (removed pictures, kept images, ignored files, dropped hidden rows) and which notices were shown.

**Editor-surface assertions**, in Chromium, Firefox and WebKit:

- the computed `list-style-type` of `ol[type="a"]` and `ol[type="I"]` is `lower-alpha` and `upper-roman`;
- the alt badge and the resize handle keep their Tailwind background, padding and position, and the image node view has a 21 px bottom margin;
- the single paragraph of an Excel `nowrap` cell keeps a long text on one line;
- the single paragraph of a list item has no bottom margin, while each paragraph of a two-paragraph item has 21 px;
- a quote is 700 px wide, and `h2` is 22 px at the desktop size;
- `document.fonts` holds no italic face.

**Degrade safely**, in Chromium, Firefox and WebKit.

- **Inputs:**
  - the roosterjs Excel and Word for the web samples;
  - small synthetic documents shaped like Google Docs (the `<b style="font-weight:normal" id="docs-internal-guid-…">` wrapper), Google Sheets, LibreOffice and Safari's computed-style Word HTML with `blob:` images;
  - fast-check random HTML over the tag, attribute and style pools of §13.6.
- **Each input goes through the full paste path. Only invariants are asserted, never a snapshot:**
  - neither the filter nor the paste handlers throw, and the plain-text fallback is never triggered;
  - the filter output passes P-paste and holds no outside picture;
  - the stored result `x` satisfies `J(x) == x`;
  - the outputs join the P2 and P3 golden files, so `S(e) == e` holds for them too.
- **One more test** forces the filter to throw and checks the plain-text fallback and its notice.
- **Where it runs.** The paste filter's tests (`admin/src/rich-text/paste/*.test.ts`, this suite's `degrade-safely.test.ts` among them) and the paste extension's tests (`extensions/office-paste.test.ts`) run under jsdom with `npm test`, and in Chromium, Firefox and WebKit with `npm run test:browser`: Vitest's browser mode with `@vitest/browser-playwright` (`admin/vitest.browser.config.ts`), which the `Admin test` CI job runs after installing Playwright's three browsers. jsdom builds no style sheet for a `DOMParser` document, so under jsdom step 6 reads each `<style>` through a constructed `CSSStyleSheet` of the same text; the engines build their own. The inputs are `admin/test/fixtures/paste/` (the synthetic shapes) and `admin/test/fixtures/third_party/roosterjs/` (the web samples), and `admin/src/test/paste-arbitrary.ts` (the random HTML, about a quarter of it marked with `data-pm-slice` as the editor's own clipboard, forged and broken markers included, so the internal path is covered too). The suite asserts that the stored result of an outside source holds no image, and that every image from the editor's own clipboard has an address the server keeps. The picture rows of the table below are `paste/pictures.test.ts` (step 11 alone) and `paste/picture-rules.test.ts` (the whole paste path), in the same engines; the drops of §5.4 are `extensions/image-uploads.test.ts`, under jsdom only, because a synthetic drop has no position.

**Specific regression tests:**

| Area | Test |
|---|---|
| Merged cells | The right border of a merged Excel cell survives. This fails if someone removes the `<style>` stripping or if prosemirror-view changes `readHTML`. |
| Excel picture of the range | Excel HTML plus the range picture in `files` pastes exactly one table, no image and no notice. |
| Internal copy and paste (15f) | Copying a table with CSSOM spellings round-trips. Copying a `SiteImage` and pasting it keeps the image with its `src`, `alt` and size, and shows no notice. Cutting and pasting an image moves it. A forged editor clipboard with an image from a foreign host loses that image and shows the notice. |
| Paste into a cell | Content with an embed or an internal image, pasted into a table cell, puts the media after the table, lists the move in the report and shows the notice `editor.paste.media_below` once (D186). Content with an outside picture is pasted into the cell without it, and the notice is shown. |
| Pictures in structure | `<p>a <img> b</p>`, a Word table with a picture in a cell and a list with a picture in an item paste without the picture: no split table or list, no empty paragraph, and `J(J(x)) == J(x)`. An item that held only the picture is gone from a bulleted list and empty in a numbered one, and a list of only pictures is gone (D185). An embed in a cell, in a list item and in running text tests step 11a. Its image cases are tested on import rule N5b with the same inputs: Rust unit tests, plus `J` on their output. |
| Heading lists | Word's outline-numbered headings stay `h2` and `h3` with "1. …" in their text, and no empty list items appear. |
| Run reset | A black normal-weight run inside a bold red Excel cell is stored without `strong` and without a colour. An 11 pt run inside a 20 pt cell gets no size. An upright run inside an italic cell gets no `em`. A bare Word `<b>` run and an internal-copy `<strong>` run stay bold, and `<b><span style="font-weight:400">x</span></b>` does not. |
| Word table shape | `%` widths become px against `<table width>`, cells get `white-space: normal`, and a lone centred cell paragraph is tightened into the cell. The toolbar's align in a cell writes the cell. |
| Borders | Excel `.5pt`, `1.0pt`, `1.5pt` and `2.0pt double` become 1, 2, 3 and 3 px. |
| Spaces | An `mso-spacerun` run of six spaces loads as five U+00A0 and one space. |
| Heading run size | A 20 pt run in a 16 pt Word heading becomes `1.25em`. A heading run without its own size gets none. |
| No outside picture is pasted | Word HTML with `file:` images (inline, VML, the `<![if !vml]>` fallback), `data:` and `blob:` images, a web page's `<img src="https://…">` and `<picture>`, and a paste that carries only a PNG in `files` each leave no new `SiteImage`. The `uploadImage` fake is never called, no `fetch()` happens, and the notice is shown exactly once per paste. |
| Upload types, client side | An SVG and an HTML file renamed to `.png`, chosen in the image dialog or dropped from disk, are refused with the Hungarian message and never sent (P8 stays the control). A dropped PNG is uploaded through the button's path. A drop that carries HTML with a picture goes through the paste filter and loses the picture. An internal drag of a `SiteImage` moves it. |
| Drags inside the editor | A selection of text and an image dragged into a table cell, moved or copied, puts the text into the cell and the image after the table, with the notice, and one undo takes it back (D187). Dropped on itself, it changes nothing. Moved from a table cell to further along the paragraph in which the selection ends, it puts the image after the table (`extensions/image-uploads.test.ts`). fast-check drags a selection that runs from one top-level paragraph over an image to another, to any place in documents of paragraphs, headings, lists, quotes and tables: where the rule places the media, no list, quote or table is cut in two, and no text or image is lost (`extensions/media-after-block.test.ts`). |
| Names that shadow DOM properties | For every property of a form and of a document in the engine at hand, HTML with controls, images, forms and objects of that name or id gives the same output and report as with a harmless name, and fast-check does the same with random clipboard HTML. The fallback and embed code as text are covered too (`paste/parse-pasted-html.test.ts`, under jsdom and in the three engines, which do not all shadow the same properties). |
| Sub and superscript | Toggling subscript and then superscript on one run stores only `<sup>`, and `<sub><sup>2</sup></sub>` loads as `<sup>2</sup>`. Both cases are also in the P2 golden files. |
| YouTube embed code as text | In Chromium and Firefox, a clipboard that holds only `text/plain` with YouTube's embed code pastes a YouTube embed; with Shift held it pastes the code as text; an HTML clipboard with the same iframe still takes rule 60 ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D128). |

### 13.6 Server tests (Rust: `cargo test`, proptest 1.12.0, insta 1.49.0)

| Test | What it checks |
|---|---|
| P0 | **An independent oracle** (scraper 0.29) re-checks the output against `policy.json`: tags, attributes, values, URL rules (re-checked on the output, §3.6), the style grammar and the alphabet. Structural checks: no `table` with a `p` ancestor; no `iframe` with child nodes; no `img` or `iframe` without `src`; no `sub` or `sup` inside another; no `a` inside another `a` unless a table cell lies between them; no `span` with a `font-size` inside a `span` with one (§7.5); the product of `em` factors along every path stays between 0.5 and 3; attributes are in the §3.2 order. Style checks written into the oracle itself, so that a policy change cannot loosen them: every `img` carries its four locked declarations; every `span` colour is an opaque `#rrggbb`; a cell has `box-sizing: content-box` if and only if it has a `width` or a `height`; a cell writes none or all four of its border sides (§7.3). The oracle is `tests/rich_text/oracle.rs`: it reads the committed `admin/src/rich-text/policy.json` into its own types, refusing any member it does not know (also on a rule kind without parameters), and never calls the sanitiser's rules. scraper sorts attributes without its `deterministic` feature, which stays off because features add up and would change what the sanitiser runs on, so the attribute order is read with html5ever's tokenizer. It runs over the output of every regression fixture and of every input of both P1 generators, and hand-written markup that breaks each rule shows that every check still reports. |
| P1 | `S(S(x)) == S(x)` byte-exact, by proptest: 512 cases per run, 20,000 nightly. `arb_html` draws from allowed, forbidden and tricky tags (`svg`, `math`, `annotation-xml`, `foreignObject`, `iframe`, `noscript`, `template`, `xmp`, `plaintext`, `textarea`, `title`, `style`, `script`, `button`, `marquee`, `caption`, `table`, `select`, `form`, upper-case variants, `o:p`). Attributes: `on*`, `srcdoc`, `srcset`, `xlink:href`, `formaction`, `style`, `class`, `id`, `data-*`. URL pool: `javascript:` in several obfuscations, `data:`, `vbscript:`, `blob:`, `file:`, `//evil.example/x`, `/\evil.example`, `/%2F/evil`, look-alike YouTube hosts with userinfo, port or extra path, embed queries the rule refuses (an unknown parameter, the wrong order, an empty value), `/storage/uploads/../../x`, links into `/storage/` that name a directory, own and retired hosts. CSS pool: `url()` in several spellings and escapes, `expression()`, `var()`, `calc()`, `attr()`, `env()`, `!important`, comments, quotes, unbalanced brackets, `@import`, `1e30px`, negative values, `.5pt`, `15.0pt`, `100%px`, `windowtext`, `rgb()`, `hsl()`, named colours, non-ASCII and NUL. Every shrunk failure becomes a permanent fixture under `tests/fixtures/regressions/`: the input as `<name>.html` and the expected output as `<name>.out.html`. The runner, `tests/rich_text/regressions.rs`, checks every pair for the output, P1 and P5; the generator and the properties are in `tests/rich_text/properties.rs`. A second generator there draws the shapes of RUSTSEC-2026-0533 (§3.5): every MathML text integration point and SVG HTML integration point holding the other namespace's root, with payloads that are a comment or CDATA in one namespace and live HTML in the other. Over it P1, P5 and the P0 oracle hold, and the output, parsed as an HTML fragment, holds only content-v1 elements in the HTML namespace, with no comment and no `on*` attribute. |
| P1c | `css(e, css(e, s)) == css(e, s)`, and the output stays in the alphabet, by proptest over the CSS pool of P1 and the spellings of every accepted value (`src/domain/rich_text/css/`) |
| P2, P3 | **Cross-language golden files.** The admin writes `tests/fixtures/e1/*.html = J(x)` for the committed fixtures and the editor fixtures (every toolbar feature, every paste fixture): `admin/src/rich-text/e1-golden.test.ts`, part of `npm test`, with the fixtures listed in `admin/src/test/golden-e1.ts`. Today they are the regression fixtures of P1, the canonical bodies and tables, table inputs the editor rewrites, the canonical images and embeds and the image and embed inputs the editor rewrites, YouTube's embed code and links (`admin/test/fixtures/youtube/`, [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md)), documents built with the editor's commands, the media commands included, and the paste fixtures of §13.5 pasted as HTML into an empty body (`paste-<name>`); the toolbar slices and the Word and Excel paste slices add theirs. The `Contract` job runs `npm run test:e1` and fails through `scripts/ci/check-contract-drift.sh` when a file differs from the committed one. Rust (`tests/rich_text/golden.rs`) asserts `S(e1) == e1` with an empty removal report (P2) and `inventory(e1) == inventory(S(e1))` (P3: the server removes nothing the editor emits), and runs the P0 oracle on each file. The inventory counts elements by tag, attributes by tag and name, and style properties by tag and property, from a parse of its own. A P3 failure names the element, attribute or property that the editor emits and the server drops (or adds). |
| P4 | `normalise(normalise(x)) == normalise(x)` for the importer's normaliser ([data-migration.md](data-migration.md) §11.2) |
| P5 | **Determinism across instances.** Two `Sanitizer::new()` instances (independent hash seeds) produce identical bytes over the fuzz corpus and every fixture (§7.4). |
| P6 | **The live sink chain, not html5ever against itself.** Part of the Playwright job, over every P1 output (512 per run, 20,000 nightly; the Rust job writes them to an artifact) and every corpus output. **Browser leg**, in Chromium, Firefox and WebKit: run `processCustomTags` verbatim (a quirks-mode, scripting-disabled `DOMParser`, the DOM mutation, the serialisation), then assign the result to `article.innerHTML` on a no-quirks page served with `Content-Security-Policy: script-src 'none'` and a `securitypolicyviolation` listener. Assert that no violation fires, every element is in content-v1, every attribute is in its tag's list, no `on*` attribute exists, every `href` and `src` passes the URL rules, and `textContent` equals that of `DOMParser(c)`. **Server-side leg**: domino 2.1.6, the parser of the Angular site's server-side rendering, as a dev dependency. `createWindow()`, set `article.innerHTML = c`, serialise, parse the result in the browser, and apply the same assertions. |
| P7 | **Read-path integrity**, against a test database: (a) a row with a valid tag and the current policy is served verbatim; (b) a row whose content was changed by direct SQL (stale tag) is served as `S(content)` and increments the metric; (c) a tag copied from another row, another entity or another policy, and (d) an unknown key id both fall back; (e) `content_normalize` selects exactly (b)-(d), writes only the tag when the bytes are a fixed point, writes a revision otherwise, and its compare-and-set skips a row that changed after it was read; (f) an import that fails a fixed-point check writes nothing, and a successful one tags every body; (g) `<img src="x">` in a fallback row comes out without the `img`; (h) every route that returns `content` (post by id, the draft preview, page by slug, the admin edit read) serves the row of (b) as `S(content)`. |
| P8 | **Upload contract**, with fixture files and no network: SVG (also when declared as `image/png`), HTML, XML and PDF to the editor endpoint are refused with the documented status and Hungarian message. A JPEG with an HTML payload appended and a GIF with appended script are stored without the appended bytes. An image over the pixel budget is refused before it is decoded. A JPEG with EXIF GPS comes back without it. The stored extension agrees with the sniffed type. A name conflict keeps both files, and an existing file is never overwritten. Uploads before the first save, and without `manage media` or the entity permission, are refused. |
| P9 | **`/storage` headers** in the media contract suite, for the nginx configuration and the fallback router, on all three hosts. Every response has `nosniff`. Every response except PDF has the sandbox CSP. `.svg`, `.html`, `.xml`, Office files and unknown types have `Content-Disposition: attachment` on `200` and `206`, `sitemap.xml` and the four raster types do not, and a `404` carries no `attachment`. Playwright: opening an `.svg` and an `.html` fixture under `/storage` on the backend3 host runs no script. A PDF still renders inline, and the suite records per engine whether it would still render under `sandbox`. The suite runs against nginx in `tests/media_contract/nginx.rs` and against the fallback router in `tests/requests/storage.rs`; the Playwright part is `admin/e2e/storage.spec.ts`, and §16.1 records its outcomes. |
| Differential CSS | `css-vectors.jsonl` is generated by Rust, from the cases in `css/vectors.rs`: every property of §3.3 with an accepted and a rejected value, each rule of §3.1, each row of §3.4, the reader rules of §7.3 and the CSS pool of P1. A snapshot of the whole file (`tests/rich_text/snapshots/css_vectors.snap`) fails on any changed line. The TypeScript `canonicalStyle` must match every vector. |
| Manifest | CI fails if the committed `policy.json` or `css-vectors.jsonl` differs from `rich_text_manifest`'s output, or if the tag list contains any of `noscript`, `template`, `style`, `script`, `xmp`, `noembed`, `noframes`, `plaintext`, `textarea`, `title`, `listing`, `select` or `option`. Both checks run in the `Contract` job (§3.9): the task, then `scripts/ci/check-contract-drift.sh`, then `scripts/ci/check-rich-text-manifest.sh` (jq, with its own copy of the list). `tests/rich_text/manifest.rs` repeats both on every test run, and `tests/tasks/rich_text_manifest.rs` covers the task, its lock-held path included. |
| Pinned ammonia behaviour | Unit tests pin what this design relies on: a forced attribute kept in place when its value is canonical, `rel` appended last, `swap_remove` only on non-editor input, `//evil` and `/\evil` rejected, `data:image` images dropped, `java&#x73;cript:` dropped, `rel` added to every link, no `style=""` ever emitted, `caption` text kept inside the table, and `svg` and `math` removed with all their content by one ammonia pass, so that its namespace check never sees a foreign parent (the shapes of RUSTSEC-2026-0533, §3.5). One more test holds ammonia's fix for that advisory, which content-v1 does not rely on: in ammonia's own test configurations, which allow the integration point and keep comments, a MathML text integration point or `foreignObject` loses an element of the other namespace that came without its `svg` or `math` root, and a move back to a version without the fix fails it. An ammonia upgrade that changes any of them fails here. |
| Advisories | `cargo-deny check advisories` runs in CI and weekly on `master` ([ADR 0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md)). It is not a required check, so a new ammonia advisory is acted on from its failure notification. ammonia had three fixes to its style handling in October 2026 alone. RUSTSEC-2026-0533, a mutation XSS through its namespace check, was fixed in 4.2.5 in November 2026 and acted on this way; §3.5 says why it changed no content-v1 output. |

### 13.7 Visual check against the public renderers

- **Playwright** renders fixture documents on three surfaces:
  1. the editor's content surface, read-only;
  2. the Angular replica: `processCustomTags` verbatim plus the Angular content CSS, from the commit of the promoted website_frontend REST build (§12.1);
  3. the frontend2 replica: `sanitize.ts` plus the compiled SCSS.
- **Viewports:** 1280 × 900 and 500 × 844, on both sides of the 992/993 px breakpoint.
- **Fixtures:**
  - a short-text Excel table with px widths;
  - the Word table with `%` widths and centred cell paragraphs;
  - a cell aligned from the toolbar;
  - an `ol type="a"`;
  - the editor surface in the default admin layout at a 1280 px window, with the sidebar open and collapsed, asserting the 960 px surface;
  - an Excel table, a list with single-paragraph items and a one-paragraph quote, compared between the editor (where TipTap keeps the `p`) and their stored, tight HTML on the frontend2 replica.
- **Assertions are on element geometry, not pixels**, because the fonts differ by design.
  - For `table`, every `td`, `img`, `iframe` and top-level `p`: x, width and height match within 1 px between surfaces 2 and 3, and between surface 1 and the frontend2 replica.
  - Typography-only elements (headings, quotes) are compared only between surfaces 1 and 3.
  - Pixel snapshots are used only within one surface, for regressions.
- **Weekly drift check, read-only:** a browser opens a live Angular article, injects the same fixtures into its local DOM (nothing is sent back), measures them and compares the result with the replica. This catches a redeploy of the live site.

## 14. Risks

| # | Risk | Mitigation |
|---|---|---|
| R1 | Angular does not change, so the table workaround is permanent, and wide tables keep making the whole page scroll on phones | The locked values are harmless. A one-line Angular fix is documented (§15.2). The Angular preview at „telefon” width shows the problem. |
| R2 | A future prosemirror-view changes its built-in `<style>` inliner or its paste order | Our filter removes every `<style>` first. Exact pins. The merged-cell regression test (§13.5). |
| R3 | The verbatim serialiser relies on prosemirror-model's `style` output branch | Exact pin and the guard test (§13.4) |
| R4 | ammonia CSS or mXSS advisories, and parser differences along the live sink chain | ammonia's style filter is not used. Our own alphabet guard. `cargo-deny check advisories`. The §7.5 invariants and the manifest tag guard. P6 runs the real chain in three engines. P1 is an idempotence test, not an mXSS canary. |
| R5 | Hash-ordered forced attributes would make attribute order differ between processes | Canonical values admitted in place, the structural pass's canonical order, and P5 |
| R6 | Setups outside v1 paste with less fidelity: Microsoft 365 web (one-item lists from Word for the web), macOS Office and Safari (computed styles), LibreOffice, Google Docs and Sheets (their wrappers). Some Windows details are untested: `mso-ignore:colspan` overflow and the hidden-row format. | The generic path, its plain-text fallback and the degrade-safely suite keep the output sanitised and the editor running. The Windows captures come before the filter is frozen. §15.1 lists what a later version adds. |
| R7 | Staff expect pictures to come along with a Word, Excel or web paste | The Hungarian notice names the image button. The paste report counts removed pictures. The staff guide says so. |
| R8 | Excel puts a bitmap of the range on the clipboard, so a paste could insert an image beside the table, or show a needless notice | `clipboardData.files` is never inserted, and files that arrive next to HTML trigger no notice (§5.3). A regression test (§13.5). |
| R9 | Performance: tables of about 700 cells and bodies of about 150 KB, serialised on every update | The 150 ms throttle. Profile on the school's slowest PC with a captured fixture. |
| R10 | Font metrics: Excel's widths fit Calibri 11 pt, and the sites render Roboto 16 px, so `nowrap` cells grow wider than in Excel | Expected. Shown honestly in the editor. Not stored differently. |
| R11 | The corpus counts cover 524 of the 615 bodies | The dry run over the real dump re-takes every count. |
| R12 | 9 legacy images without alt and 14 with an empty alt **[500]** block re-saving their posts | The editor highlights them, and the import report lists them for the content owners. |
| R13 | The sites' grey grid lines show through Excel's "no border" sides | The same everywhere, so the editor matches the public sites. Only a renderer change could fix it. |
| R14 | The editor's and the server's grammar drift apart | One manifest, the differential CSS vectors, P2 and P3, the drift-canary metric |
| R15 | frontend2, if revived, still shows no content images and no fullscreen video, and without `referrerpolicy` its YouTube embeds may not play (error 153) | The fix list in §15.2, whose `referrerpolicy` item is required before frontend2 shows backend3 content. The content is already compatible. |
| R16 | Privacy: Word's `file:` paths and alt texts carry user names; fixtures and screenshots can show students | Outside pictures are removed with their `src` and `alt`, so neither is stored. The recorder keeps no file bytes. Scrubbing and the no-commit rules of §13.1. |
| R17 | The headless editor under Node and jsdom differs from the browser editor | CSSOM-free parsing and serialising, plus the Chromium cross-check (§13.4) |
| R18 | Visible one-time changes on the live site at import: tables no longer stretched, 7 floats centred, legacy players at most 640 px | Accepted (15b). The dry-run diff and sign-off. Revisions keep the originals. |
| R19 | Rows that reach the database outside the write path: a manual SQL fix, a restore, a migration bug, a future tool | The tag check on every read, the `S` fallback, the metric (alerted on by the planned hub monitoring), and `content_normalize` (§8) |
| R20 | Hostile files under `/storage`, whatever their route onto the volume | The upload contract (§10.1) and the response headers on all three hosts (§10.2); P8 and P9 |
| R21 | Revision bytes or preview bytes reach the admin origin's DOM | Sanitised rendering in sandboxed iframes, raw bytes only as a text download, the admin CSP (§12) |
| R22 | The tag key is lost or leaked | Lost: every row takes the read fallback until `content_normalize` re-tags under a new key. Leaked: rotate and re-tag (§8.3). The tag stops writers that do not hold the key, nothing more. |
| R23 | Text in a colour close to its background (white on white) can still hide content | Accepted. Only `transparent` and alpha below 1 are rejected, because a contrast rule would block legitimate white text on a dark fill. The palette is opaque hex, and only staff accounts write. |
| R24 | Staff see frontend2's typography (15a) while readers of the live Angular site see Angular's: `h2` at 22 against 27 px, synthesised Roboto 400 italics against Roboto Light Italic, a 700 against 742 px quote, 21 px against no space under paragraphs in multi-paragraph items and quotes | Layout is identical through content-v1. The preview's Angular toggle shows the live rendering. The differences are listed in §11.4. |
| R25 | A forged editor clipboard (`data-pm-slice` written by a web page) | It can only keep images that already pass the §3.6 image rule, which equals inserting them from the media library (§5.3). The filter keeps only the marker's open depths and wrapper count, never its context, so the marker builds no node outside the parse rules (§5.5, "As built"). |
| R26 | The depth scan counts too high after SVG or MathML of an unusual shape (§7.2), so a legacy body with such markup that is not deep could be refused with `content_too_deep`. Implied end tags cannot do this to an import, because the importer's normaliser parses each legacy body (rule N0 of [data-migration.md](data-migration.md) §7.1) and gives the sanitiser closed markup; they count too high only in raw input that skips the normaliser (a hand-made admin API request, the rows of R19). | Accepted as built (item D87, research: DECISIONS R15). The import's dry run shows any legacy body refused with `content_too_deep`, for its real depth or for the simpler count, before anything is stored. If one appears, the scan can be fixed then, before the cut-over. |
| R27 | The attribute scan counts too high after a `<` and a letter in a comment, in raw text such as an inline script, in a CDATA section of SVG or MathML content, or in a quoted value, when more than 256 words follow before a `>` outside a quoted value of its reading; a quote after `=` in such text can carry the reading past the end of the comment or raw text (§7.2). So a body with such text could be refused with `content_too_large` although no tag has that many attributes. The editor and the serialisers escape `<` in text and attribute values, so editor output never holds one, and of a legacy body, which the importer serialises from its own parse (rule N0 of [data-migration.md](data-migration.md) §7.1), only a comment or raw text could. The count of the `<html>` start tags together (ADR 0093 §6) is too high in the same text, and also for an `<html>` tag in SVG or MathML content, which the parser makes an element of its own, or inside a `template`, which it ignores. The editor and the paste filter write no `<html>` tag, and the importer's serialisation writes one as a tag only in SVG or MathML content, beside the `<html` text that a comment or raw text may hold, as above: N0's parse gives a legacy body's own `<html>` tags to the root of its tree, which is not written. | The scan never counts too low, which the bound needs ([ADR 0093](adr/0093-at-most-256-attributes-on-one-tag-of-a-rich-text-body.md) §2). The import's dry run shows any legacy body refused for its attributes before anything is stored. If one appears, the scan can be changed then, before the cut-over. |

## 15. Later work

### 15.1 Setups outside v1

15e takes these setups out of v1. Until a later version targets one of them, its HTML takes the generic path, or, for macOS Office HTML that step 1 detects as Word or Excel desktop, those rules on a best-effort basis (§5.2, §5.5): sanitised and safe, with no fidelity promise. Each needs its own captures and tests first.

- **Microsoft 365 web.** Excel for the web wraps a complete document (`ccp_infra_version`, two StartFragment pairs, a `<style>` inside `<body>`). Word for the web writes one list per item (`ListContainerWrapper`, to be merged by `data-listid` and `data-aria-level`), table hover handles and computed `TextRun` styles.
- **macOS Office and Safari.** Safari's computed inline styles, its `WebKit-mso-list-quirks-style` block and the missing `<meta>`.
- **LibreOffice** (its generator meta) and **Google Docs and Sheets** (`docs-internal-guid-`, `google-sheets-html-origin`).

### 15.2 Renderer fixes: recommended, with one requirement

These belong to other repositories and are not made by this project. The content works without them, with one exception ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D137, which amends ADR 0013 follow-up 7 for it):

- **Required: a public renderer that shows backend3's content keeps the iframe's `referrerpolicy`.** YouTube requires the HTTP Referer and blocks playback with error 153 without it. The stored attribute decides what YouTube receives, whatever Referrer-Policy the page sends (Fetch §4.1), so the rule holds on any later host too. The Angular site keeps the attribute, because it inserts the body as trusted HTML, and its REST build leaves the page renderer alone, so website_frontend needs no change for it. frontend2 strips the attribute, so its fix below is required before frontend2 shows backend3 content. The go/no-go check G9 plays an imported YouTube embed ([cutover.md](cutover.md) §7).

The rest are recommended, never required:

- **website_frontend (Angular)**, as a separate website_frontend PR for human review if the maintainer wants them (the REST build of [ADR 0003](adr/0003-cut-over-one-rehearsed-flip-then-a-read-only-parallel-run.md), PLT-30, does not include them):
  - `main.content { min-width: 0 }` stops the page-wide sideways scroll on phones (measured);
  - delete the unused `width: clap(…) !important` rule and `tbody { display: table; min-width: 100% }`;
  - in `processCustomTags`, move only `p > img`.
- **website_frontend2:**
  - point the image-host rewrite at the media host, or stop rewriting hosts;
  - register the DOMPurify hook once, not on every call;
  - allow `allow`, `allowfullscreen` and `referrerpolicy` on iframes (DOMPurify's `ADD_ATTR`, predicate form); for `referrerpolicy` this is **required** before frontend2 shows backend3 content (above);
  - set `rel` to `noopener noreferrer`;
  - add `table p { text-wrap: inherit }` and `li > p, blockquote > p { margin: 0 }`.

## 16. Open items

| # | Item | How it is settled |
|---|---|---|
| 1 | The Windows desktop clipboard captures (§13.2). They decide the Excel border-weight map, the General-alignment rule, the hidden-row format and `mso-ignore:colspan` handling. | Staff run the recorder on the school's Windows machines in Chrome, Edge and Firefox before the paste filter and the §3.3 table are frozen. Until then, the fallbacks of §5.2 step 8 apply. |
| 2 | Padlet's and YouTube's current embed code ([ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md), D138) | Closes when Padlet's snippet and YouTube's recorder JSON are committed. The maintainer or the staff paste three copies into the recorder in Chrome, Edge and Firefox: Share > Embed > Copy, Share > Copy and the player menu's "Copy embed code". The same run re-takes the 13 values that have no retained evidence (research: youtube-embed §11 item 1). It needs no Office, so it can be part of the session of item 1 or run on its own. Before commit, each live `si` is replaced by hand with an invented token (§13.1). |
| 3 | The editor fixed point over the real corpus. The earlier 523 of 524 figure measured a prototype schema, not content-v1. | The L2 corpus job (§13.4), before the first `apply` rehearsal relies on V13 ([data-migration.md](data-migration.md) §10) |
| 4 | Whether `sandbox` can also be sent for PDF | P9 records per engine whether a PDF still renders under `sandbox`. If all three do, the exemption is removed. WebKit counts only when the suite's own WebKit, the build that Playwright runs in the E2E job, shows the PDF under `sandbox`, because [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §7 asks the contract suite to show it. Asked "How should the third engine be counted?", since Playwright's Linux WebKit has no PDF viewer and downloads every PDF, the maintainer answered "Count WebKit only when the suite's own WebKit shows it (the exemption stays)" on 2026-11-01 (research: DECISIONS R27, D127). Measured on 2026-11-01 and again on 2026-12-07 (§16.1): Chromium and Firefox render it, Playwright's WebKit has no PDF viewer, so the exemption stays: PDF links keep showing on every device, with no sandbox on the PDF. The item stays open, with no date. If a Playwright WebKit release gets a PDF viewer, the spec's pinned WebKit PDF row fails the E2E job and §16.1 is measured again; if the PDF under `sandbox` then shows in all three engines, a PR removes the exemption. Even then, that reading comes from Playwright's WebKit build, not from Safari. |
| 5 | Legacy image widths above the 2000 px bound of §3.3 | The first dry run reports them: N5b keeps such a width, from the `style` or the `width` attribute, and the run report lists the image (`wide_images`, [data-migration.md](data-migration.md) §7.4). N7's sanitiser drops the width, a removal that no step planned, so the import stops on the body until the bound is raised or an `N7-accept` entry lets the width go. Asked whether this reading and the other readings of N5b's image rules beyond data-migration.md §7.1 hold as built, the maintainer answered "Confirm all as built" on 2026-11-15 (research: DECISIONS R39 (D169); [data-migration.md](data-migration.md) §7.4 quotes the question and the consequence). If any exist, the bound is raised in a policy change before the import, rather than the widths being dropped. |
| 6 | Exact endpoint paths and DTO fields (the image upload, the raw revision download) | The editor PR. The OpenAPI document is authoritative ([ADR 0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md)). The drift-canary fields are settled: `normalized` of §7.7, `ContentNormalized` in `src/dtos/admin/content.rs`. |
| 7 | Settled: an empty first paragraph of a list item is kept in front of the item's nested lists (§3.7, "Tightening"; [data-migration.md](data-migration.md) N5b (4)). Tightened, it would give `<li><ul>…</ul></li>`, which TipTap 3.32 loads as an item without its nested list, which becomes a sibling list, so the next save would change the bytes and the stored form would not be a fixed point ([ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) §2). | The maintainer answered on 2026-11-15: "Keep the empty paragraph (as built); amend §3.7 and N5b" (item D148, research: DECISIONS R31; §3.7 quotes the question and the consequence). §3.7 and N5b (4) carry the exception, `toStoredHtml` keeps the paragraph (`<li><p></p><ul>…</ul></li>`, §6 step 2.3), the server's sanitiser accepts it unchanged, and the change shared `editor-images-embeds`' bump of `POLICY_VERSION` to `"content-v2"` under §3's rule for policy changes (§3). |

### 16.1 The P9 browser record (item 4)

`admin/e2e/storage.spec.ts` runs the Playwright half of P9 against the fallback router of [ADR 0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md) §4, which the E2E server uses to serve `/storage` (`config/e2e.yaml`). The headers are the contract's, so the same holds behind the nginx media server. Each file is written straight into the media root, as a file that reached the volume by another route would be, and is opened in a fresh page as the top-level document, the way a link opens it. The SVG and the HTML fixture each carry a script element and an event handler. A control run with `Content-Security-Policy` and `Content-Disposition` both removed shows that their scripts do run, so the detector works.

Measured on 2026-12-07 with Playwright 1.65.1: Chromium 159.0.8154.6 (the full build in new headless mode, which has the PDF viewer; Playwright's default headless shell has none), Firefox 159.0 (pdf.js switched back on: Playwright turns it off by default), and WebKit 27.2 (Playwright's Linux build 2388). All three ran in the official Playwright image on Ubuntu 24.04. The PDF is a one-page fixture.

| File, headers | Chromium | Firefox | WebKit |
|---|---|---|---|
| `.svg` as served (sandbox, `attachment`) | downloaded, no script | downloaded, no script | downloaded, no script |
| `.html` as served (sandbox, `attachment`) | downloaded, no script | downloaded, no script | downloaded, no script |
| `.svg` and `.html`, `Content-Disposition` removed (the sandbox alone) | shown, no script | shown, no script | shown, no script |
| PDF as served (no sandbox) | shown inline by the PDF viewer | shown inline by pdf.js | downloaded: no PDF viewer |
| PDF with the sandbox policy added | shown inline by the PDF viewer | shown inline by pdf.js | downloaded: no PDF viewer |

What follows from it:

- **No script runs** in any engine, as served or with the download header gone: the sandbox policy holds on its own. As served, all three engines download the SVG and the HTML, so only the row without `Content-Disposition` tests the sandbox. The measurement of 2026-11-01 (Playwright 1.64.1, WebKit 27.2, build 2370) differed in two cells: that WebKit showed both files inline despite `attachment`, and the sandbox alone kept their scripts from running. An engine can therefore ignore the download header, and the sandbox is needed beside it.
- **A PDF still renders inline** where the engine has a viewer.
- **Item 4 stays open.** Chromium and Firefox render a PDF under `sandbox`. WebKit cannot show in this measurement whether Safari would, because Playwright's Linux WebKit downloads every PDF, with the policy or without it. WebKit counts only when the suite's own WebKit shows the PDF under `sandbox` (item 4; research: DECISIONS R27, D127), so "all three" is not shown and the PDF exemption of §10.2 stays.

The spec holds this table as its expected outcomes, so a browser update that changes a cell fails the E2E job; the table is then measured again and updated here and in the spec together.

## 17. References

- [ADR 0013](adr/0013-rich-text-editor-and-html-sanitiser.md) (the decision), amended by [ADR 0037](adr/0037-nested-links-unwrapped-by-the-sanitiser-s-structural-pass.md) (the nested-link rule of §7.5) and [ADR 0043](adr/0043-youtube-embed-input-playlists-ids-minimum-height-and-referer.md) (the YouTube rules of §3.3, §3.6, §3.7, §4.3 row 9, §5, §9, §11.4, §13, §15.2 and §16), itself amended by [ADR 0049](adr/0049-youtube-mix-lists-dropped-from-links.md) (the Mix rule of §4.3 row 9); research: DECISIONS 15, 15a-15g, 16, 19, 26, 27, 27b, R9 (item D25), R11, R15 (item D87), R21 (item D112), R28 (items D128-D138), R31 (items D147 and D148), R38 (item D164); research: third decision register D148 (the question, its context and the options); research: QUESTIONS 15.
- research: youtube-embed (what YouTube's Share dialog, share links and player menu write, its design conflicts and its 28 fixtures), read 2026-10-25; YouTube Embedded Players and Player Parameters, the IFrame Player API reference and Required Minimum Functionality (developers.google.com/youtube), and YouTube Help, "Embed videos & playlists", as read there.
- research: editor design (all sections, its "Maintainer answers", and its research files on the renderers, the clipboard, TipTap and the sanitiser, plus the security and fidelity reviews); research: SYNTHESIS §3.8, §4.7, §5.14, §6.16-§6.18.
- website_frontend@f74c765:apps/frontend/src/app/modules/shared/components/page-renderer/page-renderer.component.ts, page-renderer.component.scss.
- website_frontend2@8108c88:src/components/PageRenderer.tsx, src/components/PageRenderer.module.scss, src/utils/sanitize.ts.
- shadcn-admin-kit@c1503dd:src/components/rich-text-input/minimal-tiptap/hooks/use-minimal-tiptap.ts; src/components/ui/sidebar.tsx; src/components/admin/layout.tsx.
- @tiptap/extension-table@3.32.0:src/table/table.ts; @tiptap/extension-heading@3.32.0:src/heading.ts; @tiptap/extension-text-align@3.32.0:src/text-align.ts; @tiptap/extension-list@3.32.0:src/ordered-list/ordered-list.ts; @tiptap/extension-subscript@3.32.0:src/subscript.ts; @tiptap/extension-file-handler@3.32.0:src/FileHandlePlugin.ts; @tiptap/react@3.32.0:src/ReactNodeViewRenderer.tsx, src/NodeViewWrapper.tsx.
- prosemirror-model@1.25.12:src/to_dom.ts, src/from_dom.ts; prosemirror-view@1.42.7:src/clipboard.ts (`parseFromClipboard`, the text path and `clipboardTextParser`), src/input.ts (`doPaste`, Shift as a plain-text paste).
- ammonia@4.2.4:src/lib.rs, ammonia@4.2.5:src/lib.rs, and ammonia@4.2.6:src/lib.rs and src/rcdom.rs; html5ever@0.40.1:src/serialize/mod.rs; cssparser@0.38.0; scraper@0.29.0; url@2.5.8.
- roosterjs@fc2d5c29 (MIT) paste test data; quill@2.0.3:modules/normalizeExternalHTML/normalizers/msWord.js (BSD-3-Clause).
- MDN, `<iframe>`: the `sandbox` attribute, read 2026-10-24. Microsoft Learn, "HTML Clipboard Format" (CF_HTML).
- [data-migration.md](data-migration.md) §4.3, §7, §10-§12; [public-api.md](public-api.md) §2.4, §7.3, §7.12; [parity.md](parity.md) POS-C01-POS-C10, EDIT-01, EDIT-02, FILE-02.
- Related ADRs: [0005](adr/0005-rust-dtos-are-the-api-contract-ts-rs-utoipa-openapi.md), [0006](adr/0006-admin-authentication-and-account-lifecycle.md), [0007](adr/0007-authorization-four-roles-enforced-on-every-operation.md), [0008](adr/0008-code-layout-a-pure-src-domain-beside-loco-models.md), [0011](adr/0011-safety-net-soft-delete-revisions-and-an-activity-log-for-eve.md), [0012](adr/0012-delivery-review-commits-and-licensing.md), [0014](adr/0014-one-host-backend3-microshift-verseghy-gimnazium-net.md), [0015](adr/0015-media-separate-static-server-media-library-image-optimisatio.md), [0016](adr/0016-no-redis-in-memory-cache-postgres-queue-cronjob-tasks.md), [0017](adr/0017-legacy-data-import-normalisation-and-defect-resolution.md), [0020](adr/0020-search-and-hungarian-ordering.md), [0021](adr/0021-hungarian-only-admin-ui.md), [0022](adr/0022-builds-and-ci-pac-for-production-images-github-actions-for-p.md), [0023](adr/0023-operations-hardening-rate-limits-monitoring-backups-secrets.md).
