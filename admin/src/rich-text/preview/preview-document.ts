/**
 * The document of the frame that shows a body (editor.md §12): the stored
 * HTML as one public site shows it, with the rules that keep it apart from the
 * admin. The body editor's preview ({@link previewDocument}) and the history
 * panel ({@link revisionDocument}) have it made by the same steps.
 *
 * Why it is a document of its own: the site's stylesheet needs the site's own
 * page around it, down to the font size of its `<html>` and a window of the
 * site's width, and the body may be one that nobody has cleaned yet. The
 * editor may have pasted it a moment ago, and only a save sends it through
 * the server's sanitiser. So it is never put into the admin's page
 * (editor.md §1.2, D5).
 *
 * How it is kept apart, from the outside in (editor.md §12.2):
 *   1. the frame's sandbox, {@link PREVIEW_SANDBOX}: no script, no form, no
 *      window that a page opens, no way to move the admin's page. The history
 *      panel's, {@link REVISION_SANDBOX}, also gives the document an origin
 *      of its own, so that not even the admin can look into it;
 *   2. the admin's Content-Security-Policy, which a `srcdoc` document
 *      inherits (ADR 0023 §6): images, styles and fonts from the admin's own
 *      address only, frames from the embed providers only. The Vite dev
 *      server sends none, so only a built admin has this one;
 *   3. the document's own policy, {@link PREVIEW_CSP} or
 *      {@link REVISION_CSP};
 *   4. links without an address ({@link takeAddresses}): the sandbox stops a
 *      plain click on a link, but not the browser's own "open in a new tab";
 *   5. the site's own cleaning, if it has one, which its {@link SiteRenderer}
 *      does. The live site's has no such step (`angular/renderer.ts`), so
 *      the four before it have to be enough.
 */

/**
 * The sandbox of the preview's frame. `allow-same-origin` lets the admin
 * measure the frame's document. Never add `allow-scripts` to it: a script in
 * a frame that has both can take the sandbox off (editor.md §12.2).
 */
export const PREVIEW_SANDBOX = "allow-same-origin"

/** The policy that the frame's document sets for itself (editor.md §12.2). */
export const PREVIEW_CSP = "script-src 'none'; object-src 'none'"

/**
 * The sandbox of the history panel's frame: nothing is allowed. The document
 * gets an origin that nothing else has, so the admin cannot measure it
 * (`RevisionFrame.tsx`). Never add a token to it (editor.md §12.3).
 */
export const REVISION_SANDBOX = ""

/**
 * The policy that a version's document sets for itself: the preview's, and no
 * frame in it either. {@link revisionDocument} takes the embeds' addresses off
 * already; this holds should one stay.
 */
export const REVISION_CSP = `${PREVIEW_CSP}; frame-src 'none'`

/** Finds the element around the whole page, whose height is the frame's. */
export const PREVIEW_PAGE = "[data-preview-page]"

/**
 * The room above and below the body, which the site's page fills with its
 * title and footer. `flow-root` keeps the first and the last margin inside
 * the element, so that its height is the whole page's.
 */
const PAGE_STYLES = `${PREVIEW_PAGE} { display: flow-root; padding-block: 20px; }`

/**
 * The start of a version's `<body>`: a stop of the Tab key, so that the arrow
 * keys can scroll the document. In Chromium the Tab key passes over a frame
 * that has nothing to stop at, whatever the `tabindex` of the frame itself.
 */
const FOCUSED_BODY = '<body tabindex="0">'

/**
 * What a version's document adds to the site's styles.
 *
 * - An embed without its address shows nothing. The grey is what is left of
 *   it: its place and its size.
 * - The ring that shows where the Tab key stopped is drawn around what is seen
 *   of the page, not around the page, whose ends may be far away.
 */
const REVISION_STYLES =
  " iframe { background: #dcdcdc; }" +
  " body:focus-visible { outline: none; }" +
  " body:focus-visible::before { content: ''; position: fixed; inset: 0; z-index: 1; outline: 3px solid #1d4ed8; outline-offset: -3px; pointer-events: none; }"

/** The page of a public site that a body stands on: a post's, or a page's. */
export type PublicPage = "post" | "page"

