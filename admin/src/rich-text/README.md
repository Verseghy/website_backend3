# admin/src/rich-text

The admin's side of the rich-text editor (ADR 0013, `docs/design/editor.md`).

Two files here are generated, never edited by hand:

- `policy.json`: content-v1, the one HTML dialect backend3 stores, as data:
  the tags, each tag's attributes in canonical order with their value rules,
  the CSS grammar per element with the border constants, the URL rules, the
  embed providers, the elements removed with their content and the forbidden
  tags. The paste filter, `canonicalStyle` and the custom TipTap
  attributes read it. `docs/design/editor.md` §3.9 describes every member.
- `css-vectors.jsonl`: one `{element, input, output}` object per line, the
  cases that `canonicalStyle` must write exactly as the server does.

Both come from the Rust policy in `src/domain/rich_text/`. After a change
there, run this from the repository root and commit both files:

```sh
cargo loco task rich_text_manifest
```

The `Contract` CI job runs the task and fails when either file differs from
its output, or when the tag list holds a forbidden tag (editor.md §13.6).

## The site schema

The TipTap 3.32 schema of content-v1 (editor.md §4.2, §4.3):

| Module               | What it is                                                                                                                                                         |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `policy.ts`          | `policy.json` read, validated and typed (`CONTENT_V1_POLICY`); a manifest the admin does not understand fails at load with the member and the fix                  |
| `site-extensions.ts` | `siteExtensions({ policy, notify })`, the extension list of every editor                                                                                           |
| `extensions/`        | the site document, headings, lists, link, alignment, sub- and superscript, text style, tables, image and embeds, one module each, with why each differs from stock |
| `style-decls.ts`     | the raw style reader of the parse rules: every `style` through `canonicalStyle`, so a rule reads what the server stores; the checks of the one spelling            |
| `link-href.ts`       | the server's `a[href]` rule, for the link mark                                                                                                                     |
| `load-document.ts`   | `loadDocument(editor, html)`, the one way a body enters an editor                                                                                                  |

The schema takes the policy as an argument (editor.md §1.2 D6); pass
`CONTENT_V1_POLICY`. Its tests compare what it renders with `policy.json`
(`site-extensions.policy.test.ts`), so a policy change that the schema does
not follow fails there. `pins.test.ts` holds the package pins of editor.md
§4.1: every `@tiptap/*` package at one exact version, and prosemirror-view,
prosemirror-model and prosemirror-tables through `overrides` in
`package.json`, each installed once.

## Canonical styles

`css/` is `canonicalStyle(policy, tag, style)`, the admin's half of
content-v1's one spelling of every style (editor.md §3.1). The server's
grammar in `src/domain/rich_text/css/` is the other half, and both write the
output of every line of `css-vectors.jsonl` (`css/canonical-style.test.ts`).

| Module                   | What it is                                                                                                   |
| ------------------------ | ------------------------------------------------------------------------------------------------------------ |
| `css/declarations.ts`    | the declaration reader: cssparser 0.38's tokenizer and recovery rules, as `declarations.rs` uses them        |
| `css/values.ts`          | lengths in px, `em`, percentages, numbers in hundredths, colours (hex, named, `rgb()`), each in one spelling |
| `css/named-colours.ts`   | the 148 named colours of CSS Color 4                                                                         |
| `css/canonical-style.ts` | the grammar from the policy, the cascade of §3.1 rule 1, the writer of rules 2 and 5, the alphabet guard     |

## The stylesheet

`vfg-content.css` shows a body as website_frontend2 does (editor.md §11): the
reset of the admin's own styles, then website_frontend2's content rules and
those of modern-normalize that reach content-v1 (`LICENSE.modern-normalize`;
`THIRD_PARTY.md` has a row for each source). It works on any element with the
class `vfg-content`, in the editor or not, and says nothing of that element's
width. `data-vfg-viewport="phone"` on the element or around it gives the
sizes of a phone. HTML that is shown without the editor needs two things that
the reset takes off: `data-vfg-list-type` on each typed `ol`, which the editor
sets as a decoration (`extensions/site-lists.ts`), and an inline
`aspect-ratio` on each image with a `width` and a `height`, which the image's
view sets (`views/SiteImageView.tsx`). What only the editor adds is in
`../components/site-rich-text/editing-surface.css`. The preview does not use
this stylesheet (below).

## The preview

`preview/` makes the document of the body editor's „Előnézet” (editor.md §12):
a stored body as the coming site or the live one shows it, in a sandboxed
frame, because the body may not have been through the server's sanitiser yet.
`../components/site-rich-text/BodyPreview.tsx` is the tab around it, with the
buttons that choose the site and the width.

