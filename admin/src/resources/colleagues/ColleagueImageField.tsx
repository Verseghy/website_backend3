/**
 * A colleague's image in the colleague list (parity COL-01): a small square
 * thumbnail of the file below `/storage/colleagues_images/`, which the
 * browser loads from the admin's own host (ADR 0015 §3) once the row is near
 * the screen.
 *
 * The box has a fixed size, so a row keeps its height while the image loads;
 * an image of another shape is cropped to the square, as the authors' is.
 */
import { useRecordContext } from "ra-core"

import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import { useT } from "@/i18n/keys"

/**
 * Renders the thumbnail of the colleague in the record context.
 *
 * @returns the image, or nothing for a colleague without one and outside a
 *   record.
 */
export function ColleagueImageField() {
  const t = useT()
  const record = useRecordContext<ColleagueResponse>()
  if (record === undefined || record.image === null) {
    return null
  }
  return (
    <img
      src={record.image}
      alt={t("resources.colleagues.image_alt", { name: record.name })}
      loading="lazy"
      className="size-10 rounded-sm border object-cover"
    />
  )
}
