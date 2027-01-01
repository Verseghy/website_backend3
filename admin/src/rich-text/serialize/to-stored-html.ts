/**
 * `toStoredHtml`: the stored-HTML serialiser (editor.md §6, ADR 0013 §2),
 * the only way the editor turns a document into the string it saves.
 *
 * It never uses `editor.getHTML()`, which returns the engine's CSSOM
 * re-serialisation (`rgb()` colours, grouped `border-width`) and differs
 * between browsers and jsdom. Instead, in three steps:
 *
 * 1. **Verbatim DOM serialiser.** The placeholders of image uploads are left
 *    out ({@link storedDocument}), and the whitespace rule of §3.8 is applied
 *    to the textblocks, which also drops U+0000 (`whitespace.ts`),
 *    then prosemirror-model's `DOMSerializer` renders it with a document
 *    whose elements have no `style` property ({@link verbatimDocument}),
 *    in an inert document ({@link inertDocument}), and the result is copied
 *    into a plain tree (`stored-tree.ts`).
 * 2. **Post-pass** (`post-pass.ts`): canonical styles, bare spans and equal
 *    neighbours, tightening, attribute order.
 * 3. **Writer** (`write-html.ts`): html5ever's dialect, so the server writes
 *    the same bytes again (§3.8).
 *
 * Each block is rendered once. The editor serialises the document again and
 * again while somebody types (§4.5), and a letter changes one text block and
 * the blocks around it: ProseMirror makes new nodes for those and keeps every
 * other node as it is. So what steps 1 and 2 made of a block is remembered with
 * its node ({@link storedBlock}), and only the new nodes go through them: their
 * work for a letter does not grow with the body (§14, R9). Step 3 writes the
 * whole string each time, which takes a few milliseconds for a long body.
 *
 * The result is a fixed point: for every document `d`,
 * `toStoredHtml(load(toStoredHtml(d))) == toStoredHtml(d)`, where `load` is
 * `loadDocument` (editor.md §6 P-fix, §13.4).
 */
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { DOMSerializer, Fragment } from "@tiptap/pm/model"

import { SITE_IMAGE_NODE } from "../image-attributes"
import type { RichTextPolicy } from "../policy"
import { postPass, tighten } from "./post-pass"
import type { StoredNode } from "./stored-tree"
import { treeFromDom } from "./stored-tree"
import { normalizeWhitespace } from "./whitespace"
import { writeHtml } from "./write-html"

/** What {@link toStoredHtml} needs besides the document. */
export interface StoredHtmlOptions {
  /** The content-v1 policy: pass `CONTENT_V1_POLICY` (editor.md §1.2 D6). */
  readonly policy: RichTextPolicy
  /**
   * A DOM document: the editor's own (`editor.view.dom.ownerDocument`), or
   * jsdom's under Node. Nothing is created in it: the rendered nodes are
   * created in the inert document that {@link inertDocument} makes from it
   * once, so a save never fetches an image.
   */
  readonly document: Document
}

/** The inert document made from each live one, created once and reused. */
const INERT_DOCUMENTS = new WeakMap<Document, Document>()

/**
 * An inert document made from `document`: created on the first call with
 * `implementation.createHTMLDocument("")` and returned again on every later
 * call for the same document.
 *
 * The serialiser renders into it rather than into the page's document
 * (editor.md §6 step 1). In a browser, an `img` of the page's document
 * starts fetching as soon as its `src` is set, attached or not, so every
 * throttled save (§4.5) would request the body's images again. A document
 * made by `createHTMLDocument` has no browsing context, so nothing created
 * in it loads anything; prosemirror-view parses pasted HTML in such a
 * document for the same reason (prosemirror-view@1.42.7:src/clipboard.ts,
 * `detachedDoc`). Creating it once also keeps each save cheap.
 *
 * @param document - a DOM document, live or inert.
 * @returns the inert document for it.
 */
export function inertDocument(document: Document): Document {
  let inert = INERT_DOCUMENTS.get(document)
  if (inert === undefined) {
    inert = document.implementation.createHTMLDocument("")
    INERT_DOCUMENTS.set(document, inert)
  }
  return inert
}

/**
 * Hides an element's own `style` property, so prosemirror-model writes the
 * `style` attribute with `setAttribute`, verbatim.
 */
function withoutStyleProperty<T extends Element>(created: T): T {
  Object.defineProperty(created, "style", {
    value: undefined,
    configurable: true,
  })
  return created
}

/**
 * A document whose elements have no `style` property (editor.md §6 step 1).
 *
 * prosemirror-model 1.25.12's `renderSpec` assigns a `style` attribute
 * through the CSSOM (`dom.style.cssText = value`) when the element has a
 * `style` property, and with `setAttribute` otherwise
 * (prosemirror-model@1.25.12:src/to_dom.ts). The CSSOM would re-spell the
 * value in the engine's own way, so every element this document creates
 * has that property shadowed with `undefined`. This relies on a
 * prosemirror-model internal: the version is pinned (editor.md §4.1), and
 * `to-stored-html.test.ts` fails if the branch changes.
 *
 * @param document - the DOM document that creates the nodes.
 * @returns a stand-in with the four factory methods prosemirror-model uses.
 */
export function verbatimDocument(document: Document): Document {
  return {
    createElement: (tag: string) =>
      withoutStyleProperty(document.createElement(tag)),
    createElementNS: (namespace: string | null, tag: string) =>
      withoutStyleProperty(document.createElementNS(namespace, tag)),
    createTextNode: (data: string) => document.createTextNode(data),
    createDocumentFragment: () => document.createDocumentFragment(),
  } as unknown as Document
}