The history panel, „Előzmények”, shows an earlier version of a body with the
same renderers (editor.md §12.3), in a frame in which nothing is allowed
(`../resources/history/RichTextComparison.tsx`).

| Module                           | What it is                                                                                                                                                                                                                                                                                                               |
| -------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `preview-document.ts`            | `previewDocument(renderer, stored, host)`, the frame's `srcdoc`, without the links' addresses; `revisionDocument`, the history's, also without a font and the embeds' addresses; the sandbox of either frame and the policy of either document; `SiteRenderer`, what a public site gives; `PublicPage`, a post or a page |
| `PreviewFrame.tsx`               | the frame at a site window's width, as high as its content, measured from outside                                                                                                                                                                                                                                        |
| `RevisionFrame.tsx`              | the history's frame, with an empty sandbox and a height of its own                                                                                                                                                                                                                                                       |
| `viewport.ts`                    | a site's window, and where its text begins in a narrower container                                                                                                                                                                                                                                                       |
| `frontend2/renderer.ts`          | `frontend2Renderer`, website_frontend2 as a `SiteRenderer`                                                                                                                                                                                                                                                               |
| `frontend2/sanitize.ts`          | the site's own steps over a body (DOMPurify, the image host, the links), copied from website_frontend2                                                                                                                                                                                                                   |
| `frontend2/site.css`             | the site's own stylesheet, compiled, copied from website_frontend2 and never edited for looks                                                                                                                                                                                                                            |
| `angular/renderer.ts`            | `angularRenderers`, website_frontend, the live site, as a `SiteRenderer` for a post and one for a page                                                                                                                                                                                                                   |
| `angular/process-custom-tags.ts` | the live site's one step over a body, its lines copied byte for byte (MPL-2.0); it has no cleaning step, and throws on an image without an address                                                                                                                                                                       |
| `angular/site.css`               | the live site's stylesheet, compiled and scoped as its build does it (MPL-2.0), never edited for looks                                                                                                                                                                                                                   |

What protects the admin is the frame and its policies, never a renderer's
cleaning: the live site's has no such step.
`../../e2e/body-preview-engines.spec.ts` checks both with a hostile body in
three engines, and compares the preview's geometry with the editor's and that
of the two sites with each other. `../../e2e/revision-view-engines.spec.ts`
does the first with the history's frame.
`angular/` is a copy of a site that may be deployed again: editor.md §12.1
says when to compare it, and with what.

## The comparison of two bodies

`compare/` finds what changed between two versions of a body, for the history
panel (editor.md §12.3, "Diff"). It works on text only: nothing of a body
leaves it as markup, and `../resources/history/DiffLines.tsx` shows its result
as React text nodes. Its work has a limit that does not depend on the clock,
because a body may be megabytes long.

| Module          | What it is                                                                                                                |
| --------------- | ------------------------------------------------------------------------------------------------------------------------- |
| `body-lines.ts` | `bodyText` and `bodySource`, a body as lines of its text and of its HTML source; `isBlankBody`, whether it shows nothing  |
| `text-diff.ts`  | `diffWords` and `diffLines`, the comparison of two texts, and how far it went (`TextDiff.level`)                          |
| `diff-rows.ts`  | `diffRows`, the comparison as rows, without the unchanged lines far from a change; `firstRows`, a piece of them at a time |

## The stored-HTML serialiser

`serialize/` is `toStoredHtml(doc, { policy, document })`, the only way a
document becomes the HTML that is saved (editor.md §6). Never use
`editor.getHTML()`, which returns the engine's CSSOM spelling. The editor
input calls it as
`toStoredHtml(editor.state.doc, { policy: CONTENT_V1_POLICY, document: editor.view.dom.ownerDocument })`:
nothing is created in that document, only in the inert one `inertDocument`
makes from it, so a save never fetches an image. It remembers by its node what
each block was rendered as, so for a letter in a long body it renders one block,
not the whole body (editor.md §6, "Each block is rendered once").

