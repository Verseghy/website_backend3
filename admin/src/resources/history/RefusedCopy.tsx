/**
 * What the history panel shows in place of a rich-text body that the server
 * refused, and so sent as `""` (editor.md §12.3): beside the other version's
 * frame, or in a cell of the before/after table for a field that the panel
 * does not know as rich text.
 *
 * It never reads as „üres”: the version had a body, which the server could not
 * show (research: DECISIONS R70 (D327)).
 */
import { AlertTriangle } from "lucide-react"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import { REFUSAL_REASONS } from "@/components/site-rich-text/refusal-reasons"
import { useT } from "@/i18n/keys"

/**
 * The line that says that a version's body was refused, and why.
 *
 * @param props - `reason`: the server's reason.
 * @returns the line, for the text around it.
 */
export function RefusedCopy({ reason }: { readonly reason: ContentRefusal }) {
  const t = useT()
  return (
    <em className="text-destructive">
      <AlertTriangle aria-hidden className="mr-1 inline size-4" />
      {t("history.compare.refused", { reason: t(REFUSAL_REASONS[reason]) })}
    </em>
  )
}
