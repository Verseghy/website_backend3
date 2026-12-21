/**
 * The notification of a refused data-provider call, with the values of its
 * error envelope filled in (ADR 0021 §4) as every message of an envelope is
 * filled (`displayParams` of `src/api/error-envelope.ts`: the byte counts of
 * a refused rich-text body as sizes). ra-core's own notification leaves the
 * placeholders of `errors.<code>` as they are.
 */
import { HttpError, useNotify } from "ra-core"

import { displayParams, parseErrorEnvelope } from "@/api/error-envelope"

/**
 * The values of a data-provider rejection's message.
 *
 * @param error - the rejection; its `message` is what they are for.
 * @returns the {@link displayParams} of the envelope that an `HttpError` of
 *   `refusalError` carries, and `_`, what shows for a message that is no key
 *   of `hu.ts`: the server's own text for a code this build does not know.
 */
export function rejectionValues(error: Error): Record<string, string | number> {
  const envelope =
    error instanceof HttpError ? parseErrorEnvelope(error.body) : undefined
  return {
    ...(envelope === undefined ? {} : displayParams(envelope)),
    _: error.message,
  }
}

/**
 * A notification for a data-provider rejection.
 *
 * @returns a function that shows the rejection's message, filled with its
 *   {@link rejectionValues}.
 */
export function useNotifyRejection(): (error: Error) => void {
  const notify = useNotify()
  return (error) => {
    notify(error.message, {
      type: "error",
      messageArgs: rejectionValues(error),
    })
  }
}
