/**
 * The notice of a save that the server refused because the record was saved
 * again since the form read it (`409 record_changed`; ADR 0064, research:
 * DECISIONS R49 (D211)), with its two ways on: „Újabb változat betöltése”
 * and „Mentés így is”.
 *
 * Why one component: every edit form of a resource
 * (`./StaleSaveScope.tsx`) and „Fiókom” (`src/auth/AccountPage.tsx`) say the
 * same thing in the same words. What the buttons do is each page's own.
 *
 * It takes the focus when it appears, as the notice of a loaded revision
 * does: the save buttons may be a long way below it.
 */
import { useEffect, useRef } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"

/** Props of {@link StaleSaveAlert}. */
export interface StaleSaveAlertProps {
  /**
   * „Újabb változat betöltése”: shows the record as it is stored now, and
   * drops what the editor typed.
   */
  readonly onLoad: () => void
  /**
   * „Mentés így is”: saves the form's values over the newer version, on
   * purpose.
   */
  readonly onOverwrite: () => void
  /** Whether one of the two is under way: both buttons wait for it. */
  readonly pending: boolean
}

/**
 * Renders the notice: why nothing was saved, that what was typed is still
 * there, and the two buttons.
 *
 * @param props - see {@link StaleSaveAlertProps}.
 * @returns the notice, which takes the focus once it is shown. Render it
 *   with a new `key` for a refusal that follows another, so that it takes
 *   the focus again.
 */
export function StaleSaveAlert({
  onLoad,
  onOverwrite,
  pending,
}: StaleSaveAlertProps) {
  const t = useT()
  const notice = useRef<HTMLDivElement>(null)
  useEffect(() => {
    notice.current?.focus()
  }, [])
  return (
    <div
      ref={notice}
      role="alert"
      tabIndex={-1}
      data-testid="stale-save"
      className="space-y-2 rounded-md border border-destructive p-3 text-sm outline-none focus-visible:ring-3 focus-visible:ring-ring/50"
    >
      <p>{t("errors.record_changed")}</p>
      <p>{t("app.form.stale_save.message")}</p>
      <div className="flex flex-row flex-wrap gap-2">
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="cursor-pointer"
          disabled={pending}
          onClick={onLoad}
        >
          {t("app.form.stale_save.load")}
        </Button>
        <Button
          type="button"
          variant="outline"
          size="sm"
          className="cursor-pointer"
          disabled={pending}
          onClick={onOverwrite}
        >
          {t("app.form.stale_save.overwrite")}
        </Button>
      </div>
    </div>
  )
}
