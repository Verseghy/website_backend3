/**
 * The room that the body editor's surface has beside the admin's sidebar
 * (editor.md §4.5, "Surface width").
 *
 * Why it exists: the surface is 960 px wide whatever the window is, so that
 * its lines and tables break where website_frontend2 breaks them. At a
 * 1280 px window it just fits beside the open sidebar; in a narrower one the
 * sidebar's room is what it lacks. So:
 *
 * - „Teljes szélesség” collapses the sidebar and brings it back. It is the
 *   sidebar's own state, so its button is right also when the sidebar was
 *   switched elsewhere (the header's button, or Ctrl+B outside the editor's
 *   text, where that key is bold).
 * - The editor starts with the sidebar collapsed when the surface does not
 *   fit beside it. That is measured on the surface's own container rather
 *   than counted from the window's width: the sidebar and the padding are in
 *   rem, which follow the browser's font size.
 * - The automatic collapse is undone when the editor goes away, because
 *   `setOpen` also writes the sidebar's cookie. A sidebar that the user has
 *   opened since is the user's: the editor then undoes nothing, also when the
 *   user collapses it again.
 *
 * On a phone's screen the sidebar is a sheet over the page, which takes no
 * room, so there is nothing to collapse.
 */
import { useEffect, useRef, type RefObject } from "react"

import { useSidebar } from "@/components/ui/sidebar"

/**
 * The surface's width in CSS px: the box in which website_frontend2 shows a
 * post's body in a desktop window (its 1000 px container less the page
 * padding of 20 px on both sides; editor.md §11.3).
 */
export const SURFACE_WIDTH = 960

/** What {@link useSurfaceRoom} returns. */
export interface SurfaceRoom {
  /** The element that scrolls the surface sideways, which is measured. */
  readonly containerRef: RefObject<HTMLDivElement | null>
  /**
   * Whether the sidebar is collapsed; `undefined` where it takes no room, so
   * there is nothing to choose.
   */
  readonly fullWidth: boolean | undefined
  /** Collapses the sidebar (`true`) or opens it. */
  readonly setFullWidth: (fullWidth: boolean) => void
}

/**
 * The sidebar as the surface needs it. Must be used under the layout's
 * `SidebarProvider`.
 *
 * @returns see {@link SurfaceRoom}.
 */
export function useSurfaceRoom(): SurfaceRoom {
  const { open, setOpen, isMobile } = useSidebar()
  const containerRef = useRef<HTMLDivElement>(null)
  // The latest sidebar, read by the effect that runs once per editor.
  const latest = useRef({ open, setOpen, isMobile })
  // Whether the sidebar is collapsed by the editor and not touched since.
  const collapsedHere = useRef(false)
  useEffect(() => {
    // Only a sidebar that has just been opened. The browser may call `start`
    // below between a render and this effect of it, which then still says
    // "open" of the sidebar that `start` has just collapsed.
    if (open && !latest.current.open) {
      collapsedHere.current = false
    }
    latest.current = { open, setOpen, isMobile }
  })

  useEffect(() => {
    const container = containerRef.current
    if (container === null) {
      return
    }
    // The editor is mounted on a closed tab, where nothing has a width, so
    // the surface "starts" when its container first gets one.
    const start = () => {
      if (container.clientWidth === 0) {
        return
      }
      observer.disconnect()
      const sidebar = latest.current
      if (
        sidebar.open &&
        !sidebar.isMobile &&
        container.clientWidth < SURFACE_WIDTH
      ) {
        collapsedHere.current = true
        sidebar.setOpen(false)
      }
    }
    const observer = new ResizeObserver(start)
    observer.observe(container)
    return () => {
      observer.disconnect()
      if (collapsedHere.current) {
        collapsedHere.current = false
        latest.current.setOpen(true)
      }
    }
  }, [])

  return {
    containerRef,
    fullWidth: isMobile ? undefined : !open,
    setFullWidth: (fullWidth) => setOpen(!fullWidth),
  }
}