/**
 * The part of a document that a save stores: everything but the images
 * without an address, which are the placeholders of uploads that are running
 * or have failed (editor.md §5.4). The server would take such an `img` out of
 * the body and leave its empty paragraph behind.
 *
 * @param doc - the editor's document.
 * @returns `doc` itself when it has no placeholder. A document of nothing else
 *   gives one empty paragraph, as an empty editor has.
 */
export function storedDocument(doc: ProseMirrorNode): ProseMirrorNode {
  const kept: ProseMirrorNode[] = []
  // Media are at the top level only (editor.md §4.2).
  doc.forEach((node) => {
    if (node.type.name !== SITE_IMAGE_NODE || node.attrs.src !== null) {
      kept.push(node)
    }
  })
  if (kept.length === doc.childCount) {
    return doc
  }
  return doc.copy(
    Fragment.from(
      kept.length > 0 ? kept : doc.type.schema.nodes.paragraph.create()
    )
  )
}

/**
 * The size up to which a block that holds others is rendered whole, in
 * ProseMirror's positions (a letter is one). To render each small list, quote
 * and table row block by block would save a letter next to nothing, and would
 * make the first pass over a body slower, when it is opened.
 */
export const RENDERED_WHOLE = 1000

/**
 * The blocks that were rendered, by their nodes, as the post-pass leaves them:
 * the top-level ones, and those of a list or a table that is longer than
 * {@link RENDERED_WHOLE}.
 */
type RenderedBlocks = WeakMap<ProseMirrorNode, readonly StoredNode[]>

/**
 * The rendered blocks of each policy. A node never changes, and what becomes of
 * it depends on nothing but the node and the policy; the DOM document only
 * makes the elements. An entry goes with its node.
 */
const RENDERED = new WeakMap<RichTextPolicy, RenderedBlocks>()

/**
 * Puts blocks into an element that was rendered without them: into the
 * innermost one, such as the `tbody` of a `table`.
 */
function withBlocks(
  node: StoredNode,
  blocks: readonly StoredNode[]
): StoredNode {
  if (node.kind === "text") {
    return node
  }
  const [inner] = node.children
  return {
    ...node,
    children: inner === undefined ? blocks : [withBlocks(inner, blocks)],
  }
}

/**
 * One block of a document in the stored tree, steps 1 and 2 of the module
 * documentation: a text block, a leaf and a small block go through them whole.
 * A long block that holds others, a list or a table for example, goes through
 * them empty, and then gets what became of its blocks. What is left is to
 * tighten it around them: every other step of the post-pass looks at one
 * element at a time, or joins only what stands inside one text block.
 *
 * @param block - the block's node.
 * @param policy - the content-v1 policy.
 * @param document - the {@link verbatimDocument} that the nodes are made in.
 * @param known - the blocks that were rendered already, to which it is added.
 * @returns the same as a pass over the whole document makes of it.
 */
function storedBlock(
  block: ProseMirrorNode,
  policy: RichTextPolicy,
  document: Document,
  known: RenderedBlocks
): readonly StoredNode[] {
  const before = known.get(block)
  if (before !== undefined) {
    return before
  }
  const inParts = !block.isTextblock && block.content.size > RENDERED_WHOLE
  const rendered = DOMSerializer.fromSchema(block.type.schema).serializeNode(
    inParts ? block.copy(Fragment.empty) : normalizeWhitespace(block),
    { document }
  )
  let tree: readonly StoredNode[] = postPass(treeFromDom([rendered]), policy)
  if (inParts) {
    const blocks = block.children.flatMap((child) =>
      storedBlock(child, policy, document, known)
    )
    tree = tree.map((node) => {
      const whole = withBlocks(node, blocks)
      return whole.kind === "text" ? whole : tighten(whole, policy)
    })
  }
  known.set(block, tree)
  return tree
}

/**
 * The stored HTML of a document (editor.md §6).
 *
 * @param doc - the editor's document, built with `siteExtensions`.
 * @param options - the policy and the DOM document; see
 *   {@link StoredHtmlOptions}.
 * @returns content-v1 HTML in html5ever's dialect. A document of one empty
 *   paragraph is `<p></p>`, as the server stores it, not `""`.
 * @throws {TypeError} when `doc` is not a ProseMirror document, an option
 *   is missing, or `options.document` cannot create an inert document, with
 *   what to pass instead.
 */
export function toStoredHtml(
  doc: ProseMirrorNode,
  options: StoredHtmlOptions
): string {
  if (
    typeof doc !== "object" ||
    doc === null ||
    typeof doc.type?.schema !== "object" ||
    doc.type !== doc.type.schema.topNodeType
  ) {
    throw new TypeError(
      "toStoredHtml: doc must be the editor's document (editor.state.doc), the top node of its schema."
    )
  }
  if (typeof options !== "object" || options === null || !options.policy) {
    throw new TypeError(
      "toStoredHtml: options.policy is required; pass CONTENT_V1_POLICY from admin/src/rich-text/policy.ts."
    )
  }
  if (
    typeof options.document?.implementation?.createHTMLDocument !== "function"
  ) {
    throw new TypeError(
      "toStoredHtml: options.document must be a DOM document, such as editor.view.dom.ownerDocument."
    )
  }
  const { policy } = options
  const known: RenderedBlocks = RENDERED.get(policy) ?? new WeakMap()
  RENDERED.set(policy, known)
  const document = verbatimDocument(inertDocument(options.document))
  return writeHtml(
    storedDocument(doc).children.flatMap((block) =>
      storedBlock(block, policy, document, known)
    )
  )
}