/** How one public site shows a stored body. */
export interface SiteRenderer {
  /** The site's stylesheet, as text. */
  readonly styles: string
  /**
   * The site's own steps over a body.
   *
   * @param stored - the stored HTML.
   * @param host - the admin's own document, for the parser of its window and
   *   for its origin, which serves the images under `/storage` (ADR 0015
   *   §3). The body never goes into it: a renderer works on the parser's
   *   documents, in which nothing runs and nothing is fetched.
   * @returns the HTML of the site's page around and with the body.
   */
  readonly render: (stored: string, host: Document) => string
}

/**
 * Takes the address off every link, so that nothing in the preview leads
 * anywhere, and takes away what would give a link one later.
 *
 * Why: the preview says that links do not open. In a frame without
 * `allow-popups` a plain click opens nothing, but in Chromium and Firefox a
 * middle click, or a click with Ctrl or Shift, is the browser's own command
 * and opens the address in a new tab, outside the sandbox. A root-relative
 * address would even open on the admin's host, not on the site's. Without an
 * address there is nothing to open, by the mouse, the keyboard or the
 * context menu. The site styles `a`, not `a:link`, so a link looks the same.
 *
 * @param root - what holds the links, in an inert document. An `a` that had
 *   an address keeps the role of a link, one that is disabled, for a screen
 *   reader.
 * @param ofEmbeds - whether what is embedded loses its address too, so that
 *   it asks no other host for anything. The Tab key then passes over what is
 *   left of it.
 * @returns whether there was anything to take.
 */
function takeAddresses(root: ParentNode, ofEmbeds: boolean): boolean {
  // Every element, not only `a`: an `area`, a link of an SVG (`xlink:href`)
  // and, in Firefox and WebKit, any MathML element lead somewhere too.
  const links = [...root.querySelectorAll("[*|href]")]
  for (const link of links) {
    link.removeAttribute("href")
    link.removeAttribute("xlink:href")
    if (link.localName === "a") {
      link.setAttribute("role", "link")
      link.setAttribute("aria-disabled", "true")
    }
  }
  // A frame's own document, whose links the search above does not reach. No
  // policy stops it: `frame-src` is not asked about a `srcdoc`.
  const documents = [...root.querySelectorAll("[srcdoc]")]
  for (const frame of documents) {
    frame.removeAttribute("srcdoc")
  }
  // The search does not enter a template either, and the parser of the
  // frame's document makes a shadow root, which is shown, of one with this
  // attribute. A site shows none: there, `innerHTML` leaves it a template.
  const shadows = [...root.querySelectorAll("[shadowrootmode]")]
  for (const template of shadows) {
    template.removeAttribute("shadowrootmode")
  }
  // An animation of an SVG gives the link around it an address, without a
  // script. The name may have a prefix, as in `xlink:href`.
  const animations = [...root.querySelectorAll("[attributeName]")].filter(
    (animation) =>
      /href\s*$/i.test(animation.getAttribute("attributeName") ?? "")
  )
  for (const animation of animations) {
    animation.remove()
  }
  const embeds = ofEmbeds
    ? [...root.querySelectorAll("iframe[src], embed[src], object[data]")]
    : []
  for (const embed of embeds) {
    embed.removeAttribute("src")
    embed.removeAttribute("data")
    embed.setAttribute("tabindex", "-1")
  }
  return [links, documents, shadows, animations, embeds].some(
    ({ length }) => length > 0
  )
}

/**
 * How often the addresses are taken off a page before it is given up. Once is
 * enough for any page that says the same when it is written down and read
 * again, as every body of the server or the editor does.
 */
const ROUNDS = 5

/** What the preview's document and a version's do not share. */
interface FrameRules {
  /** The document's own policy. */
  readonly policy: string
  /** Rules after the site's. */
  readonly styles: string
  /** The start tag of its body. */
  readonly bodyTag: string
  /** Whether what is embedded in the body loses its address. */
  readonly takesEmbeds: boolean
}

