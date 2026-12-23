/**
 * The body editor's „Előnézet” (editor.md §12.1, parity EDIT-01): the body
 * that the form holds now, saved or not, as the public site shows it, in a
 * desktop window or on a phone.
 *
 * The site's own steps and stylesheet make the document
 * (`src/rich-text/preview/`), and a sandboxed frame shows it, because the
 * body may hold what the server's sanitiser has not seen yet (§12.2). In that
 * frame links lead nowhere and embedded players do not play, which a line
 * above it says.
 *
 * website_frontend2 is the only site so far, so there is nothing to choose:
 * the renderer is a constant here. A second one is a second `SiteRenderer`.
 */
import { Monitor, Smartphone } from "lucide-react"
import { useMemo } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { frontend2Renderer } from "@/rich-text/preview/frontend2/renderer"
import { previewDocument } from "@/rich-text/preview/preview-document"
import {
  PreviewFrame,
  type PreviewViewport,
} from "@/rich-text/preview/PreviewFrame"

import { PHONE_WIDTH } from "./EditingSurface"

/**
 * The two windows of editor.md §12.1. In the desktop one the text is a column
 * of 700 px in the middle; on a phone it fills the window.
 */
const VIEWPORTS: Readonly<Record<"desktop" | "phone", PreviewViewport>> = {
  desktop: { width: 1280, textStart: 280 },
  phone: { width: PHONE_WIDTH, textStart: 0 },
}

/** The props of {@link BodyPreview}. */
export interface BodyPreviewProps {
  /** The body's HTML; `undefined` while the stored body is read. */
  readonly html: string | undefined
  /** The admin's own document, for its window's parser and its address. */
  readonly document: Document
  /** Whether the body is shown as on a phone. */
  readonly phone: boolean
  /** Shows the body as on a phone, or as in a desktop window. */
  readonly onPhoneChange: (phone: boolean) => void
}

/**
 * The preview with its two widths.
 *
 * @param props - see {@link BodyPreviewProps}.
 * @returns the preview; a line in the frame's place for an empty body, for
 *   one that is still being read, and for one that the site's steps fail on.
 */
export function BodyPreview({
  html,
  document,
  phone,
  onPhoneChange,
}: BodyPreviewProps) {
  const t = useT()
  const srcDoc = useMemo(() => {
    if (html === undefined || html.trim() === "") {
      return null
    }
    try {
      return previewDocument(frontend2Renderer, html, document)
    } catch {
      // An error here would take the whole form down, with what was typed
      // into it, and a body can cause one: an `<img name="...">` hides the
      // function of its document that has the same name.
      return undefined
    }
  }, [html, document])

  const widths = [
    { isPhone: false, icon: <Monitor aria-hidden />, label: "desktop" },
    { isPhone: true, icon: <Smartphone aria-hidden />, label: "phone" },
  ] as const
  return (
    <div data-testid="body-preview">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-border p-1">
        <div
          role="group"
          aria-label={t("editor.preview.widths")}
          className="flex gap-0.5"
        >
          {widths.map(({ isPhone, icon, label }) => (
            <Button
              key={label}
              type="button"
              variant={phone === isPhone ? "secondary" : "ghost"}
              size="sm"
              aria-pressed={phone === isPhone}
              onClick={() => onPhoneChange(isPhone)}
            >
              {icon}
              {t(`editor.preview.${label}`, { width: VIEWPORTS[label].width })}
            </Button>
          ))}
        </div>
        <p className="px-1.5 text-sm text-muted-foreground">
          {t("editor.preview.inert")}
        </p>
      </div>
      {typeof srcDoc === "string" ? (
        <PreviewFrame
          srcDoc={srcDoc}
          viewport={phone ? VIEWPORTS.phone : VIEWPORTS.desktop}
          title={t("editor.preview.frame")}
        />
      ) : (
        <p role="status" className="p-3 text-sm text-muted-foreground">
          {t(
            html === undefined
              ? "editor.preview.reading"
              : srcDoc === null
                ? "editor.preview.empty"
                : "editor.preview.failed"
          )}
        </p>
      )}
    </div>
  )
}
