/**
 * The images of a body by the numbers that the server gives them (editor.md
 * §7.6: the 1-based position of an `img` in the submitted body), and which of
 * them have no alternative text (POS-C03).
 *
 * Why it exists: the editor refuses the save of a body whose images lack
 * their text (`requireImageAlt`, editor.md §4.5), shows each image's number
 * beside it, and shows the server's refusal, which names an image by its
 * number. All three must mean the same image:
 *
 * - {@link altMissingNumbers} reads the body that a save sends, as the
 *   server does, for the refusal;
 * - {@link numberedImages} gives the same numbers to the nodes of the
 *   editor's document, for the image's own view and for the way to it. The
 *   sent body is the stored form of the document, which leaves out the
 *   placeholders of uploads that are running or have failed
 *   (`storedDocument`), so those have no number.
 *
 * An image that stood in a table cell or a list of an imported body is after
 * that block in the editor and in what a save sends (§4.2), and both sides
 * count it there.
 */
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"

import {
  isAltMissing,
  SITE_IMAGE_NODE,
  type SiteImageAttributes,
} from "./image-attributes"

/** One image of a document that a save stores. */
export interface NumberedImage {
  /** Its position among the images of the stored body, from 1. */
  readonly number: number
  /** Where its node stands in the document. */
  readonly pos: number
  /** Whether it has no alternative text ({@link isAltMissing}). */
  readonly altMissing: boolean
}

/**
 * The images of a document that a save stores, in their order.
 *
 * @param doc - the editor's document.
 * @returns every image with an address, numbered as the server numbers the
 *   images of the stored body.
 */
export function numberedImages(doc: ProseMirrorNode): readonly NumberedImage[] {
  const images: NumberedImage[] = []
  // Media are at the top level only (editor.md §4.2).
  doc.forEach((node, pos) => {
    if (node.type.name !== SITE_IMAGE_NODE) {
      return
    }
    const { src, alt } = node.attrs as SiteImageAttributes
    if (src !== null) {
      images.push({
        number: images.length + 1,
        pos,
        altMissing: isAltMissing(alt),
      })
    }
  })
  return images
}

/**
 * The numbers of the images that the server would refuse with
 * `image_alt_missing`.
 *
 * @param html - the body that a save sends.
 * @returns the 1-based positions, in rising order; empty when every image
 *   has its text.
 */
export function altMissingNumbers(html: string): readonly number[] {
  // Nothing in a document that `DOMParser` makes is fetched or run.
  const { images } = new DOMParser().parseFromString(html, "text/html")
  return [...images].flatMap((image, index) =>
    isAltMissing(image.getAttribute("alt")) ? [index + 1] : []
  )
}