| Module                        | What it is                                                                                                                                                              |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `serialize/to-stored-html.ts` | the three steps; `verbatimDocument`, which keeps the CSSOM out of prosemirror-model's rendering; `inertDocument`, the document without a browsing context it renders in |
| `serialize/whitespace.ts`     | the whitespace rule of §3.8, applied to every textblock of the document, after U+0000 is dropped                                                                        |
| `serialize/stored-tree.ts`    | the plain tree that the rendered DOM is copied into before the post-pass                                                                                                |
| `serialize/post-pass.ts`      | canonical styles, bare spans and equal neighbours, tightening (with editor.md §3.7's empty-paragraph exception, item D148), attribute order                             |
| `serialize/write-html.ts`     | the writer in html5ever 0.40.1's dialect, writing each value as an HTML parse reads it back, so the server writes the same bytes again                                  |

Its tests are editor.md §13.4's L2: `toStoredHtml(load(z)) == z` for the
canonical shapes, `J(J(x)) == J(x)` over the server's regression fixtures
(`tests/fixtures/regressions/`, which `vitest.config.ts` lets Vite read),
fast-check documents with every kind of whitespace and U+0000, the same string
as one pass over the whole document gives (`storedInOnePass`), as many rendered
elements for a letter in a long body as in a short one, and the guard that the
output never holds `rgb(` or `border-width:` and that prosemirror-model's
`style` branch is unchanged. `headless-editor.ts` is `J` itself, which
`src/test/stored-html.ts` gives the tests and `scripts/editor-corpus/` runs
over the bodies of a database (editor.md §13.4, "As built").
`normaliser-round-trip.test.ts` is the importer's editor round trip
(data-migration.md §12): `J(z) == z` for every output of the import
normaliser's fixtures (`tests/fixtures/normalise/`, which
`vitest.config.ts` lets Vite read too), the body with images without alt
text among them; it runs in Chromium, Firefox and WebKit too
(`vitest.browser.config.ts`). `structure-cases.test.ts` makes the stored form of the
legacy bodies in `tests/fixtures/structure_cases.json` (tables, paragraphs,
lists, marks and white space) with the paste filter's table step and a load;
the importer's `tests/domain/structure_cases.rs` must write the same bytes,
so a change to one of these rules changes the normaliser
(`src/domain/normalise/tables.rs`, `structure.rs` and `text_blocks.rs`) and
that file with it. `embed-cases.test.ts` makes every embed of
`tests/fixtures/embed_cases.json` with the editor's own readers, insert
commands and serialiser; the importer's `tests/domain/embed_cases.rs` must
write the same bytes, so a change to what an embed stores changes the
normaliser (`src/domain/normalise/embeds.rs`) and that file with it.
The tables have their own (`serialize/tables.test.ts`,
`tables.property.test.ts`): every canonical table is a fixed point, every
table input reaches its pinned form in one load, a span far wider than its
table loads within a size and time budget, and random tables and table HTML
are stored as fixed points with canonical cell styles and without padding
beyond their real grid.

## Tables

`extensions/site-table.ts` holds the table nodes (editor.md §4.3 rows 5-7):
the public table shape with the forced `table` and `tbody` styles and no
table view or column widths, the cell declarations as cell attributes named
after the policy's properties, read by `readCellDecls` (the `style` over the
`align`, `valign`, `bgcolor`, `width` and `height` hints, each hint left out
when the `style` declares its property) and written as one sorted style
string by `cellStyle`, and `fixTablesFully`, a plugin before
prosemirror-tables' own. It first ends every colspan that runs into a rowspan
from above before that rowspan (`collidingSpans`), because `fixTables` adds
too many cells when it fixes such a collision. In a table that `fixTables`
would pad, it then narrows every span that crosses a column in which no cell
starts (`unanchoredSpans`), so a `colspan="1000"` adds no thousand cells to
each short row. It repeats both and `fixTables` until every table is
rectangular; a table that gets cells ends at most as wide as it had cells. In a
cell, the alignment commands of `extensions/site-text-align.ts` align the
innermost cell that holds the selection.

Two of TipTap's table commands get a condition of ours there, which `can()`
answers with. `insertTable` changes nothing while cells are selected, because
it would delete their text; from a cursor in a cell it puts the table there.
`splitCell` changes nothing when the selection starts in one cell and its head
is not in the same one, because it would take the one cell and split at the
place of the other, or throw outside the table. The rule's command gets
`insertTable`'s condition too (`extensions/site-rule.ts`).

## Commands that give up

`extensions/whole-commands.ts` (editor.md §4.3 row 15) keeps a command that
cannot do its whole work from changing anything. TipTap dispatches what a
command did before it gave up, so the list shortcuts over a body with an image
made no list and lost its headings and lists. `WholeCommands` overrides the
three commands that can do this under a key or a button of the site,
`toggleList`, `setNode` and `liftListItem`, and
`wholeOrNothing` guards a chain of our own, as Tab's in a table. A command
that comes with a new version of TipTap or a new extension may need it too:
`whole-commands.test.ts` presses every shortcut but the two for sub- and
superscript over bodies of every kind and fails when one that the editor does
not take changes something. Those two do their work over text that is all in
the other script, and answer no all the same.