/**
 * Makes a frame's document.
 *
 * The addresses are taken off here and not in a renderer, so that it holds
 * for every site. It is done in a tree, but the frame gets text and reads it
 * again, and hostile HTML can say something else then: a form in a form, for
 * one, cannot be written down, and without it a text further on may turn into
 * elements, a link among them. So the text is read here as the frame will
 * read it, and is used only when nothing in it has an address.
 *
 * @param renderer - the site.
 * @param stored - the stored HTML.
 * @param host - the admin's own document (see {@link SiteRenderer.render}).
 * @param rules - see {@link FrameRules}.
 * @returns the document, for the frame's `srcdoc`. It throws on a body that
 *   the site's own steps throw on, and on one that has an address again after
 *   each of the {@link ROUNDS}.
 */
function frameDocument(
  renderer: SiteRenderer,
  stored: string,
  host: Document,
  { policy, styles, bodyTag, takesEmbeds }: FrameRules
): string {
  // Inert: it has no window, so nothing in it runs or loads. Both trees stand
  // beside the document's own, not in it. There, an element's `name` could
  // hide a function of the document, and Firefox would read a `<style>`: the
  // frame's, whose text is the same, would then get what it read there, which
  // is without the fonts.
  const inert = host.implementation.createHTMLDocument("")
  let page = renderer.render(stored, host)
  for (let round = 0; round < ROUNDS; round += 1) {
    const tree = inert.createElement("div")
    tree.innerHTML = page
    takeAddresses(tree, takesEmbeds)
    page = tree.innerHTML
    // The policy comes first: it holds only for what stands after it.
    const html =
      '<!DOCTYPE html><html lang="hu"><head><meta charset="utf-8">' +
      `<meta http-equiv="Content-Security-Policy" content="${policy}">` +
      `<style>${renderer.styles}</style><style>${PAGE_STYLES}${styles}</style></head>` +
      `${bodyTag}<div data-preview-page>${page}</div></body></html>`
    const read = inert.createElement("html")
    read.innerHTML = html
    if (!takeAddresses(read, takesEmbeds)) {
      return html
    }
  }
  throw new Error("The body still has an address each time that it is read.")
}

/**
 * Makes the document of the body editor's preview, whose frame has
 * {@link PREVIEW_SANDBOX}.
 *
 * @param renderer - the site.
 * @param stored - the stored HTML, which the server's sanitiser may not have
 *   seen yet.
 * @param host - the admin's own document (see {@link SiteRenderer.render}).
 * @returns the document, for the frame's `srcdoc`. It throws on a body that
 *   the site's own steps throw on, and on one that has an address each time
 *   that it is read.
 */
export function previewDocument(
  renderer: SiteRenderer,
  stored: string,
  host: Document
): string {
  return frameDocument(renderer, stored, host, {
    policy: PREVIEW_CSP,
    styles: "",
    bodyTag: "<body>",
    takesEmbeds: false,
  })
}

/** The rules of a stylesheet that load a font. They hold no other braces. */
const FONT_FACES = /@font-face\s*\{[^}]*\}/g

/**
 * Makes the document of one version of a body in the history panel, whose
 * frame has {@link REVISION_SANDBOX}: the preview's, with three differences.
 *
 * - **No font of the site.** A document whose origin is its own asks for a
 *   font as another site would, and Chromium and Firefox use one only if the
 *   server allows that with a CORS header, which `/admin` never sends
 *   (ADR 0014). Each would log an error for every font, so the site's
 *   `@font-face` rules are left out, in WebKit too, which would load them:
 *   the text then has the next font of the site's own list. The images of
 *   `/storage` load in every engine.
 * - **No embed's address.** A player does not play in the frame, but its page
 *   would still be asked for at another host, for every version that somebody
 *   looks at. Without the address its box stays, in the size that it has.
 * - **A stop of the Tab key**, its `<body>`, because this frame is not as high
 *   as its content.
 *
 * @param renderer - the site.
 * @param stored - the server's display copy of the stored HTML.
 * @param host - the admin's own document (see {@link SiteRenderer.render}).
 * @returns the document, for the frame's `srcdoc`. It throws as
 *   {@link previewDocument} does.
 */
export function revisionDocument(
  renderer: SiteRenderer,
  stored: string,
  host: Document
): string {
  return frameDocument(
    { ...renderer, styles: renderer.styles.replace(FONT_FACES, "") },
    stored,
    host,
    {
      policy: REVISION_CSP,
      styles: REVISION_STYLES,
      bodyTag: FOCUSED_BODY,
      takesEmbeds: true,
    }
  )
}
