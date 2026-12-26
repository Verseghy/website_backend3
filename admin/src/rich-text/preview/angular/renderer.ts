/**
 * The live site's way of showing a stored body, the preview's second choice
 * „Élő oldal (Angular)” (editor.md §12.1): its step over the body
 * (`./process-custom-tags.ts`), its stylesheet (`./site.css`) and the
 * elements that its pages put around a body.
 *
 * A post and a page need one renderer each, because they look different there
 * where a body is wider than its text (editor.md §11.4): a post's page has a
 * box of 1000 px and grows with a wide table on a phone, so that the whole
 * page scrolls sideways, while the page behind a menu item has a box of
 * 930 px and stays as wide as the phone, with the table in a scroll box. That
 * is the page at `/information/<slug>`, the address that the page form shows;
 * the site has every page at `/pages/<slug>` too, in a box of 1000 px, which
 * the preview leaves out.
 *
 * The site's page renderer has no cleaning step: it inserts a body as trusted
 * HTML, and backend3's sanitiser is the barrier (public-api.md §2.4). So the
 * preview of a body that is not saved yet shows everything in it, also what
 * the save will take off, and nothing here protects the admin: the frame does
 * (`../preview-document.ts`).
 */
import type { PublicPage, SiteRenderer } from "../preview-document"

import { createProcessCustomTags } from "./process-custom-tags"
// As text, for the `<style>` of the frame's own document, as the other
// site's (`../frontend2/renderer.ts`).
import styles from "./site.css?inline"

/**
 * The elements around the site's page renderer, by what the body belongs to:
 * those of `posts.component.html` and `information.component.html`, with the
 * scopes that `site.css` has in place of Angular's numbers. The title, the
 * author, the pictures and the menu are no part of the body.
 */
const SURROUNDINGS: Readonly<Record<PublicPage, (renderer: string) => string>> =
  {
    post: (renderer) =>
      `<verseghy-posts><div _ngcontent-post class="container">${renderer}</div></verseghy-posts>`,
    page: (renderer) =>
      `<verseghy-information _nghost-information><div _ngcontent-information class="content">${renderer}</div></verseghy-information>`,
  }

/**
 * Makes the renderer of website_frontend@f74c765 for one kind of page.
 *
 * @param publicPage - what the body belongs to.
 * @returns the renderer. Its `render` throws for a document without a window,
 *   and on a body that the site's own step fails on, which the live site
 *   cannot show either.
 */
function angularRenderer(publicPage: PublicPage): SiteRenderer {
  return {
    styles,
    render(stored, host) {
      if (host.defaultView === null) {
        throw new TypeError("The preview needs the document of an open window.")
      }
      const processCustomTags = createProcessCustomTags(
        new URL(host.location.origin),
        host.defaultView.DOMParser
      )
      // The step returns a `<head>` and a `<body>`, whose tags the parser
      // drops inside another element, here as in the site's `[innerHTML]`.
      const renderer = `<verseghy-page-renderer><div _ngcontent-renderer class="content"><article _ngcontent-renderer>${processCustomTags(stored)}</article></div></verseghy-page-renderer>`
      return `<verseghy-root _nghost-app><main>${SURROUNDINGS[publicPage](renderer)}</main></verseghy-root>`
    },
  }
}

/** The live site's renderer of a post's body, and of a page's. */
export const angularRenderers: Readonly<Record<PublicPage, SiteRenderer>> = {
  post: angularRenderer("post"),
  page: angularRenderer("page"),
}
