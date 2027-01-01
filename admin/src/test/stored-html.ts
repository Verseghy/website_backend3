/**
 * Test support for the stored-HTML serialiser (`src/rich-text/serialize/`).
 *
 * - {@link storedHtmlHarness} is editor.md's `J` (§6, §13.4) in the test's
 *   document: `src/rich-text/headless-editor.ts`, which the check over the
 *   site's own bodies uses too (`scripts/editor-corpus/`).
 * - {@link regressionFixtures} reads the server's sanitiser regression
 *   fixtures (`tests/fixtures/regressions/`, editor.md §13.6): every input
 *   and the sanitiser's output for it, so the admin's L2 tests run over the
 *   same bodies as the server's (§13.4, "Over every committed fixture").
 * - {@link normaliserOutputs} reads the outputs of the import normaliser's
 *   fixtures (`tests/fixtures/normalise/*.out.html`), the bodies of the
 *   editor round trip of data-migration.md §12 (§13.4, "The importer's
 *   fixtures").
 * - {@link storedInOnePass} writes a document without remembering anything of
 *   it, which the serialiser must equal however much it remembers.
 * - {@link withText} types into one text block of a document.
 * - {@link reparse} parses HTML the way the server's sanitiser does (a
 *   fragment in a `div`) and copies it into the stored tree.
 */
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { DOMSerializer } from "@tiptap/pm/model"
import { Transform } from "@tiptap/pm/transform"

import type { HeadlessEditor } from "@/rich-text/headless-editor"
import { headlessEditor } from "@/rich-text/headless-editor"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { postPass } from "@/rich-text/serialize/post-pass"
import type { StoredNode } from "@/rich-text/serialize/stored-tree"
import { treeFromDom } from "@/rich-text/serialize/stored-tree"
import {
  inertDocument,
  storedDocument,
  verbatimDocument,
} from "@/rich-text/serialize/to-stored-html"
import { normalizeWhitespace } from "@/rich-text/serialize/whitespace"
import { writeHtml } from "@/rich-text/serialize/write-html"

/** A headless editor that loads and saves bodies. */
export type StoredHtmlHarness = HeadlessEditor

/**
 * A headless editor with the site schema, for `J`, in the test's document.
 *
 * @returns the harness; call `destroy` when the test is done.
 */
export function storedHtmlHarness(): StoredHtmlHarness {
  return headlessEditor(document)
}

/**
 * The stored HTML of a document, each step of editor.md §6 run over the whole
 * of it. `toStoredHtml` goes block by block and remembers the blocks; this is
 * what it must write all the same.
 *
 * @param doc - a document of the site schema.
 * @returns its stored HTML.
 */
export function storedInOnePass(doc: ProseMirrorNode): string {
  const rendered = DOMSerializer.fromSchema(doc.type.schema).serializeFragment(
    normalizeWhitespace(storedDocument(doc)).content,
    { document: verbatimDocument(inertDocument(document)) }
  )
  return writeHtml(
    postPass(treeFromDom(rendered.childNodes), CONTENT_V1_POLICY)
  )
}

/**
 * Puts text at the start of one of a document's text blocks, as typing does:
 * every other block stays the same node.
 *
 * @param doc - the document.
 * @param text - the text. One longer than `RENDERED_WHOLE` makes the serialiser
 *   render the lists, quotes and cells around the block in parts.
 * @param which - the block, counted from 0 and round again after the last one.
 *   Default: the one in the middle.
 * @returns the new document, or `doc` when it has no text block.
 */
export function withText(
  doc: ProseMirrorNode,
  text: string,
  which?: number
): ProseMirrorNode {
  const starts: number[] = []
  doc.descendants((node, position) => {
    if (node.isTextblock) {
      starts.push(position + 1)
    }
  })
  if (starts.length === 0) {
    return doc
  }
  const start = starts[(which ?? starts.length >> 1) % starts.length]
  return new Transform(doc).insert(start, doc.type.schema.text(text)).doc
}

/** One sanitiser regression fixture. */
export interface RegressionFixture {
  /** The fixture's name, the file name without `.html`. */
  readonly name: string
  /** The input, as bytes read as UTF-8. */
  readonly input: string
  /** The sanitiser's output for it. */
  readonly output: string
}

/**
 * The server's regression fixtures, inputs and outputs, by path. Vite reads
 * them at transform time, so this works in every test environment (jsdom
 * has no `file:` module URL for `node:fs`).
 */
const REGRESSION_FILES = import.meta.glob<string>(
  "../../../tests/fixtures/regressions/*.html",
  { query: "?raw", import: "default", eager: true }
)

/** Every regression fixture, in file-name order. */
export function regressionFixtures(): RegressionFixture[] {
  const fixtures = Object.keys(REGRESSION_FILES)
    .filter((path) => path.endsWith(".out.html"))
    .sort()
    .map((path) => {
      const base = path.slice(0, -".out.html".length)
      return {
        name: base.slice(base.lastIndexOf("/") + 1),
        input: REGRESSION_FILES[`${base}.html`],
        output: REGRESSION_FILES[path],
      }
    })
  if (fixtures.length === 0) {
    throw new Error(
      "regressionFixtures: no fixture found under tests/fixtures/regressions/; the admin tests read the server's fixtures from there."
    )
  }
  return fixtures
}

/** One output of the import normaliser's fixtures. */
export interface NormaliserOutput {
  /** The fixture's name, the file name without `.out.html`. */
  readonly name: string
  /** What the normaliser writes for the fixture's input, read as UTF-8. */
  readonly html: string
}

/**
 * The import normaliser's fixture outputs, by path, read by Vite at
 * transform time like {@link REGRESSION_FILES}.
 */
const NORMALISER_FILES = import.meta.glob<string>(
  "../../../tests/fixtures/normalise/*.out.html",
  { query: "?raw", import: "default", eager: true }
)

/**
 * Every output of the import normaliser's fixtures, in file-name order
 * (`tests/fixtures/normalise/README.md` says what each name shows).
 *
 * @returns the outputs.
 * @throws {Error} when no output is found, so the round trip cannot pass
 *   by reading nothing.
 */
export function normaliserOutputs(): NormaliserOutput[] {
  const outputs = Object.keys(NORMALISER_FILES)
    .sort()
    .map((path) => {
      const file = path.slice(path.lastIndexOf("/") + 1)
      return {
        name: file.slice(0, -".out.html".length),
        html: NORMALISER_FILES[path],
      }
    })
  if (outputs.length === 0) {
    throw new Error(
      "normaliserOutputs: no fixture output found under tests/fixtures/normalise/; the editor round trip reads the server's normaliser fixtures from there."
    )
  }
  return outputs
}

/**
 * Parses an HTML fragment in a `div`, as the server's sanitiser does
 * (ammonia's fragment parse), into the stored tree.
 *
 * @param html - the fragment.
 */
export function reparse(html: string): StoredNode[] {
  const container = document.createElement("div")
  container.innerHTML = html
  return treeFromDom(container.childNodes)
}
