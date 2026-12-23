/**
 * Whether a file from the disk can be an image of a body, before anything is
 * sent (editor.md §5.4; ADR 0013 §4): its name, the type that the browser
 * gives it, and its first bytes.
 *
 * The server decides, on the whole file; this only spares the staff member a
 * long upload that ends in a refusal. So a JPEG that is named `.png` is left
 * to the server, whose message names both types.
 */
import { endsWithExtension } from "./link-href"
import type { RichTextPolicy } from "./policy"

/**
 * The content types of the images that a body may show: the browsers' type
 * for each extension of the policy's image rule.
 */
const IMAGE_TYPES: ReadonlySet<string> = new Set([
  "image/jpeg",
  "image/png",
  "image/gif",
  "image/webp",
])

/** How many bytes {@link startsAsImage} reads. */
export const SIGNATURE_BYTES = 12

/** `text` at the start of each format, by its place in the file. */
const SIGNATURES: readonly (readonly (readonly [number, string])[])[] = [
  [[0, "\xff\xd8\xff"]],
  [[0, "\x89PNG\r\n\x1a\n"]],
  [[0, "GIF87a"]],
  [[0, "GIF89a"]],
  [
    [0, "RIFF"],
    [8, "WEBP"],
  ],
]

/**
 * Whether the name and the declared type of a file are those of an image that
 * a body may show. A browser reads the type from the name, or from the
 * system's own idea of the file.
 *
 * @param file - the file.
 * @param policy - the content-v1 policy, whose image rule names the
 *   extensions.
 * @returns `true` when both fit; a `.jfif` does not, since the rule has no
 *   such extension.
 */
export function isImageFile(
  file: Pick<File, "name" | "type">,
  policy: RichTextPolicy
): boolean {
  return (
    IMAGE_TYPES.has(file.type) &&
    // The server trims the name before it reads the extension.
    endsWithExtension(file.name.trim(), policy.urls.image.extensions)
  )
}

/**
 * Whether bytes start as a JPEG, PNG, GIF or WebP file does.
 *
 * @param bytes - the file's first bytes, {@link SIGNATURE_BYTES} or more.
 * @returns `true` for one of the four signatures.
 */
export function startsAsImage(bytes: Uint8Array): boolean {
  return SIGNATURES.some((parts) =>
    parts.every(([at, text]) =>
      [...text].every((char, index) => bytes[at + index] === char.charCodeAt(0))
    )
  )
}
