/**
 * The message of a refused media library request, for the dialogs that show
 * it themselves: ra-core's notification fills no placeholder
 * (`refusalError`).
 */
import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  envelopeMessage,
  keyMessage,
  parseErrorEnvelope,
  type UiMessage,
} from "@/api/error-envelope"

/**
 * The error envelope that a rejection carries.
 *
 * @param error - what the data provider rejected with.
 * @returns the envelope, or `undefined` without a readable one.
 */
export function refusalEnvelope(error: unknown) {
  return parseErrorEnvelope(
    error instanceof Object && "body" in error ? error.body : null
  )
}

/**
 * The message of a refused request.
 *
 * @param error - what the data provider rejected with.
 * @returns the envelope's message, or the general one without an envelope.
 */
export function refusalMessage(error: unknown): UiMessage {
  const envelope = refusalEnvelope(error)
  return envelope === undefined
    ? keyMessage(REFUSED_WITHOUT_ENVELOPE_KEY)
    : envelopeMessage(envelope)
}
