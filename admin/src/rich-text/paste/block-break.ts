/**
 * The break that a block makes between the text before and after it, kept
 * when the paste filter removes a block that shows nothing.
 *
 * In `<div>Egy.<figure><img></figure>Kettő.</div>` the two sentences are on
 * lines of their own only because of the `figure`. Step 11 removes it with
 * its picture (`pictures.ts`, editor.md §5.3), and step 10 drops a container
 * that holds nothing (`paste-structure.ts`); either would leave
 * „Egy.Kettő.”. {@link keepBlockBreak} parts them first.
 */

/**
 * Block containers outside content-v1. Step 10 unwraps them, each run of
 * inline content in them becoming a paragraph.
 */
export const BLOCK_CONTAINERS: ReadonlySet<string> = new Set([
  "div",
  "center",
  "section",
  "article",
  "aside",
  "header",
  "footer",
  "main",
  "nav",
  "address",
  "figure",
  "figcaption",
  "details",
  "summary",
  "dl",
  "dt",
  "dd",
  "pre",
  "fieldset",
  "legend",
  "form",
  "hgroup",
  "search",
])

/** Blocks in which loose inline content ends up as paragraphs of its own. */
const HOLDS_PARAGRAPHS: ReadonlySet<string> = new Set([
  ...BLOCK_CONTAINERS,
  "body",
  "blockquote",
  "li",
  "td",
  "th",
])

/** Every element that starts and ends a line of its own. */
const BLOCKS: ReadonlySet<string> = new Set([
  ...HOLDS_PARAGRAPHS,
  "p",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "ul",
  "ol",
  "menu",
  "dir",
  "table",
  "caption",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "hr",
])

/** {@link BLOCKS} as a selector. */
const BLOCK_SELECTOR = [...BLOCKS].join(", ")

/** The node types this module tells apart. */
const ELEMENT_NODE = 1
const TEXT_NODE = 3

/** Whitespace as a reader sees it, U+00A0 included. */
const BLANK = /^[\t\n\f\r \u00a0]*$/

/**
 * Whether a text shows nothing: only ASCII whitespace and U+00A0, which
 * Word and browsers put into empty paragraphs.
 *
 * @param text - the text.
 */
export function isBlankText(text: string): boolean {
  return BLANK.test(text)
}

/**
 * Whether a node is a block element.
 *
 * @param node - a node of the clipboard document, at any step.
 */
export function isBlock(node: Node): boolean {
  return (
    node.nodeType === ELEMENT_NODE && BLOCKS.has((node as Element).localName)
  )
}

/**
 * Whether text stands beside a block, on the line that would join the
 * block's other side without it: no other block and no `br` in between.
 * Images and embeds are passed over, because step 11a moves them away.
 *
 * @param block - the block.
 * @param side - the side to look at.
 * @param isSkipped - whether a later step removes a tag with its content.
 */
function hasTextBeside(
  block: Element,
  side: "before" | "after",
  isSkipped: (tag: string) => boolean
): boolean {
  const [sibling, nearest] =
    side === "before"
      ? (["previousSibling", "lastChild"] as const)
      : (["nextSibling", "firstChild"] as const)
  let node: Node = block
  for (;;) {
    while (node[sibling] === null) {
      const parent = node.parentElement
      if (parent === null || isBlock(parent)) {
        return false
      }
      node = parent
    }
    node = node[sibling]!
    // Into an inline element, as far as the end that faces the block.
    for (;;) {
      if (node.nodeType === TEXT_NODE) {
        if (!isBlankText(node.textContent ?? "")) {
          return true
        }
        break
      }
      if (node.nodeType !== ELEMENT_NODE) {
        break
      }
      const tag = (node as Element).localName
      if (tag === "br" || isBlock(node)) {
        return false
      }
      const child: Node | null = node[nearest]
      if (child === null || isSkipped(tag)) {
        break
      }
      node = child
    }
  }
}

/**
 * Keeps the text before a block apart from the text after it, when only the
 * block parts them. Call it just before the block is removed.
 *
 * Where loose text becomes paragraphs (a container, cell, list item, quote
 * or the body) the text before the block is wrapped in a paragraph.
 * Elsewhere (a heading, or inside an inline element, whose line may start
 * before it) a paragraph would break more than the block did, so a `br` goes
 * in the block's place.
 *
 * @param block - the block that is about to go.
 * @param isSkipped - whether a later step removes a tag with its content, so
 *   that its text is no text. Default: none, as in step 10, whose first pass
 *   has removed them.
 */
export function keepBlockBreak(
  block: Element,
  isSkipped: (tag: string) => boolean = () => false
): void {
  if (
    !hasTextBeside(block, "before", isSkipped) ||
    !hasTextBeside(block, "after", isSkipped)
  ) {
    return
  }
  const document = block.ownerDocument
  const run: Node[] = []
  for (
    let node = block.previousSibling;
    node !== null && !isBlock(node);
    node = node.previousSibling
  ) {
    run.push(node)
  }
  if (
    HOLDS_PARAGRAPHS.has(block.parentElement?.localName ?? "") &&
    // A paragraph cannot hold the blocks of an inline element in the run.
    !run.some(
      (node) =>
        node.nodeType === ELEMENT_NODE &&
        (node as Element).querySelector(BLOCK_SELECTOR) !== null
    )
  ) {
    const paragraph = document.createElement("p")
    paragraph.append(...run.reverse())
    block.before(paragraph)
  } else {
    block.before(document.createElement("br"))
  }
}
