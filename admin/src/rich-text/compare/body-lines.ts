/**
 * A stored body as lines of plain text, for the history panel's comparison
 * (editor.md §12.3, "Diff"): the text that a reader sees, one line for each
 * paragraph, and the HTML source, one line for each block with its tags.
 *
 * The body is read on an inert document, in which no script runs and no image
 * loads, and only text leaves this module: nothing of the body is ever put
 * into the admin's page (editor.md §12.2).
 */

/**
 * The elements of content-v1 that stand on lines of their own, as the browser
 * writes their names. The others are parts of a line of text. An embed is one
 * of these: the sites show it as a box, and its tag is long.
 */
const BLOCKS = [
  "P",
  "H1",
  "H2",
  "H3",
  "H4",
  "HR",
  "BLOCKQUOTE",
  "UL",
  "OL",
  "LI",
  "TABLE",
  "TBODY",
  "TR",
  "TD",
  "TH",
  "IFRAME",
]

/** {@link BLOCKS} for a quick look at one element. */
const BLOCK_NAMES: ReadonlySet<string> = new Set(BLOCKS)

/** Finds one of {@link BLOCKS} inside an element. */
const ANY_BLOCK = BLOCKS.join(", ")

/**
 * The blocks that have no text. What stands between an embed's tags is never
 * shown.
 */
const WITHOUT_TEXT: ReadonlySet<string> = new Set(["HR", "IFRAME"])

/** Finds what a body can show without a text. */
const SHOWN_WITHOUT_TEXT = "img, iframe, hr, table"

/** White space that HTML shows as one space; not the one that never breaks. */
const COLLAPSED = /[ \t\n\f\r]+/g

/** How much further in than a block its content stands in the source. */
const INDENT = "  "

/**
 * The most elements of a body that is written as lines. Writing costs time for
 * each of them, and a body of the longest length that the server takes can be
 * hundreds of thousands of empty paragraphs. No real body is near this many.
 */
export const MAX_ELEMENTS = 20_000

/**
 * Parses a body into a document of its own, in which nothing runs.
 *
 * @param html - the body's HTML.
 * @param host - the admin's own document, for its window's parser. The body
 *   never goes into it.
 * @returns the element that holds the body. It throws for a document without
 *   a window.
 */
function parsedBody(html: string, host: Document): Element {
  if (host.defaultView === null) {
    throw new TypeError("A body is read with the parser of an open window.")
  }
  return new host.defaultView.DOMParser().parseFromString(html, "text/html")
    .body
}

/**
 * Whether a body shows nothing: no text, no image, no embed, no rule and no
 * table. An empty paragraph is such a body.
 *
 * @param html - the body's HTML.
 * @param host - the admin's own document, for its window's parser.
 * @returns whether it does.
 */
export function isBlankBody(html: string, host: Document): boolean {
  const body = parsedBody(html, host)
  return (
    (body.textContent ?? "").trim() === "" &&
    body.querySelector(SHOWN_WITHOUT_TEXT) === null
  )
}

/**
 * Writes the text that a reader of a body sees.
 *
 * @param html - the body's HTML; `""` has no line.
 * @param host - the admin's own document, for its window's parser.
 * @returns a line for each paragraph, heading, list item and table cell, and
 *   one more after each line break, each with a line's end; `undefined` for a
 *   body of more than {@link MAX_ELEMENTS} elements.
 */
export function bodyText(html: string, host: Document): string | undefined {
  const body = parsedBody(html, host)
  return isTooBig(body) ? undefined : ended(textLines(body))
}

/**
 * Writes the HTML source of a body so that it can be read.
 *
 * @param html - the body's HTML; `""` has no line.
 * @param host - the admin's own document, for its window's parser.
 * @returns a line for each block, further in with each block around it, and
 *   one more after each line break, each with a line's end. White space that
 *   HTML does not show is left out. `undefined` for a body of more than
 *   {@link MAX_ELEMENTS} elements.
 */
export function bodySource(html: string, host: Document): string | undefined {
  const body = parsedBody(html, host)
  return isTooBig(body) ? undefined : ended(sourceLines(body, ""))
}

/**
 * Whether a body has too many elements to be written as lines.
 *
 * @param body - the body.
 * @returns whether it has more than {@link MAX_ELEMENTS}.
 */
function isTooBig(body: Element): boolean {
  return body.getElementsByTagName("*").length > MAX_ELEMENTS
}

/**
 * Writes lines as one text.
 *
 * @param lines - the lines.
 * @returns the text; every line has its end.
 */
function ended(lines: readonly string[]): string {
  return lines.map((line) => `${line}\n`).join("")
}

