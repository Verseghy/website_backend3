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
content-v1 layout: the canonical image paragraph, the float, the legacy
height, and the place of the images and the embeds; the tables; and the
structure, which is the paragraphs, the lists, the marks, the empty links and
the white space), `n6-` (the dead
host's links), `n7-` (the sanitiser: one fixture per planned N7 rule, named
after it, `n7-` and the rule's name with `-` for `_`, and three whose
removals no step plans, two of them for the words beside a removed element, a
refused picture or frame, or a control), `n8-` (the serialisation: only five
character references left, double-quoted attributes, void tags without a
slash), `n9-` (a content-v1 body, which comes out unchanged), or `alt-`
(images without alt text, which are reported, never changed).

The runner normalises every input as the importer normalises the body of post
91, so an `n4-` output names files in `/storage/uploads/posts/91/`, and it
pins the size of the pictures that each `n4-` pair plans.

For every pair the runner checks that the output equals `<name>.out.html`,
that normalising `<name>.out.html` again returns it with no rule hit and no
unplanned removal (P4), that the step of the name fired, that the text a
reader reads is the same in both files (V5(c), compared as search text, but
for the address that N1 or N2 writes as the text of a link whose wrapper or
iframe showed none, listed in the runner's `INSERTED_LINK_TEXT`, and for the
space between two words that only a picture, a frame or a control parted
which the import removed or moved, listed in its `PARTED_WORDS`), and
that `<name>.out.html` is the sanitiser's fixed point too (N9). Since N7 runs
in the normaliser, every output is content-v1. A fixture from which N7
removes something that no step planned is listed in the runner's
`UNPLANNED`, with the later step that will plan it or why no step does;
every other fixture must have no unplanned removal. An image wider than
2000 px is one of them: N5b keeps the legacy width for N7 to drop, so the
import stops on the body until a policy change raises the bound or an
`N7-accept` entry lets the width go (editor.md §16 item 5). The attributes
of `n5b-attributes-for-review` are others: the elements that carry them
leave the body, and N7 still lists each once (D146, D168). The runner also
pins the N7 counts of each `n7-` fixture: its own rule, and the locked
markup that a legacy table or link gets beside it.

The `.out.html` files are also the bodies that the admin's editor round trip
(ADR 0013 §10, editor.md §13.4) loads and saves, so each one is written in
the editor's stored form. The runner fails on an output with a line feed, tab
or form feed in its text, which the editor's whitespace rule (editor.md §3.8)
never leaves.

`tests/normalise/legacy_markup.rs` counts the legacy markup of check V6
(data-migration.md §10) in every `.out.html` with the import's own counters,
and there is none; every form of it occurs in some input.

The admin's suite loads every output into the editor and asserts that it
saves each byte for byte
(`admin/src/rich-text/normaliser-round-trip.test.ts`, data-migration.md
§12). That the embeds are the ones the editor itself writes, and not only
ones that it keeps, is the work of `tests/fixtures/embed_cases.json`, whose
cases both suites make (`tests/domain/embed_cases.rs`,
`admin/src/rich-text/embed-cases.test.ts`). `tests/fixtures/structure_cases.json`
does the same for the tables, the paragraphs, the lists, the marks and the
white space (`tests/domain/structure_cases.rs`,
`admin/src/rich-text/structure-cases.test.ts`): a rule of N5b that the editor
has too gets a case there as well.

Some inputs hold `\r\n` line ends on purpose (`n0-upper-case-markup`,
`n3-center-around-embed`, listed in the runner's `CRLF_INPUTS`).
`.gitattributes` turns off line-end conversion for the inputs here, and the
runner fails if one of those loses its `\r\n`.

## Adding a fixture

- Every rule a later slice adds gets at least one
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

The PR that changes an expected output updates the `.out.html` file, removes
a fixture that it settles from `UNPLANNED`, and says why in its body.
