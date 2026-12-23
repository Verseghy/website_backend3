/**
 * What the media library and the image inputs of the forms
 * (`src/resources/ImageInput.tsx`) refuse before they send a file (ADR 0015
 * §6). The body editor has rules of its own for the type
 * (`src/components/site-rich-text/body-image.ts`) and shares the size's.
 *
 * The server decides; it also looks at the content and the name. The checks
 * of the type and the size are here because a browser that is still sending a
 * large file can lose the refusal that the server answers early, and would
 * show a network error in its place.
 */
import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { MessageKey } from "@/i18n/keys"

import { formatSize } from "./media-format"

/**
 * The extensions that an image of a record may have;
 * `tests/domain/library_types.rs` holds this list and the next one to the
 * server's.
 */
export const IMAGE_EXTENSIONS = [
  "jpg",
  "jpeg",
  "jfif",
  "png",
  "gif",
  "webp",
] as const

/** The extensions that the media library takes. */
export const UPLOAD_EXTENSIONS = [
  "jpg",
  "jpeg",
  "jfif",
  "png",
  "gif",
  "webp",
  "pdf",
  "doc",
  "docx",
  "xls",
  "xlsx",
  "ppt",
  "pptx",
] as const

/** {@link IMAGE_EXTENSIONS} for a file input's `accept`. */
export const IMAGE_ACCEPT = accept(IMAGE_EXTENSIONS)

/** {@link UPLOAD_EXTENSIONS} for a file input's `accept`. */
export const UPLOAD_ACCEPT = accept(UPLOAD_EXTENSIONS)

/**
 * A list of extensions as a file input's `accept`.
 *
 * @param extensions - the extensions, without their dots.
 * @returns for example `.jpg,.png`.
 */
function accept(extensions: readonly string[]): string {
  return extensions.map((extension) => `.${extension}`).join(",")
}

/** The largest request body, `server.middlewares.limit_payload`. */
const MAX_BODY_BYTES = 128 * 1024 * 1024

/**
 * Room for the rest of the form: its boundaries and headers, in which the
 * file name is at most 255 bytes.
 */
const FORM_BYTES = 4096

/**
 * Why `file` cannot be uploaded to the media library, as far as its name and
 * size tell.
 *
 * @param file - a file that the editor chose or dropped. A dropped folder
 *   looks like a file, usually one without an extension.
 * @returns the message, or `undefined` when the server may decide.
 */
export function uploadProblem(
  file: Pick<File, "name" | "size">
): UiMessage | undefined {
  return fileProblem(file, UPLOAD_EXTENSIONS, "errors.media.type_not_allowed")
}

/**
 * Why `file` cannot be the image of a record, as far as its name and size
 * tell.
 *
 * @param file - the file that the editor chose.
 * @returns the message, or `undefined` when the server may decide.
 */
export function imageProblem(
  file: Pick<File, "name" | "size">
): UiMessage | undefined {
  return fileProblem(file, IMAGE_EXTENSIONS, "errors.image_not_allowed")
}

/**
 * Whether the browser can show the file at an address as an image, as far as
 * its name tells: an old gallery also has files that are no images.
 *
 * @param address - the address of a record's stored file, without a query.
 * @returns `true` for an address that ends in one of {@link IMAGE_EXTENSIONS}.
 */
export function isImageAddress(address: string): boolean {
  return hasExtension(address, IMAGE_EXTENSIONS)
}

/**
 * Whether a name ends in one of some extensions.
 *
 * @param name - a file name, or an address that ends in one.
 * @param extensions - the extensions, in lower case.
 * @returns `true` for one of them, in any case.
 */
function hasExtension(name: string, extensions: readonly string[]): boolean {
  const extension = /\.([^.]*)$/.exec(name)?.[1]?.toLowerCase()
  return extension !== undefined && extensions.includes(extension)
}

/**
 * The check of {@link uploadProblem} and {@link imageProblem}.
 *
 * @param file - the file.
 * @param extensions - the extensions that it may have.
 * @param notAllowed - the message for any other.
 * @returns the message, or `undefined`.
 */
function fileProblem(
  file: Pick<File, "name" | "size">,
  extensions: readonly string[],
  notAllowed: MessageKey
): UiMessage | undefined {
  // The server trims the name before it reads the extension.
  return hasExtension(file.name.trim(), extensions)
    ? sizeProblem(file)
    : keyMessage(notAllowed)
}

/**
 * Why a file is too large for any upload.
 *
 * @param file - the file.
 * @returns the message, or `undefined` for a file that fits into a request.
 */
export function sizeProblem(file: Pick<File, "size">): UiMessage | undefined {
  return file.size > MAX_BODY_BYTES - FORM_BYTES
    ? keyMessage("media.upload.too_large", { max: formatSize(MAX_BODY_BYTES) })
    : undefined
}
