/**
 * The load-time loss guard of the body editor, `noLegacyLoss` (editor.md
 * §4.5): what a save would lose of the body that the editor loaded.
 *
 * The editor stores its canonical form of every body it loads, `J(x)`
 * (editor.md §6). For a body that the editor wrote, that is the body itself
 * (P-fix), but a body that never went through the editor (a row that was
 * not imported, one written through the API, a revision's display copy that
 * „Visszaállítás erre a változatra” loads, editor.md §12.4) may hold what
 * the site schema cannot represent, and the editor would drop it without a
 * word on the next save. So the input compares the inventory of the loaded
 * body with the inventory of its canonical form, and names each fact that
 * the canonical form lacks; the save of a changed body is then blocked
 * (`SiteRichTextInput`).
 *
 * The inventory is the one of the server's golden test
 * (`tests/rich_text/golden.rs`, editor.md §13.6 P3): elements by tag,
 * attributes by tag and name, and style properties by tag and property, as
 * each `style` attribute writes them, from a parse of the body as a
 * fragment in a `div`, as the sanitiser and the public sites parse it.
 *
 * "Apart from the documented one-time normalisations" (§4.5): the
 * serialiser changes some shapes on every first save, by design, without
 * losing what a reader sees. These are not counted as losses:
 *
 * - **Tightening** (§3.7): a lone paragraph of a `td`, `th`, `blockquote`
 *   or `li` is stored without its `<p>`, and a lone cell paragraph's
 *   `text-align` moves to the cell. So `<p>` is never counted, and a lost
 *   `p[style]` with its `text-align` only beyond what the cells gained.
 * - **Equal neighbours and bare spans** (§6 step 2.2): two neighbouring
 *   marks of one kind and attributes become one (`<strong>a</strong>
 *   <strong>b</strong>`), and a `span` without a stored declaration goes. So
 *   the marks (`a`, `em`, `s`, `span`, `strong`, `sub`, `sup`, `u`), their
 *   attributes and their style properties count as lost only when none is
 *   left at all.
 * - **Table spans** (§4.3 row 5): a `colspan` or `rowspan` that runs past
 *   the table or into another cell is narrowed, so the editor keeps every
 *   table rectangular. Those two attributes are never counted. A table is
 *   one `tbody` (§3.7, "Table"), so the `tbody` of a table with several
 *   counts like a mark.
 * - **What shows nothing** is not counted, on either side: a table, a row,
 *   a `tbody` or a mark (`a`, `strong`, ...) without content (text that is
 *   not white space, an image, a rule, a line break or an embed with an
 *   address), which the site schema cannot hold, and an embed whose address
 *   the sanitiser refused, with the marker of its paragraph: the
 *   maintainer chose to remove such an iframe entirely (research:
 *   DECISIONS R69 (D326)), and until the sanitiser does, the editor's save
 *   does it.
 *
 * Every other fact is counted: an image, an embed, a table, a row, a cell,
 * a list, a list item, a heading, a quote, a rule or a line break fewer, or
 * any attribute or style property of them, is a loss.
 */

/** What kind of thing a fact counts. */
export type FactKind = "element" | "attribute" | "property"

/** One fact of an inventory, as the server's golden test counts them. */
export interface InventoryFact {
  /** An element, an attribute of one, or a style property of one. */
  readonly kind: FactKind
  /** The element's tag name, lower case. */
  readonly tag: string
  /** The attribute's or the property's name; `null` for an element. */
  readonly name: string | null
}

/** How many times each fact occurs in a body, by {@link factKey}. */
export type Inventory = ReadonlyMap<
  string,
  { readonly fact: InventoryFact; readonly count: number }
>

/** A fact that a save would lose, with how many of it. */
export interface LostFact extends InventoryFact {
  /** How many fewer the canonical form holds (at least 1). */
  readonly count: number
}

/**
 * The marks that the serialiser merges with an equal neighbour (§6 step
 * 2.2): `serialize/post-pass.ts`'s `MARK_ELEMENTS`, repeated here so that
 * the guard does not change when the serialiser does without a review.
 */
const MERGED_MARKS: ReadonlySet<string> = new Set([
  "a",
  "em",
  "s",
  "span",
  "strong",
  "sub",
  "sup",
  "u",
])

/**
 * What counts like a mark, present or not, beside {@link MERGED_MARKS}: the
 * editor writes one `tbody` per table (§3.7, "Table").
 */
