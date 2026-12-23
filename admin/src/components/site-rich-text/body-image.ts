/**
 * An image on its way into a body, whether from the disk or from the media
 * library (editor.md §5.4): what is checked before a file is sent, and the
 * size at which the browser shows the image.
 *
 * It ties the editor's upload path (`src/rich-text/extensions/
 * pending-images.ts`), which knows nothing of the admin API, to the request
 * that the page passes (`src/resources/RecordBody.tsx`).
 */
import { keyMessage, type UiMessage } from "@/api/error-envelope"
import { sizeProblem } from "@/resources/media/upload-rules"
import {
  ImageUploadError,
  type UploadImage,
} from "@/rich-text/extensions/pending-images"
import {
  isImageFile,
  SIGNATURE_BYTES,
  startsAsImage,
} from "@/rich-text/image-file"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"

/** The natural size of an image. */
export interface ImageSize {
  readonly width: number
  readonly height: number
}

/**
 * Reads the natural size of an image file.
 *
 * @param src - the file's address.
 * @param document - the editor's document, which makes the probe image.
 * @returns the size; rejects when the file does not load as an image.
 */
export type MeasureImage = (
  src: string,
  document: Document
) => Promise<ImageSize>

/**
 * The browser's measure: an `img` of the editor's document that loads the
 * file. The media library sends no size (`MediaEntryResponse`), and an upload
 * answers the stored one, which a browser turns for a phone's portrait photo.
 *
 * @param src - the file's address.
 * @param document - the document that makes the probe image.
 * @returns the natural size once the image loaded.
 */
export const measureImage: MeasureImage = (src, document) =>
  new Promise((resolve, reject) => {
    const probe = document.createElement("img")
    probe.onload = () =>
      resolve({ width: probe.naturalWidth, height: probe.naturalHeight })
    probe.onerror = () => reject(new Error(`The image ${src} did not load.`))
    probe.src = src
  })

/** The files that the image button's file dialog offers. */
export const BODY_IMAGE_ACCEPT = CONTENT_V1_POLICY.urls.image.extensions
  .map((extension) => `.${extension}`)
  .join(",")

/**
 * Why a file cannot be uploaded into a body, as far as the browser can tell:
 * its name, its type, its first bytes and its size. The server looks at the
 * whole file.
 *
 * @param file - the file that the staff member chose or dropped.
 * @returns the message, or `undefined` when the server may decide; rejects
 *   when the file cannot be read, for example because it has gone.
 */
export async function bodyImageProblem(
  file: File
): Promise<UiMessage | undefined> {
  const start = await file.slice(0, SIGNATURE_BYTES).arrayBuffer()
  return isImageFile(file, CONTENT_V1_POLICY) &&
    startsAsImage(new Uint8Array(start))
    ? sizeProblem(file)
    : keyMessage("errors.image_not_allowed")
}

/**
 * The request of a body's image with the check before it and the measure
 * after it.
 *
 * The answer's width and height are those of the stored pixels. A camera
 * stores a portrait photo as a landscape one with a note to turn it, which
 * every browser follows and the server keeps (ADR 0015 §7), so the size that
 * the body names is the browser's. An image that the browser cannot load just
 * then keeps the answer's.
 *
 * @param uploadImage - sends the file.
 * @param measure - reads the natural size of the stored image.
 * @returns the request for `createUploadFiles`.
 */
export function checkedUpload(
  uploadImage: UploadImage,
  measure: MeasureImage
): UploadImage {
  return async (file, signal) => {
    const problem = await bodyImageProblem(file)
    if (problem !== undefined) {
      throw new ImageUploadError(problem)
    }
    const image = await uploadImage(file, signal)
    const size = await measure(image.src, document).catch(() => image)
    return { src: image.src, width: size.width, height: size.height }
  }
}
