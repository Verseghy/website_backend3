/*
 * This Source Code Form is subject to the terms of the Mozilla Public
 * License, v. 2.0. If a copy of the MPL was not distributed with this
 * file, You can obtain one at https://mozilla.org/MPL/2.0/.
 */
/**
 * What the live site does to a body in the browser before it shows it: every
 * image moves in front of the element that holds it and gets its width as a
 * maximum, reads its file from one host, and every link opens a new tab. The
 * preview runs the same steps (editor.md §12.1), their faults included: a
 * body that they fail on is one that the live site cannot show.
 *
 * Copied from website_frontend (https://github.com/Verseghy/website_frontend),
 * apps/frontend/src/app/modules/shared/components/page-renderer/page-renderer.component.ts,
 * at commit f74c765cb29f50e96ece14e006daf57894734157, MPL-2.0 (./LICENSE).
 * Between the two marks below stand its lines 24 to 63, byte for byte;
 * `process-custom-tags.test.ts` holds their checksum. MODIFIED for
 * website_backend3 on 2026-12-25, all of it outside the marks:
 *   - a function stands around the class, whose arguments are the names that
 *     the lines take from their module: the images' origin and the parser of
 *     the window. The site reads the origin from its environment file;
 *   - `isPlatformBrowser` always says yes. On the site's server the lines
 *     return a body as it is, until the visitor's browser runs them;
 *   - Angular's decorator, the component's inputs and `content`, which marks
 *     the result as trusted for Angular, are left out.
 *
 * There is no cleaning step here, as there is none in the site's renderer:
 * backend3's sanitiser is the barrier, before the API sends a body. What
 * protects the admin from one that is not saved yet is the frame around it
 * (`../preview-document.ts`).
 *
 * Neither TypeScript, ESLint nor Prettier may ask for a change in the copied
 * lines, which the site compiles without `strict`: the types are not checked
 * in this file, and `.prettierignore` names it.
 */
/* eslint-disable @typescript-eslint/ban-ts-comment -- see above */
// @ts-nocheck

/**
 * Makes the live site's step over a body.
 *
 * @param imageOrigin - the origin that serves the images.
 * @param DOMParser - the parser of the window that the preview is in.
 * @returns the step: from a body to the HTML that the site puts into its
 *   page, `""` for an empty one. It throws on a body with an image that has
 *   no address, or one that no address can be read from.
 */
export function createProcessCustomTags(
  imageOrigin: URL,
  DOMParser: typeof globalThis.DOMParser
): (html: string) => string {
  const isPlatformBrowser = () => true
  class PageRendererComponent {
    // Copied: begin.
  private fixURLOrigin(src: string): string {
    const url = new URL(src)

    if (url.origin != imageOrigin.origin) {
      url.host = imageOrigin.host
      url.protocol = imageOrigin.protocol
      url.port = imageOrigin.port
    }

    return url.href
  }

  private processCustomTags(html: string): string {
    if (!html) return ''

    if (!isPlatformBrowser(this.platformID)) return html // TODO(zoltanszepesi): fix this
    const parser = new DOMParser()
    const dom = parser.parseFromString(html, 'text/html')
    const links = Array.from(dom.getElementsByTagName('a'))

    links.forEach((link) => {
      link.setAttribute('target', '_blank')
    })

    const images = Array.from(dom.getElementsByTagName('img'))
    for (const image of images) {
      const parent = image.parentElement
      const parent2 = parent.parentElement

      const index = Array.from(parent2.children).indexOf(parent)
      parent2.insertBefore(image, parent2.children[index])

      image.style.maxWidth = image.style.width
      image.style.width = '100%'

      image.src = this.fixURLOrigin(image.src)
    }

    return dom.documentElement.innerHTML
  }
    // Copied: end.
  }
  const component = new PageRendererComponent()
  return (html) => component.processCustomTags(html)
}
