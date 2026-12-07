/**
 * Step 11 of the paste filter (editor.md §5.2, §5.3; ADR 0013 §4): which
 * pictures a paste may keep.
 *
 * - **From an outside source** (Word, Excel, a web page, any generic
 *   source) every picture is removed and counted, whatever its address:
 *   `img` (Word's `<![if !vml]>` fallback among them), `picture`, an inline
 *   `svg`, `object`, `embed` and VML's `v:imagedata`. Nothing is uploaded,
 *   fetched or decoded, and neither the `src` nor the `alt` of a removed
 *   picture is kept: Word's hold file paths and user names.
 * - **From the editor's own clipboard** an `img` whose `src` passes the
 *   server's image rule (§3.6) is kept and counted; every other picture in
 *   that HTML goes like an outside one. A page that forges the editor's
 *   marker therefore gains nothing: what it keeps is already a file of the
 *   media library.
 *
 * What held only pictures goes with them, so no empty link or paragraph is
 * left (§5.3): a paragraph, heading, quote or block container is removed,
 * and an inline element is unwrapped, so the space or line break it held
 * beside the picture still separates the words around it. "Only pictures"
 * ignores whitespace, U+00A0 and `br`. Text before and after a removed
 * block stays apart (`block-break.ts`). A table cell and a list item keep
 * their place and are left empty; a paste in which nothing else is left is
 * consumed by the paste extension (`fileRules` in `office-paste.ts`).
 *
 * The step runs after step 7, so a picture the source hid (a tracking
 * pixel) is not counted, and before step 10, which removes `svg`, `object`,
 * `embed` and `v:*` without counting them. A count is of elements: live VML
 * beside its fallback `img` counts twice, which the one notice per paste
 * does not show.
 */
import { imageSrc } from "../media-src"
import { BLOCK_CONTAINERS, isBlankText, keepBlockBreak } from "./block-break"
import type { PasteContext } from "./paste-context"
import { removedWithContent } from "./paste-structure"

/** The elements that are pictures; one inside another counts once. */
const PICTURES: ReadonlySet<string> = new Set([
  "img",
  "picture",
  "svg",
  "object",
  "embed",
  "v:imagedata",
])

/**
 * Elements whose children the source page did not show: an `img` in a
 * `noscript` (a lazy loader's copy) or in the fallback content of a `video`
 * is no picture that the staff member saw go missing. Step 10 removes them
 * whole.
 */
const NOT_SHOWN: ReadonlySet<string> = new Set([
  "noscript",
  "noembed",
  "noframes",
  "video",
  "audio",
  "canvas",
])

/** Blocks that are removed when they held only pictures. */
const REMOVED_WHEN_EMPTY: ReadonlySet<string> = new Set([
  ...BLOCK_CONTAINERS,
  "p",
  "h1",
  "h2",
  "h3",
  "h4",
  "h5",
  "h6",
  "blockquote",
  "caption",
])

/** Elements that keep their place, and so count as content of what holds them. */
const KEEP_THEIR_PLACE: ReadonlySet<string> = new Set([
  "td",
  "th",
  "li",
  "table",
  "thead",
  "tbody",
  "tfoot",
  "tr",
  "ul",
  "ol",
  "menu",
  "dir",
])

/** Elements that show something without holding text. */
const SHOWN: ReadonlySet<string> = new Set(["iframe", "hr"])

/**
 * The pictures below `root` that the source showed, in document order, none
 * inside another.
 *
 * It reads one list of every element and walks no `children`: a `form`
 * answers `form.children` with its control of that name
 * (`<select name="children">`), and the pictures beside it would stay.
 */
function picturesBelow(root: Element): Element[] {
  const found: Element[] = []
  // The last picture or unshown element; what it holds follows it directly.
  let outer: Element | null = null
  for (const element of root.querySelectorAll("*")) {
    if (outer?.contains(element)) {
      continue
    }
    if (PICTURES.has(element.localName)) {
      found.push(element)
      outer = element
    } else if (NOT_SHOWN.has(element.localName)) {
      outer = element
    }
  }
  return found
}

/**
 * Whether an element shows nothing but whitespace and line breaks, with the
 * text of elements that step 10 removes whole (`script`, …) left out.
 *
 * @param root - the element.
 * @param isRemoved - whether step 10 removes a tag with its content.
 */
function showsNothing(
  root: Element,
  isRemoved: (tag: string) => boolean
): boolean {
  const pending: Node[] = [...root.childNodes]
  while (pending.length > 0) {
    const node = pending.pop()!
    if (node.nodeType === node.TEXT_NODE) {
      if (!isBlankText(node.textContent ?? "")) {
        return false
      }
    } else if (node.nodeType === node.ELEMENT_NODE) {
      const tag = (node as Element).localName
      if (
        SHOWN.has(tag) ||
        KEEP_THEIR_PLACE.has(tag) ||
        // Only a picture the paste keeps is still in the tree here.
        tag === "img"
      ) {
        return false
      }
      if (!isRemoved(tag)) {
        pending.push(...node.childNodes)
      }
    }
  }
  return true
}

/**
 * Removes the pictures a paste may not keep (editor.md §5.3) and what held
 * only them.
 *
 * Every ancestor of a removed picture is checked once, the innermost first,
 * so `n` elements nested `d` deep cost at most about `n × d` node visits,
 * like step 10.
 *
 * @param root - the clipboard document's body, after step 7; changed in
 *   place.
 * @param context - the paste: its source decides, and its report receives
 *   the counts.
 */
export function removePictures(root: Element, context: PasteContext): void {
  const { policy, source, report } = context
  const emptied = new Set<Element>()
  for (const picture of picturesBelow(root)) {
    if (
      source === "internal" &&
      picture.localName === "img" &&
      imageSrc(picture.getAttribute("src") ?? "", policy.urls) !== null
    ) {
      report.picturesKept += 1
      continue
    }
    for (
      let holder = picture.parentElement;
      holder !== null && holder !== root && !emptied.has(holder);
      holder = holder.parentElement
    ) {
      emptied.add(holder)
    }
    picture.remove()
    report.picturesRemoved += 1
  }
  if (emptied.size === 0) {
    return
  }
  const isRemoved = removedWithContent(policy)
  // Document order is pre-order, so backwards visits the innermost first.
  for (const holder of [...root.querySelectorAll("*")].reverse()) {
    if (
      !emptied.has(holder) ||
      KEEP_THEIR_PLACE.has(holder.localName) ||
      !showsNothing(holder, isRemoved)
    ) {
      continue
    }
    if (REMOVED_WHEN_EMPTY.has(holder.localName)) {
      keepBlockBreak(holder, isRemoved)
      holder.remove()
    } else {
      holder.replaceWith(...holder.childNodes)
    }
  }
}