const ONE_PER_TABLE: ReadonlySet<string> = new Set(["tbody"])

/**
 * The elements that are not counted when they show nothing: those that the
 * site schema cannot hold empty, so a load drops them.
 */
const DROPPED_WHEN_EMPTY: ReadonlySet<string> = new Set([
  ...MERGED_MARKS,
  "table",
  "tbody",
  "tr",
])

/** What makes an element show something besides its text. */
const VISIBLE_CONTENT = "img, hr, br, iframe[src]"

/** The markers of an embed's paragraph (§3.7, "YouTube", "Padlet"). */
const EMBED_MARKERS: ReadonlySet<string> = new Set([
  "data-youtube-video",
  "data-padlet-embed",
])

/** The cells, which take a tightened paragraph's alignment (§3.7). */
const CELLS: readonly string[] = ["td", "th"]

/** The table spans that the editor narrows (§4.3 row 5). */
const SPANS: ReadonlySet<string> = new Set(["colspan", "rowspan"])

/**
 * The key of a fact in an {@link Inventory}.
 *
 * @param fact - the fact.
 * @returns `e:<tag>`, `a:<tag>:<name>` or `p:<tag>:<name>`.
 */
export function factKey(fact: InventoryFact): string {
  return fact.kind === "element"
    ? `e:${fact.tag}`
    : `${fact.kind === "attribute" ? "a" : "p"}:${fact.tag}:${fact.name ?? ""}`
}

/**
 * Counts one fact.
 *
 * @param facts - the inventory being built.
 * @param fact - the fact.
 */
function count(
  facts: Map<string, { fact: InventoryFact; count: number }>,
  fact: InventoryFact
): void {
  const key = factKey(fact)
  const entry = facts.get(key)
  if (entry === undefined) {
    facts.set(key, { fact, count: 1 })
  } else {
    entry.count += 1
  }
}

/**
 * Whether an element is left out of an inventory because it shows nothing
 * (see the module documentation).
 *
 * @param element - an element of the parsed body.
 * @returns `true` for an iframe without an address, and for an element of
 *   {@link DROPPED_WHEN_EMPTY} without text that is not white space and
 *   without an image, a rule, a line break or an embed with an address.
 */
function showsNothing(element: Element): boolean {
  const tag = element.localName
  if (tag === "iframe") {
    return !element.hasAttribute("src")
  }
  return (
    DROPPED_WHEN_EMPTY.has(tag) &&
    (element.textContent ?? "").trim() === "" &&
    element.querySelector(VISIBLE_CONTENT) === null
  )
}

/**
 * Whether a paragraph holds an embed with an address, so that its marker
 * counts.
 *
 * @param paragraph - a `p` with an embed marker.
 * @returns `true` when an iframe with a `src` is inside it.
 */
function holdsEmbed(paragraph: Element): boolean {
  return paragraph.querySelector("iframe[src]") !== null
}

/**
 * The inventory of a body.
 *
 * @param html - the body, content-v1 HTML or any other.
 * @param document - a DOM document to parse in: the parse happens in an
 *   inert document made from it (`implementation.createHTMLDocument`), with
 *   no browsing context, so nothing in the body loads or runs.
 * @returns how many times each element, attribute and style property
 *   occurs, the `div` the fragment is parsed in and what shows nothing
 *   (`showsNothing`) left out.
 * @throws {TypeError} when `html` is not a string or `document` cannot
 *   create a document.
 */
export function inventoryOf(html: string, document: Document): Inventory {
  if (typeof html !== "string") {
    throw new TypeError(
      `inventoryOf: html must be the body as a string, not ${typeof html}.`
    )
  }
  if (typeof document?.implementation?.createHTMLDocument !== "function") {
    throw new TypeError(
      "inventoryOf: document must be a DOM document, such as editor.view.dom.ownerDocument."
    )
  }
  const container = document.implementation
    .createHTMLDocument("")
    .createElement("div")
  // innerHTML parses a fragment in the context of the `div`, as ammonia
  // does; the document has no browsing context, so nothing loads.
  container.innerHTML = html
  const facts = new Map<string, { fact: InventoryFact; count: number }>()
  for (const element of container.querySelectorAll("*")) {
    if (showsNothing(element)) {
      continue
    }
    const tag = element.localName
    count(facts, { kind: "element", tag, name: null })
    for (const { name, value } of element.attributes) {
      if (tag === "p" && EMBED_MARKERS.has(name) && !holdsEmbed(element)) {
        continue
      }
      count(facts, { kind: "attribute", tag, name })
      if (name === "style") {
        // The names before each `:`, as the server's inventory reads them.
        for (const declaration of value.split(";")) {
          const colon = declaration.indexOf(":")
          if (colon >= 0) {
            const property = declaration.slice(0, colon).trim()
            count(facts, { kind: "property", tag, name: property })
          }
        }
      }
    }
  }
  return facts
}

