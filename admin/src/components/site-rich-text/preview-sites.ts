/**
 * The public sites and the windows that a body is shown in: the body editor's
 * preview (`./BodyPreview.tsx`) and the history panel's versions
 * (`src/resources/history/RichTextComparison.tsx`) offer the same ones
 * (editor.md §12.1, §12.3).
 */
import { angularRenderers } from "@/rich-text/preview/angular/renderer"
import { frontend2Renderer } from "@/rich-text/preview/frontend2/renderer"
import type {
  PublicPage,
  SiteRenderer,
} from "@/rich-text/preview/preview-document"
import type { PreviewViewport } from "@/rich-text/preview/viewport"

import { PHONE_WIDTH } from "./EditingSurface"

/** A public site, by the directory of `src/rich-text/preview/` that has it. */
export type PreviewSite = "frontend2" | "angular"

/** The sites in the order of their buttons; the first is the default. */
export const SITES: readonly PreviewSite[] = ["frontend2", "angular"]

/** How each site shows the body of a post and of a page. */
export const RENDERERS: Readonly<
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
export const VIEWPORTS: Readonly<Record<"desktop" | "phone", PreviewViewport>> =
  {
    desktop: { width: 1280, textStart: 280 },
    phone: { width: PHONE_WIDTH, textStart: 0 },
  }
