# Normaliser fixtures

Before-and-after fixtures for the import normaliser (data-migration.md §7.1,
§7.4, §12; `src/domain/normalise/`). The runner is
`tests/normalise/fixtures.rs`.

Each fixture is a pair:

- `<name>.html`: a legacy body, read as bytes (a trailing newline is part of
  it);
- `<name>.out.html`: what `normalise` must write for it.

The name starts with the step it shows: `n0-` (the parse: character
references, tag case, line ends), `n1-` (the oEmbed wrappers), `n2-` (the
bare iframes: YouTube, padlet and other services), `n3-` (`<center>`), `n4-`
(the inline `data:` images: a picture that becomes a file, and the 1×1 pixel
that a paste left, which is removed), `n5-` (legacy
presentational markup: the block rules (`p[align]`, `table[align]`, `h5` and
`h6`, the italic `h2`, `p[lang]`) and the inline marks), `n5b-` (the
content-v1 layout, so far its image and embed rules: the canonical image
paragraph, the float, the legacy height, and the place of the images and the
embeds), `n6-` (the dead
host's links), `n7-` (the sanitiser: one fixture per planned N7 rule, named
after it, `n7-` and the rule's name with `-` for `_`, and one whose removals
no step plans), `n8-` (the serialisation: only five character references
left, double-quoted attributes, void tags without a slash), `n9-` (a
content-v1 body, which comes out unchanged), or `alt-` (images without alt
text, which are reported, never changed).

The runner normalises every input as the importer normalises the body of post
91, so an `n4-` output names files in `/storage/uploads/posts/91/`, and it
pins the size of the pictures that each `n4-` pair plans.

For every pair the runner checks that the output equals `<name>.out.html`,
that normalising `<name>.out.html` again returns it with no rule hit and no
unplanned removal (P4), that the step of the name fired, that the text a
reader reads is the same in both files (V5(c), compared as search text, but
for the address that N1 or N2 writes as the text of a link whose wrapper or
iframe showed none, listed in the runner's `INSERTED_LINK_TEXT`), and
that `<name>.out.html` is the sanitiser's fixed point too (N9). Since N7 runs
in the normaliser, every output is content-v1. A fixture from which N7
removes something that no step planned is listed in the runner's
`UNPLANNED`, with the later step that will plan it or why no step does;
every other fixture must have no unplanned removal. An image wider than
2000 px is one of them: N5b keeps the legacy width for N7 to drop, so the
import stops on the body until a policy change raises the bound or an
`N7-accept` entry lets the width go (editor.md §16 item 5). The runner also
pins the N7 counts of each `n7-` fixture: its own rule, and the locked
markup that a legacy table or link gets beside it.

The `.out.html` files are also the bodies that the admin's editor round trip
(ADR 0013 §10, editor.md §13.4) loads and saves, so each one is written in
the editor's stored form wherever the steps in place allow it. An output
that the editor would still change is listed in the runner's
`NOT_YET_EDITOR_FORM` with the step that will settle it, and the runner
fails on an unlisted output with a line feed, tab or form feed in its text,
which the editor's whitespace rule (editor.md §3.8) never leaves.

The admin's suite loads the `n1-`, `n2-`, `n4-`, `n5b-` and `alt-` outputs into the
editor and asserts that it saves each byte for byte
(`admin/src/rich-text/normaliser-round-trip.test.ts`, data-migration.md
§12); the other outputs join that test with N5b's structure rules
(normaliser-tables).
An output of these steps is therefore written in the editor's stored form:
canonical tables and links in the input, and no white space left beside a
moved image or embed, which only N5b's whitespace rule removes. That the
embeds are the ones the editor itself writes, and not only ones that it
keeps, is the work of `tests/fixtures/embed_cases.json`, whose cases both
suites make (`tests/domain/embed_cases.rs`,
`admin/src/rich-text/embed-cases.test.ts`).

Some inputs hold `\r\n` line ends on purpose (`n0-upper-case-markup`,
`n3-center-around-embed`, listed in the runner's `CRLF_INPUTS`).
`.gitattributes` turns off line-end conversion for the inputs here, and the
runner fails if one of those loses its `\r\n`.

## Adding a fixture

- Every rule a later slice adds (N5b's structure rules) gets at least one
  pair here, with its step as the prefix. The runner pins the exact hits of
  each `n1-`, `n2-` and `n4-` pair, fails on one that it does not list, and
  fails when an N1, N2 or N4 rule has no pair. It pins the exact hits of each
  `n5-` pair of the inline marks, fails when another `n5-` pair hits an
  inline-mark rule without being listed there, and fails when an
  inline-mark rule has no pair. It pins the exact hits of every `n5b-` pair
  as well, fails on an `n5b-` pair it does not list, and fails when an N5b
  rule has no pair. A new N7 rule gets its own `n7-` pair, named after it,
  which the runner requires.
- Write the input by hand in the legacy form: CKEditor 4's named character
  references, upper-case tags typed in source mode, `\r\n` line ends.
  Fixtures are invented markup, never copied from production content
  (`CLAUDE.md`, public-safety rules): video ids, board keys and tracking
  parameters too. The picture of an `n4-` pair is made for it, a few pixels
  in size.
- Write the expected output from data-migration.md §7.1 and §7.4 and
  editor.md §3 and §9, not by copying whatever the normaliser printed.

## When an expected output changes

Later steps change these outputs, and the admin round trip must expect
them to:

- N5b gives the two tables of `n5-table-align` the content-v1 table shape
  (no table width, the locked `border-collapse`, `max-width` and `tbody`
  declarations, which N7 already adds), and drops the table width, which N7
  now drops unplanned (`UNPLANNED`);
- N5b's whitespace rule removes the line feeds left between the blocks of
  `n3-center-around-embed`, and the one after the `<br>` inside the
  paragraph of `n0-upper-case-markup` (`NOT_YET_EDITOR_FORM`).

The PR that makes such a change updates the `.out.html` files in the same
PR, removes the fixtures it settles from `UNPLANNED` or
`NOT_YET_EDITOR_FORM`, and says why in its body.
