/**
 * website_frontend2's way of showing a stored body, the preview's default
 * (editor.md §12.1): its sanitizer (`./sanitize.ts`), its stylesheet
 * (`./site.css`) and the elements that its page puts around a body.
 */
import type { SiteRenderer } from "../preview-document"

import { createSanitizer } from "./sanitize"
// As text, for the `<style>` of the frame's own document: the admin's page
// must not get the site's rules, which style whole elements.
import styles from "./site.css?inline"

/**
 * The renderer of website_frontend2@8108c88. The elements are those of
 * `src/pages/Post.tsx` (the column) and `src/components/PageRenderer.tsx`
 * there; the page's own title, author and pictures are no part of the body.
 */
export const frontend2Renderer: SiteRenderer = {
  styles,
  render(stored, host) {
    if (host.defaultView === null) {
      throw new TypeError("The preview needs the document of an open window.")
    }
    const sanitizer = createSanitizer(host.defaultView, host.location.origin)
    return `<div class="container"><div class="content"><div>${sanitizer(stored)}</div></div></div>`
  },
}