`editor.can()` answers for these commands from the same trial run: yes exactly
when the document would be different after the command. `answeredByTrial` of the
same module gives the same answer for a command that changes nothing when it
gives up, but says yes without looking: `toggleTextAlign`, and a table's
`deleteRow` and `deleteColumn`. The toolbar's buttons for the lists, the
headings and the alignments ask at every key press and every move of the
cursor. So that the answer comes at once with a long body selected, the
trial for `can()` leaves out the selected blocks that only repeat, whatever
their text and the look of a table's cells (`extensions/thin-selection.ts`). A
long selection of blocks that are all of different kinds is tried whole, and
takes its time. Leaving blocks out fits the lists, the headings, the
paragraph and the alignments, but no command that counts blocks, rows or cells:
the two deletes are tried on the whole document, and only while the table menu
is open. Nor does it fit a question of sizes: whether an alignment is on, so
that a press takes it off, comes from the whole document too.

## Images and embeds

The `media` group of editor.md §4.2 and §4.3 rows 8-10: atoms that live at
the top level only, each writing content-v1's one shape (§3.7).

| Module                         | What it is                                                                                                                                          |
| ------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `extensions/site-image.ts`     | `SiteImage`: `src`, `alt`, display width and ratio, upload state; parse rules ① and ②; the React node view; `insertSiteImage`                       |
| `image-attributes.ts`          | the image's attributes, the width presets 175/350/525/700, the missing-alt rule and the stored `width` and `height`                                 |
| `views/SiteImageView.tsx`      | the image in the editor: the red „Alt szöveg hiányzik” badge, the width presets, the upload state and the alt dialog                                |
| `extensions/pending-images.ts` | the uploads of one editor: `createUploadFiles`, the placeholders, how an upload ends, `pendingUploadCount` (§5.4)                                   |
| `image-file.ts`                | whether a file is an image of the four types: its type, its extension and its first bytes                                                           |
| `extensions/youtube-embed.ts`  | `YoutubeEmbed`: parse rules 70/70/65/60, the lone-URL paste rule with its notices, `insertYoutubeEmbed`                                             |
| `youtube-input.ts`             | the one reader of YouTube input (ADR 0043): links, embed addresses and embed code, the `t` and `listType` mappings, the title rule, dropped options |
| `extensions/padlet-embed.ts`   | `PadletEmbed`: parse rules, the height, `insertPadletEmbed`                                                                                         |
| `padlet-input.ts`              | the reader of Padlet's embed address                                                                                                                |
| `media-src.ts`                 | the server's `img[src]` and `iframe[src]` rules, read from `policy.json`                                                                            |
| `extensions/embed-frame.ts`    | the forced iframe attributes, the stored-style check, the wrapper readers and where media may be placed (`isMediaPlace`), which the nodes share     |
| `extensions/editor-notice.ts`  | `NotifyEditor`, how an extension asks the editor input to show an `editor.*` notice                                                                 |
| `dialogs/`                     | the YouTube and Padlet insert dialogs and the image's alt dialog                                                                                    |

`siteExtensions({ policy, notify, uploadFiles })` always holds the three
nodes; `uploadFiles` is the upload path of the image button and of dropped
files, without which a dropped file is refused; `notify` shows the editor's notices (the YouTube paste rule's, for the
dropped options of D134, a link it refuses and a link pasted where media
cannot go, and the paste filter's, below) and defaults to none. The
nodes go only where `isMediaPlace` allows (between top-level blocks or in a
top-level paragraph), so their insert commands refuse a list item, quote,
table cell or heading and `editor.can()` disables the toolbar buttons there.
The YouTube fixtures of `../../test/fixtures/youtube/` (their README says
where each comes from) feed the reader's tests and the golden files.

## Paste

`paste/` is the paste filter of editor.md §5 (ADR 0013 §3), and
`extensions/office-paste.ts` the extension that runs it on every HTML paste
and drop (§4.3 row 11). The filter is pure apart from the `DOMParser` it is
given, and never throws: `paste-filter.ts` falls back to the text alone,
with the `editor.paste.fallback` notice, should it ever fail (§5.5).

