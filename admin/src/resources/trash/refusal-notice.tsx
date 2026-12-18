/**
 * The notice of a refused trash step, for one record and for several.
 *
 * A step refused with a `409` says what is in the way, such as the posts of
 * an author or the label that has taken a name. There may be much to read,
 * and what it asks for is done on another page, so the notice stays until it
 * is closed. It also stays out of the way: at the top, because the toolbar of
 * the selected rows and the buttons of a form are at the bottom, and in a box
 * that scrolls, so that its close button is always on the screen.
 */
import { HttpError, useTranslate } from "ra-core"
import type { ReactNode } from "react"
import { toast } from "sonner"

import {
  rejectionValues,
  useNotifyRejection,
} from "@/resources/notify-rejection"

/** How a lasting notice is shown (the module documentation says why). */
export const LASTING_NOTICE = {
  duration: Infinity,
  position: "top-center",
} as const

/**
 * The content of a lasting notice.
 *
 * @param props.children - the text, of any length.
 * @returns a box of limited height, which scrolls.
 */
export function ScrollingText({ children }: { readonly children: ReactNode }) {
  return (
    <div className="max-h-[40vh] overflow-y-auto wrap-anywhere">{children}</div>
  )
}

/**
 * The notice of one record's refused step.
 *
 * @returns a function that shows the rejection of the step: a `409` in a
 *   lasting notice, and everything else, such as a record that is gone or a
 *   failed connection, as `useNotifyRejection` does.
 */
export function useNotifyRefusedStep(): (error: Error) => void {
  const translate = useTranslate()
  const notifyRejection = useNotifyRejection()
  return (error) => {
    if (!(error instanceof HttpError) || error.status !== 409) {
      notifyRejection(error)
      return
    }
    // Sonner's own toast, as `UndoNotice.tsx`: `notify` takes no position.
    toast.error(
      <ScrollingText>
        {translate(error.message, rejectionValues(error))}
      </ScrollingText>,
      LASTING_NOTICE
    )
  }
}
