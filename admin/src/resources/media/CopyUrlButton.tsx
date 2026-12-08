/**
 * „URL másolása”: copies a file's address on the public website (ADR 0015 §5,
 * "Copy URL"). The server builds the address; the admin only copies it and
 * never loads it (§3).
 */
import { Copy } from "lucide-react"
import { useNotify } from "ra-core"

import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"

const COPIED = "media.copy.copied" satisfies MessageKey
const FAILED = "media.copy.failed" satisfies MessageKey

/** Props of {@link CopyUrlButton}. */
export interface CopyUrlButtonProps {
  /** The file's name, for the button's accessible name. */
  readonly name: string
  /** The URL to copy. */
  readonly url: string
}

/**
 * The button of one file.
 *
 * @param props - see {@link CopyUrlButtonProps}.
 * @returns the button.
 */
export function CopyUrlButton({ name, url }: CopyUrlButtonProps) {
  const t = useT()
  const notify = useNotify()

  async function copy() {
    try {
      // Missing outside a secure context, and refused without permission:
      // both end in the catch, which shows the URL instead.
      await navigator.clipboard.writeText(url)
      notify(COPIED, { type: "success" })
    } catch {
      // Stays until it is closed: selecting a long URL by hand can take
      // longer than the usual four seconds.
      notify(FAILED, {
        type: "error",
        messageArgs: { url },
        autoHideDuration: null,
      })
    }
  }

  return (
    <Button
      type="button"
      variant="outline"
      size="sm"
      aria-label={t("media.copy.button_for", { name })}
      onClick={() => void copy()}
    >
      <Copy aria-hidden />
      {t("media.copy.button")}
    </Button>
  )
}
