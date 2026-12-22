/**
 * The body editor's surface (editor.md §4.5, "Surface width", and §11.3,
 * "The box"): the page on which the body stands as website_frontend2 shows
 * it, and the two buttons of its view.
 *
 * Why it exists: `src/rich-text/vfg-content.css` gives the content its look,
 * but where a line or a table breaks is decided by the box around it. The
 * surface has the site's own width, 960 px, or that of the site on a phone,
 * and never the window's: a narrower window scrolls it sideways, inside its
 * own container, so that the page around it and the toolbar stay.
 *
 * The two buttons change how the body is seen, never the body, so they work
 * on a read-only editor too.
 */
import type { Editor } from "@tiptap/core"
import { EditorContent } from "@tiptap/react"
import { MoveHorizontal, Smartphone } from "lucide-react"
import type { RefObject } from "react"

import { useT } from "@/i18n/keys"
// The order matters: both files are unlayered, and the second adds to the
// first.
import "@/rich-text/vfg-content.css"
import "./editing-surface.css"

import { ToolbarButton } from "./toolbar-button"
import { SURFACE_WIDTH, type SurfaceRoom } from "./use-surface-room"

/** The class that `vfg-content.css` styles; the editor's own element has it. */
export const CONTENT_CLASS = "vfg-content"

/**
 * The surface's width at „Telefonnézet”, in CSS px: the 500 px window of the
 * preview's phone width (editor.md §12.1). The site's page padding of 10 px on
 * both sides is inside it (`editing-surface.css`).
 */
export const PHONE_WIDTH = 500

/** The props of {@link EditingSurface}. */
export interface EditingSurfaceProps {
  /** The editor; `null` only before its first render. */
  readonly editor: Editor | null
  /** The scrolling container's ref, of `useSurfaceRoom`. */
  readonly containerRef: RefObject<HTMLDivElement | null>
  /** Whether the body is shown as on a phone. */
  readonly phone: boolean
}

/**
 * The editing surface in its scrolling container.
 *
 * @param props - see {@link EditingSurfaceProps}.
 * @returns the surface.
 */
export function EditingSurface({
  editor,
  containerRef,
  phone,
}: EditingSurfaceProps) {
  return (
    <div
      ref={containerRef}
      className="overflow-x-auto rounded-b-md bg-muted"
      data-testid="editing-surface"
    >
      {/* `relative`: the engine places its drop cursor in the nearest
          positioned element, which must scroll with the surface. */}
      <div
        className="relative mx-auto"
        style={{ width: phone ? PHONE_WIDTH : SURFACE_WIDTH }}
        data-vfg-viewport={phone ? "phone" : "desktop"}
      >
        <EditorContent editor={editor} />
      </div>
    </div>
  )
}

/** The props of {@link SurfaceButtons}. */
export interface SurfaceButtonsProps {
  /** The room beside the sidebar, of `useSurfaceRoom`. */
  readonly room: SurfaceRoom
  /** Whether the body is shown as on a phone. */
  readonly phone: boolean
  /** Shows the body as on a phone, or as in a desktop window. */
  readonly onPhoneChange: (phone: boolean) => void
}

/**
 * „Teljes szélesség” and „Telefonnézet”, the last group of the toolbar.
 *
 * @param props - see {@link SurfaceButtonsProps}.
 * @returns the buttons; without the first where the sidebar takes no room.
 */
export function SurfaceButtons({
  room: { fullWidth, setFullWidth },
  phone,
  onPhoneChange,
}: SurfaceButtonsProps) {
  const t = useT()
  return (
    <>
      {fullWidth === undefined ? null : (
        <ToolbarButton
          label={t("editor.toolbar.full_width")}
          pressed={fullWidth}
          onClick={() => setFullWidth(!fullWidth)}
        >
          <MoveHorizontal />
        </ToolbarButton>
      )}
      <ToolbarButton
        label={t("editor.toolbar.phone")}
        pressed={phone}
        onClick={() => onPhoneChange(!phone)}
      >
        <Smartphone />
      </ToolbarButton>
    </>
  )
}
