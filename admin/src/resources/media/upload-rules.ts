/**
 * What the media library refuses before it sends a file (ADR 0015 §6).
 *
 * The server decides; it also looks at the content and the name. These two
 * checks are here because a browser that is still sending a large file can
 * lose the refusal that the server answers early, and would show a network
 * error in its place.
 */
import { keyMessage, type UiMessage } from "@/api/error-envelope"

import { formatSize } from "./media-format"

/**
 * The extensions that the media library takes; `tests/domain/library_types.rs`
 * holds the list to the server's.
 */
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

/** The same list for a file input's `accept`. */
export const UPLOAD_ACCEPT = UPLOAD_EXTENSIONS.map(
  (extension) => `.${extension}`
).join(",")

/** The largest request body, `server.middlewares.limit_payload`. */
const MAX_BODY_BYTES = 128 * 1024 * 1024

/**
 * Room for the rest of the form: its boundaries and headers, in which the
 * file name is at most 255 bytes.
 */
const FORM_BYTES = 4096

/**
 * Why `file` cannot be uploaded, as far as its name and size tell.
 *
 * @param file - a file that the editor chose or dropped. A dropped folder
 *   looks like a file, usually one without an extension.
 * @returns the message, or `undefined` when the server may decide.
 */
export function uploadProblem(
  file: Pick<File, "name" | "size">
): UiMessage | undefined {
  // The server trims the name before it reads the extension.
  const extension = /\.([^.]*)$/.exec(file.name.trim())?.[1]?.toLowerCase()
  if (!UPLOAD_EXTENSIONS.some((allowed) => allowed === extension)) {
    return keyMessage("errors.media.type_not_allowed")
  }
  return file.size > MAX_BODY_BYTES - FORM_BYTES
    ? keyMessage("media.upload.too_large", { max: formatSize(MAX_BODY_BYTES) })
    : undefined
}
