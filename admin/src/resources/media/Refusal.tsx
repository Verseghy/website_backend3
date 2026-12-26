/** The refusal of a request, as the media library's dialogs show it. */
import type { UiMessage } from "@/api/error-envelope"
import { useT } from "@/i18n/keys"

/** Props of {@link Refusal}. */
export interface RefusalProps {
  /** The paragraph's id, for the input that it describes. */
  readonly id?: string
  /** The refusal's message; without one there is no paragraph. */
  readonly message: UiMessage | undefined
}

/**
 * The paragraph of a refusal, which a screen reader reads out when it comes.
 *
 * @param props - see {@link RefusalProps}.
 * @returns the paragraph, or nothing.
 */
export function Refusal({ id, message }: RefusalProps) {
  const t = useT()
  return message === undefined ? null : (
    <p id={id} role="alert" className="text-sm break-words text-destructive">
      {message.kind === "key" ? t(message.key, message.values) : message.text}
    </p>
  )
}