/**
 * Whether a node stands on lines of its own: a block, or an element with a
 * block somewhere in it, such as a link around a paragraph.
 *
 * @param node - the node.
 * @returns whether it does.
 */
function isBlock(node: Node): node is Element {
  return (
    node.nodeType === node.ELEMENT_NODE &&
    (BLOCK_NAMES.has(node.nodeName) || hasBlock(node as Element))
  )
}

/**
 * Whether a block is somewhere in an element.
 *
 * @param element - the element.
 * @returns whether one is.
 */
function hasBlock(element: Element): boolean {
  return (
    element.firstElementChild !== null &&
    element.querySelector(ANY_BLOCK) !== null
  )
}

/** A block, or the nodes between two blocks. */
type Piece =
  | { readonly block: Element; readonly run?: never }
  | { readonly block?: never; readonly run: Node[] }

/**
 * Splits an element's children into the blocks and the runs between them.
 *
 * @param parent - the element.
 * @returns the blocks and the runs in order.
 */
function pieces(parent: Element): readonly Piece[] {
  const result: Piece[] = []
  for (const node of parent.childNodes) {
    const run = result.at(-1)?.run
    if (isBlock(node)) {
      result.push({ block: node })
    } else if (run === undefined) {
      result.push({ run: [node] })
    } else {
      run.push(node)
    }
  }
  return result
}

/**
 * Writes the text of an element that has blocks in it.
 *
 * @param parent - the element.
 * @returns the lines. An empty paragraph is an empty line, as on the site;
 *   the white space between two blocks is none.
 */
function textLines(parent: Element): readonly string[] {
  return pieces(parent).flatMap(({ block, run }): readonly string[] => {
    if (block === undefined) {
      const text = run.map(inlineText).join("")
      return text.trim() === "" ? [] : shownLines(text)
    }
    return WITHOUT_TEXT.has(block.nodeName)
      ? []
      : hasBlock(block)
        ? textLines(block)
        : shownLines(inlineText(block))
  })
}

/**
 * Writes the text of something inside a line.
 *
 * @param node - a text or an element.
 * @returns the text, with a line's end for each line break; an image has no
 *   text.
 */
function inlineText(node: Node): string {
  return node.nodeName === "BR"
    ? "\n"
    : node.nodeType === node.TEXT_NODE
      ? (node.nodeValue ?? "").replace(COLLAPSED, " ")
      : [...node.childNodes].map(inlineText).join("")
}

/**
 * Cuts the text of one paragraph into the lines that a reader sees.
 *
 * @param text - the text, of {@link inlineText}.
 * @returns the lines, at least one. A line break at the very end starts none.
 */
function shownLines(text: string): readonly string[] {
  return text
    .replace(/\n *$/, "")
    .split("\n")
    .map((line) => line.replace(/ {2,}/g, " ").replace(/^ | $/g, ""))
}

/**
 * Writes the source of an element that has blocks in it.
 *
 * The browser writes every tag and every text, so that no rule of HTML is
 * repeated here.
 *
 * @param parent - the element.
 * @param indent - what stands before each line.
 * @returns the lines. A block without another block in it is one line, and
 *   one more after each line break.
 */
function sourceLines(parent: Element, indent: string): readonly string[] {
  return pieces(parent).flatMap(({ block, run }): readonly string[] => {
    if (block === undefined) {
      const box = parent.ownerDocument.createElement("div")
      for (const node of run) {
        box.append(node.cloneNode(true))
      }
      const html = box.innerHTML
      return html.trim() === "" ? [] : brokenLines(html, indent)
    }
    if (!hasBlock(block)) {
      return brokenLines(block.outerHTML, indent)
    }
    const [open, close] = tagsOf(block)
    return [
      `${indent}${open}`,
      ...sourceLines(block, `${indent}${INDENT}`),
      `${indent}${close}`,
    ]
  })
}

/**
 * Writes the tags of an element without its content.
 *
 * @param element - the element.
 * @returns the opening and the closing tag.
 */
function tagsOf(element: Element): readonly [string, string] {
  const close = `</${element.localName}>`
  const empty = (element.cloneNode(false) as Element).outerHTML
  return [empty.slice(0, -close.length).replace(COLLAPSED, " "), close]
}

/**
 * Cuts the source of a paragraph after each of its line breaks.
 *
 * @param html - the source.
 * @param indent - what stands before the first line; the others stand further
 *   in.
 * @returns the lines.
 */
function brokenLines(html: string, indent: string): readonly string[] {
  return html
    .replace(COLLAPSED, " ")
    .trim()
    .split(/(?<=<br>)(?!$)/)
    .map((line, place) => `${indent}${place === 0 ? "" : INDENT}${line}`)
}
