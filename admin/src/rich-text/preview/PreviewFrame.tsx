/**
 * The frame that shows a preview's document (editor.md §12), at the width of
 * a site's window, as high as its content.
 *
 * - **Width.** The site chooses its sizes by the width of the window, which in
 *   a frame is the frame's own width. So the frame has the width of a desktop
 *   window or of a phone, whatever room the admin has for it, and scrolls
 *   sideways in its own container.
 * - **Height.** The page of the admin scrolls, not the frame: a frame with a
 *   scrollbar of its own would catch the wheel in the middle of the form. The
 *   content's height is measured from outside, since no script runs inside,
 *   and again whenever it changes, as when an image has loaded.
 */
import { useEffect, useRef, useState } from "react"

import { PREVIEW_PAGE, PREVIEW_SANDBOX } from "./preview-document"

/** A window of the site that the preview shows. */
export interface PreviewViewport {
  /** Its width in CSS px, which the site's `@media` rules see. */
  readonly width: number
  /**
   * How far from the window's left edge its text begins, in CSS px, less a
   * little: a container that is narrower than the page shows this first.
   */
  readonly textStart: number
}

/** The frame's height in px until its content is measured. */
const FIRST_HEIGHT = 480

/**
 * The highest frame in px; what is longer scrolls inside it. No real body is
 * near it. A length in `vh`, which the server refuses but an uncleaned body
 * may have, grows with the frame, which would grow with it for ever.
 */
export const MAX_HEIGHT = 50_000

/** The props of {@link PreviewFrame}. */
export interface PreviewFrameProps {
  /** The document (`previewDocument`). */
  readonly srcDoc: string
  /** The window that the site gets. */
  readonly viewport: PreviewViewport
  /** What a screen reader calls the frame, translated. */
  readonly title: string
}

/**
 * The frame in its container.
 *
 * @param props - see {@link PreviewFrameProps}.
 * @returns the container with the frame.
 */
export function PreviewFrame({
  srcDoc,
  viewport: { width, textStart },
  title,
}: PreviewFrameProps) {
  const containerRef = useRef<HTMLDivElement>(null)
  const frameRef = useRef<HTMLIFrameElement>(null)
  const [height, setHeight] = useState(FIRST_HEIGHT)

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

  useEffect(() => {
    const frame = frameRef.current
    if (frame === null) {
      return
    }
    let page: Element | undefined
    let nextTry = 0
    const observer = new ResizeObserver(() => {
      const root = frame.contentDocument?.documentElement
      const content = page?.getBoundingClientRect().height ?? 0
      // Nothing has a height in a closed tab of the form.
      if (root === undefined || content === 0) {
        return
      }
      // A page that is wider than its window scrolls sideways, and the
      // scrollbar takes some of the frame's height.
      const scrollbar = frame.clientHeight - root.clientHeight
      setHeight(Math.min(Math.ceil(content) + scrollbar, MAX_HEIGHT))
    })
    // `load` comes only after the last image and embed, which may take long
    // or never come. The document is there much earlier, but says so only
    // inside the frame, so it is looked for.
    const find = () => {
      page = frame.contentDocument?.querySelector(PREVIEW_PAGE) ?? undefined
      if (page === undefined) {
        nextTry = requestAnimationFrame(find)
      } else {
        observer.observe(page)
      }
    }
    find()
    return () => {
      cancelAnimationFrame(nextTry)
      observer.disconnect()
    }
  }, [srcDoc])

  return (
    <div ref={containerRef} className="overflow-x-auto rounded-b-md bg-muted">
      {/* White under the dark theme too: the site has no dark mode. */}
      <iframe
        // A new frame for each document: the search above would otherwise find
        // the old one, which stays until the new one is there.
        key={srcDoc}
        ref={frameRef}
        title={title}
        sandbox={PREVIEW_SANDBOX}
        srcDoc={srcDoc}
        className="mx-auto block bg-white"
        style={{ width, height }}
      />
    </div>
  )
}