| Module                            | What it is                                                                                                                                                              |
| --------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `paste/normalize-pasted-html.ts`  | `normalizePastedHtml(html, { policy, parser })`: the steps in order, the result `{ html, source, report }`                                                              |
| `paste/paste-filter.ts`           | `filterPastedHtml`, the filter inside a `try`, and the plain-text fallback                                                                                              |
| `paste/parse-pasted-html.ts`      | step 3: the parse, without the names and ids that shadow a DOM property (`<input name="children">`), so every step can read the DOM as it is                            |
| `paste/paste-source.ts`           | step 1: Word desktop, Excel desktop, the editor's own clipboard or generic                                                                                              |
| `paste/inline-styles.ts`          | step 6: every `<style>` rule inlined by specificity and source order, then every `<style>` removed                                                                      |
| `paste/hidden-content.ts`         | step 7: hidden rows, columns and elements removed                                                                                                                       |
| `paste/paste-declarations.ts`     | step 8: the stored properties read from the CSSOM, the paste-time rounding, `white-space: normal`, the hints                                                            |
| `paste/inline-marks.ts`           | the formatting elements to content-v1 marks, element by element (step 9 per run replaces it with the Word runs)                                                         |
| `paste/pictures.ts`               | step 11, run before step 10: every outside picture removed and counted, with what held only it; the editor's own images kept (§5.3)                                     |
| `paste/paste-structure.ts`        | step 10: what goes with its content, tables, attributes, containers, embed addresses                                                                                    |
| `paste/block-break.ts`            | steps 10 and 11: the text before and after a block that they remove stays apart                                                                                         |
| `paste/media-placement.ts`        | step 11a: every image and embed in a top-level paragraph of its own, with YouTube's title rule                                                                          |
| `paste/paste-context.ts`          | what the steps share, and the report                                                                                                                                    |
| `extensions/office-paste.ts`      | `OfficePaste`: the clipboard stash, `transformPastedHTML`, the file rules and notices in `handlePaste` and `handleDrop`, and the plain-text route for embed code (D128) |
| `extensions/media-after-block.ts` | media pasted, dropped or dragged with text into a cell, list item, quote or heading, placed after the top-level block (§5.3, §5.4)                                      |
| `extensions/image-uploads.ts`     | `ImageUploads`: files dropped from disk, always consumed and handed to `uploadFiles`, and the editor's uploads and their placeholders (§5.4)                            |

The Word and Excel rules (lists, run marks relative to the base size,
border weights, General alignment) join these modules in their own slices;
until then, Word and Excel desktop HTML take the generic steps. editor.md §5.5, "As built for the generic path", says
how the modules read the steps.

Tests: each module has its own (`paste/*.test.ts`), with
`src/test/paste-invariants.ts`, a P-paste check against `policy.json`
separate from the filter's steps (it shares the editor's value readers; the
server's P0 oracle re-checks the golden outputs independently).
`paste/degrade-safely.test.ts` pastes the fixtures of
`../../test/fixtures/paste/` (synthetic Google, LibreOffice, Safari and
web-page shapes) and `../../test/fixtures/third_party/roosterjs/` (Excel and
Word for the web, MIT), and random clipboard HTML
(`src/test/paste-arbitrary.ts`), through the whole paste path, and asserts
only invariants (editor.md §13.5). Every `paste/*.test.ts` and
`extensions/office-paste.test.ts` run under jsdom with `npm test` and in
Chromium, Firefox and WebKit with `npm run test:browser`
(`vitest.browser.config.ts`; install the browsers first with
`npx playwright install --with-deps chromium firefox webkit`).
jsdom builds no style sheet for a `DOMParser` document, so there step 6
reads each `<style>` through a constructed `CSSStyleSheet` of its text
(`paste/inline-styles.ts`).

## The golden files (P2 and P3)

`e1-golden.test.ts`, part of `npm test`, writes `J(x)` for every editor
fixture to `tests/fixtures/e1/` at the repository root (editor.md §13.6):
the server's regression fixtures, the canonical bodies and tables, the table
inputs, the canonical images and embeds and their inputs, the command
fixtures of `src/test/editor-fixtures.ts`, the YouTube fixtures of
`../../test/fixtures/youtube/` and the paste fixtures pasted as HTML, named
as `src/test/golden-e1.ts` says. The server's `tests/rich_text/golden.rs`
asserts that the sanitiser stores each file unchanged and removes nothing
from it. The `Contract` CI job runs `npm run test:e1` and fails when a file
differs from the committed one, so after a change here run `npm test` and
commit what it wrote there. A slice that adds an editor feature adds it to
`editor-fixtures.ts` (or a group of its own in `golden-e1.ts`), and a paste
fixture goes to `../../test/fixtures/paste/`, which the `paste-` group
reads, so the server checks what it writes.
