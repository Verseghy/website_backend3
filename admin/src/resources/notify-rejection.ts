/**
 * The notification of a refused data-provider call, with the values of its
 * error envelope filled in (ADR 0021 §4). ra-core's own notification leaves
 * the placeholders of `errors.<code>` as they are.
 */
import { HttpError, useNotify } from "ra-core"

import { parseErrorEnvelope } from "@/api/error-envelope"

/**
 * A notification for a data-provider rejection.
 *
 * @returns a function that shows the rejection's message, filled with the
 *   `params` of the envelope that an `HttpError` of `refusalError` carries.
 */
export function useNotifyRejection(): (error: Error) => void {
  const notify = useNotify()
  return (error) => {
    const envelope =
      error instanceof HttpError ? parseErrorEnvelope(error.body) : undefined
    notify(error.message, {
      type: "error",
      // `_` is what shows for a message that is no key of hu.ts: the
      // server's own text for a code this build does not know.
      messageArgs: { ...envelope?.params, _: error.message },
    })
  }
}
