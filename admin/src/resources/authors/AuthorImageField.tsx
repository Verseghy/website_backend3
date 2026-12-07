/**
 * An author's image in the author list (parity AUT-01): a small square
 * thumbnail of the file below `/storage/authors_images/`, which the browser
 * loads from the admin's own host (ADR 0015 §3) once the row is near the
 * screen.
 *
 * The box has a fixed size, so a row keeps its height while the image loads;
 * an image of another shape is cropped to the square.
 */
import { useRecordContext } from "ra-core"

import type { AuthorResponse } from "@/bindings/AuthorResponse"
import { useT } from "@/i18n/keys"

/**
 * Renders the thumbnail of the author in the record context.
 *
 * @returns the image, or nothing for an author without one and outside a
 *   record.
 */
export function AuthorImageField() {
  const t = useT()
  const record = useRecordContext<AuthorResponse>()
  if (record === undefined || record.image === null) {
    return null
  }
  return (
    <img
      src={record.image}
      alt={t("resources.authors.image_alt", { name: record.name })}
      loading="lazy"
      className="size-10 rounded-sm border object-cover"
    />
  )
}
