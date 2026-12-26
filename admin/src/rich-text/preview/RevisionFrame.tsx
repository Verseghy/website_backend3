/**
 * The frame that shows one version of a body in the history panel
 * (editor.md §12.3), with nothing allowed in it.
 *
 * - **Isolation.** The empty sandbox gives the document an origin of its own.
 *   The admin cannot look into it, and it cannot reach the admin.
 * - **Height.** For the same reason the content's height cannot be measured,
 *   and no script in the frame can tell it. Measuring the version in another
 *   frame first, one with `allow-same-origin`, would give up what this one is
 *   for. So the height is a part of the window's, the same for the two
 *   versions that stand beside each other, and a longer one scrolls inside.
 * - **Keyboard.** The document's body is a stop of the Tab key, so that the
 *   arrow keys can scroll it (`revisionDocument`). Nothing else in it takes
 *   the focus, so the next Tab leaves the frame.
 */
import { REVISION_SANDBOX } from "./preview-document"
import { useScrollToText, type PreviewViewport } from "./viewport"

/** The props of {@link RevisionFrame}. */
export interface RevisionFrameProps {
  /** The document (`revisionDocument`). */
  readonly srcDoc: string
  /** The window that the site gets. */
  readonly viewport: PreviewViewport
  /**
   * Whether the window is as narrow as its place, and the viewport's width
   * only the most that it has. The site's text then never ends outside it.
   */
  readonly isFluid: boolean
  /** What a screen reader calls the frame, translated. */
  readonly title: string
}

/**
 * The frame in its container, which scrolls sideways when the window is wider.
 *
 * @param props - see {@link RevisionFrameProps}.
 * @returns the container with the frame.
 */
export function RevisionFrame({
  srcDoc,
  viewport,
  isFluid,
  title,
}: RevisionFrameProps) {
  const containerRef = useScrollToText(viewport)
  const { width } = viewport
  return (
    <div
      ref={containerRef}
      className="overflow-x-auto rounded-md border border-border bg-muted"
    >
      {/* White under the dark theme too: the site has no dark mode. */}
      <iframe
        // A new frame for each document, so that no version leaves anything
        // for the next one, such as the place that it was scrolled to.
        key={srcDoc}
        title={title}
        sandbox={REVISION_SANDBOX}
        srcDoc={srcDoc}
        className="mx-auto block h-[60vh] min-h-80 bg-white"
        style={isFluid ? { width: "100%", maxWidth: width } : { width }}
      />
    </div>
  )
}