/**
 * How many of a fact an inventory holds.
 *
 * @param inventory - the inventory.
 * @param fact - the fact.
 * @returns the count, 0 when it has none.
 */
function countOf(inventory: Inventory, fact: InventoryFact): number {
  return inventory.get(factKey(fact))?.count ?? 0
}

/**
 * How many cell alignments the canonical form gained: the most `p[style]
 * text-align` that tightening may have moved to a cell.
 */
function gainedCellAlignments(loaded: Inventory, canonical: Inventory): number {
  let gained = 0
  for (const tag of CELLS) {
    const fact: InventoryFact = { kind: "property", tag, name: "text-align" }
    gained += Math.max(0, countOf(canonical, fact) - countOf(loaded, fact))
  }
  return gained
}

/**
 * What the canonical form of a body lacks of the body, apart from the
 * documented one-time normalisations (see the module documentation).
 *
 * @param loaded - the inventory of the body the editor loaded.
 * @param canonical - the inventory of what the editor stores for it,
 *   `toStoredHtml` right after `loadDocument`.
 * @returns each lost fact with how many fewer, in the order of the loaded
 *   body's first occurrence of each; empty when nothing is lost.
 */
export function lostFacts(loaded: Inventory, canonical: Inventory): LostFact[] {
  const movedAlignments = gainedCellAlignments(loaded, canonical)
  const lost: LostFact[] = []
  for (const { fact, count: had } of loaded.values()) {
    const kept = countOf(canonical, fact)
    if (kept >= had) {
      continue
    }
    if (fact.kind === "element" && fact.tag === "p") {
      continue
    }
    if (fact.kind === "attribute" && SPANS.has(fact.name ?? "")) {
      continue
    }
    if (MERGED_MARKS.has(fact.tag) || ONE_PER_TABLE.has(fact.tag)) {
      // Merged with a neighbour or a bare span: a loss only when none is left.
      if (kept === 0) {
        lost.push({ ...fact, count: had })
      }
      continue
    }
    if (
      fact.tag === "p" &&
      ((fact.kind === "attribute" && fact.name === "style") ||
        (fact.kind === "property" && fact.name === "text-align"))
    ) {
      const missing = had - kept - movedAlignments
      if (missing > 0) {
        lost.push({ ...fact, count: missing })
      }
      continue
    }
    lost.push({ ...fact, count: had - kept })
  }
  return lost
}

/**
 * What a save would lose of a loaded body.
 *
 * @param loadedHtml - the body the editor loaded.
 * @param canonicalHtml - what the editor stores for it.
 * @param document - a DOM document for the parse ({@link inventoryOf}).
 * @returns the lost facts ({@link lostFacts}); empty for equal bodies
 *   without parsing them.
 */
export function legacyLoss(
  loadedHtml: string,
  canonicalHtml: string,
  document: Document
): LostFact[] {
  if (loadedHtml === canonicalHtml) {
    return []
  }
  return lostFacts(
    inventoryOf(loadedHtml, document),
    inventoryOf(canonicalHtml, document)
  )
}

/**
 * A lost fact as a reader names it: `<iframe>`, `img[title]` or
 * `td[style] padding`, the server's spelling (`tests/rich_text/golden.rs`).
 * The banner shows it beside the Hungarian sentence in HTML's own spelling:
 * these are markup, not words to translate, and the banner sends the editor
 * to the site's operator, who reads them (editor.md §4.5, "As built").
 *
 * @param fact - the fact.
 * @returns its name.
 */
export function factLabel(fact: InventoryFact): string {
  switch (fact.kind) {
    case "element":
      return `<${fact.tag}>`
    case "attribute":
      return `${fact.tag}[${fact.name ?? ""}]`
    case "property":
      return `${fact.tag}[style] ${fact.name ?? ""}`
  }
}
