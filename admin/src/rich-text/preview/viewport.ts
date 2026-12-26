/**
 * The windows of a public site that a frame shows (editor.md §12.1), and the
 * part of one that a narrower container shows first. The preview's frame and
 * the history's share both.
 */
import { useEffect, useRef, type RefObject } from "react"

/** A window of the site that a frame shows. */
export interface PreviewViewport {
  /** Its width in CSS px, which the site's `@media` rules see. */
  readonly width: number
  /**
   * How far from the window's left edge its text begins, in CSS px, less a
   * little: a container that is narrower than the page shows this first.
   */
  readonly textStart: number
}

/**
 * Scrolls a frame's container sideways to the site's text, once for each
 * window.
 *
 * @param viewport - the window that the frame shows.
 * @returns the ref of the container, which scrolls sideways.
 */
export function useScrollToText({
  width,
  textStart,
}: PreviewViewport): RefObject<HTMLDivElement | null> {
  const containerRef = useRef<HTMLDivElement>(null)
  // In the middle, as a window's page is, but never past the start of the
  // text: a narrow container would show the ends of its lines.
  useEffect(() => {
    const container = containerRef.current
    if (container !== null) {
      container.scrollLeft = Math.min(
        (width - container.clientWidth) / 2,
        textStart
      )
    }
  }, [width, textStart])
  return containerRef
}
