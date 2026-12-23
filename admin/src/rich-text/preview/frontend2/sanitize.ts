/**
 * What website_frontend2 does to a stored body before it shows it: it reads
 * the images from one host, cleans the HTML with DOMPurify and opens every
 * link in a new tab. The preview runs the same steps, so that it shows what
 * the site shows (editor.md §12.1), a part that DOMPurify takes off included.
 *
 * Copied from website_frontend2 (https://github.com/Verseghy/website_frontend2),
 * src/utils/sanitize.ts, at commit 8108c88ee4bf2a9474e7d542a6a8a46b667ddca1,
 * AGPL-3.0-only, the licence of this repository (../../../../../LICENSE).
 * MODIFIED for website_backend3 on 2026-12-22:
 *   - only the browser's half is here, without the server's jsdom;
 *   - the window and the images' origin are arguments. The host that the site
 *     names is retired, and the admin serves `/storage` itself;
 *   - the hook is registered once per sanitizer. The site adds it again on
 *     every call, to one DOMPurify for the whole page, which changes nothing
 *     in the result (editor.md §15.2);
 *   - an address that cannot be read stays as it is without a line in the
 *     console;
 *   - comments, types and formatting.
 *
 * The body is parsed twice, into documents without a window of their own: no
 * script of it runs here, and no image of it is fetched. This is the site's
 * cleaning, not the preview's protection, which is the frame around it
 * (`../PreviewFrame.tsx`): DOMPurify keeps every `style`, forms and more that
 * the server's sanitiser refuses.
 */
import createDOMPurify, { type DOMPurify } from "dompurify"

/** Cleans a stored body as website_frontend2 does. */
export type SanitizerFn = (dirty: string) => string

/** A window, with the constructors of its own realm. */
export type SanitizerWindow = Window & typeof globalThis

/**
 * Points every image at one host, whatever host it names.
 *
 * @param dom - the parsed body, changed in place.
 * @param imageOrigin - the origin that serves the images.
 */
function fixURLOrigin(dom: Document, imageOrigin: URL): void {
  for (const img of dom.getElementsByTagName("img")) {
    try {
      const url = new URL(img.src, imageOrigin)
      url.protocol = imageOrigin.protocol
      url.host = imageOrigin.host
      url.port = imageOrigin.port
      img.src = url.href
    } catch {
      // No address, so the browser fetches nothing for it either.
    }
  }
}

/**
 * One body through the site's steps.
 *
 * @param purify - the sanitizer's DOMPurify, with its hook.
 * @param parser - the parser of the same window.
 * @param imageOrigin - the origin that serves the images.
 * @param dirty - the stored body.
 * @returns the HTML that the site puts into its page.
 */
function sanitize(
  purify: DOMPurify,
  parser: DOMParser,
  imageOrigin: URL,
  dirty: string
): string {
  const dom = parser.parseFromString(dirty, "text/html")
  fixURLOrigin(dom, imageOrigin)
  return purify.sanitize(dom.body, { ADD_TAGS: ["iframe"] })
}

/**
 * Makes the site's sanitizer.
 *
 * @param window - the window whose parser and DOM it uses.
 * @param imageOrigin - the origin that serves the images, such as
 *   `https://example.com`.
 * @returns the sanitizer.
 * @throws TypeError when `imageOrigin` is no absolute address.
 */
export function createSanitizer(
  window: SanitizerWindow,
  imageOrigin: string
): SanitizerFn {
  const origin = new URL(imageOrigin)
  const parser = new window.DOMParser()
  const purify = createDOMPurify(window)
  purify.addHook("afterSanitizeAttributes", (node) => {
    if (node.tagName === "A") {
      node.setAttribute("target", "_blank")
      node.setAttribute("rel", "noopener")
    }
  })
  return (dirty) => sanitize(purify, parser, origin, dirty)
}
