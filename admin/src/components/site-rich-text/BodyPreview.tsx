/**
 * The body editor's „Előnézet” (editor.md §12.1, parity EDIT-01): the body
 * that the form holds now, saved or not, as a public site shows it, in a
 * desktop window or on a phone. Two buttons choose the site: the coming one,
 * whose look the editor has too, and the one that readers see today, where
 * the headings, the wide tables and the images differ (editor.md §11.4).
 *
 * The site's own steps and stylesheet make the document
 * (`src/rich-text/preview/`), and a sandboxed frame shows it, because the
 * body may hold what the server's sanitiser has not seen yet (§12.2). In that
 * frame links lead nowhere and embedded players do not play, which a line
 * above it says.
 */
import { Monitor, Smartphone } from "lucide-react"
import { useMemo } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { angularRenderers } from "@/rich-text/preview/angular/renderer"
import { frontend2Renderer } from "@/rich-text/preview/frontend2/renderer"
import {
  previewDocument,
  type PublicPage,
  type SiteRenderer,
} from "@/rich-text/preview/preview-document"
import {
  PreviewFrame,
  type PreviewViewport,
} from "@/rich-text/preview/PreviewFrame"

import { PHONE_WIDTH } from "./EditingSurface"

/** A public site, by the directory of `src/rich-text/preview/` that has it. */
export type PreviewSite = "frontend2" | "angular"

/** The sites in the order of their buttons. */
const SITES: readonly PreviewSite[] = ["frontend2", "angular"]

/** How each site shows the body of a post and of a page. */
const RENDERERS: Readonly<
  Record<PreviewSite, Readonly<Record<PublicPage, SiteRenderer>>>
> = {
  // One box for both (editor.md §12.1, "Around the body").
  frontend2: { post: frontend2Renderer, page: frontend2Renderer },
  angular: angularRenderers,
}

/**
 * The two windows of editor.md §12.1. In the desktop one the text is a column
 * of 700 px in the middle, on both sites; on a phone it fills the window.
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
  /** What the body belongs to: the sites show a post and a page differently. */
  readonly publicPage: PublicPage
  /** The site that shows the body. */
  readonly site: PreviewSite
  /** Shows the body as the other site does. */
  readonly onSiteChange: (site: PreviewSite) => void
  /** Whether the body is shown as on a phone. */
  readonly phone: boolean
  /** Shows the body as on a phone, or as in a desktop window. */
  readonly onPhoneChange: (phone: boolean) => void
}

/**
 * The preview with its two sites and its two widths.
 *
 * @param props - see {@link BodyPreviewProps}.
 * @returns the preview; a line in the frame's place for an empty body, for
 *   one that is still being read, and for one that the site's steps fail on.
 */
export function BodyPreview({
  html,
  document,
  publicPage,
  site,
  onSiteChange,
  phone,
  onPhoneChange,
}: BodyPreviewProps) {
  const t = useT()
  const srcDoc = useMemo(() => {
    if (html === undefined || html.trim() === "") {
      return null
    }
    try {
      return previewDocument(RENDERERS[site][publicPage], html, document)
    } catch {
      // An error here would take the whole form down, with what was typed
      // into it, and a body can cause one: an `<img name="...">` hides the
      // function of its document that has the same name, and the live site's
      // step throws on an image without an address.
      return undefined
    }
  }, [html, document, publicPage, site])

  const widths = [
    { isPhone: false, icon: <Monitor aria-hidden />, label: "desktop" },
    { isPhone: true, icon: <Smartphone aria-hidden />, label: "phone" },
  ] as const
  return (
    <div data-testid="body-preview">
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 border-b border-border p-1">
        <div
          role="group"
          aria-label={t("editor.preview.sites")}
          className="flex gap-0.5"
        >
          {SITES.map((name) => (
            <Button
              key={name}
              type="button"
              variant={site === name ? "secondary" : "ghost"}
              size="sm"
              aria-pressed={site === name}
              onClick={() => onSiteChange(name)}
            >
              {t(`editor.preview.${name}`)}
            </Button>
          ))}
        </div>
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
          title={t("editor.preview.frame", {
            site: t(`editor.preview.${site}`),
          })}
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
