/**
 * Keeps the notices at the bottom of the screen above the bars that are
 * fixed there (`clearance.ts` has the rule and the reason).
 *
 * - `NotificationClearanceProvider` stands around the signed-in pages
 *   (`src/layout/AppLayout.tsx`), so that a page's bars and the layout's
 *   notices share it.
 * - A bar fixed to the bottom of the screen passes `useClearedBar()` as its
 *   `ref`: the kit's toolbar of the selected rows does
 *   (`src/components/admin/bulk-actions-toolbar.tsx`), so every list with
 *   tick boxes has it. The hook measures the bar when it is mounted,
 *   whenever its size changes (in a narrow window the toolbar stacks its
 *   buttons, and a resource may add buttons of its own) and whenever the
 *   window's size does, and forgets it when it is unmounted.
 * - A bar that stands in the page and sticks to the bottom of the screen
 *   while the page is scrolled past it passes `useClearedStickyBar()`: the
 *   kit's `FormToolbar` does (`src/components/admin/simple-form.tsx`), so
 *   the save buttons of every form stay in reach. It is measured again
 *   whenever the page scrolls or the content around it changes its height
 *   too, and counts only while its bottom edge is in the notices' band.
 * - The kit's `Notification` passes `useNoticeOffsets()` to sonner's
 *   `Toaster` (`src/components/admin/notification.tsx`).
 *
 * Outside the provider, on the sign-in page and in a unit test that renders
 * a screen alone, there is no bar to clear, and the offsets are sonner's own.
 *
 * The offsets and the bars' reports are two contexts: a bar reads only the
 * second, which never changes, so that its own report does not render it
 * again.
 */
import {
  createContext,
  useCallback,
  useContext,
  useMemo,
  useState,
  type ReactNode,
  type RefCallback,
} from "react"

import {
  clearanceOf,
  fixedScreenHeight,
  highestClearance,
  noticeOffsets,
  stickyClearanceOf,
  stickyScreenHeight,
  type NoticeOffsets,
} from "./clearance"

/** What a bar tells the provider. */
interface BarReports {
  /**
   * Notes a bar's clearance.
   *
   * @param bar - the bar's key, the same object while it is mounted.
   * @param clearance - its clearance, from `clearanceOf`.
   */
  readonly report: (bar: object, clearance: number) => void
  /**
   * Forgets a bar that is no longer shown.
   *
   * @param bar - the bar's key.
   */
  readonly forget: (bar: object) => void
}

/** The offsets of the notices while no bar is shown. */
const NO_BAR_OFFSETS = noticeOffsets(0)

/** The offsets that the kit's `Notification` reads. */
const OffsetsContext = createContext<NoticeOffsets>(NO_BAR_OFFSETS)

/** The reports of the bars; outside the provider, nobody listens. */
const ReportsContext = createContext<BarReports>({
  report: () => {},
  forget: () => {},
})

/**
 * Collects the clearances of the bars shown inside it.
 *
 * @param props.children - the signed-in pages, with the kit's layout.
 * @returns the children, with both contexts.
 */
export function NotificationClearanceProvider({
  children,
}: {
  readonly children: ReactNode
}) {
  const [bars, setBars] = useState<ReadonlyMap<object, number>>(() => new Map())
  const report = useCallback((bar: object, clearance: number) => {
    setBars((current) => {
      if (current.get(bar) === clearance) {
        return current
      }
      return new Map(current).set(bar, clearance)
    })
  }, [])
  const forget = useCallback((bar: object) => {
    setBars((current) => {
      if (!current.has(bar)) {
        return current
      }
      const next = new Map(current)
      next.delete(bar)
      return next
    })
  }, [])
  const reports = useMemo(() => ({ report, forget }), [report, forget])
  const clearance = highestClearance(bars.values())
  const offsets = useMemo(() => noticeOffsets(clearance), [clearance])
  return (
    <ReportsContext value={reports}>
      <OffsetsContext value={offsets}>{children}</OffsetsContext>
    </ReportsContext>
  )
}

/**
 * The bottom offsets of the notices beside the bars that are shown.
 *
 * @returns the `offset` and `mobileOffset` of sonner's `Toaster`.
 */
export function useNoticeOffsets(): NoticeOffsets {
  return useContext(OffsetsContext)
}

/**
 * Measures where a bar stands and how far the notices must stand above it.
 *
 * @param element - the bar.
 * @returns its clearance, in CSS pixels.
 */
type Clearance = (element: HTMLElement) => number

/**
 * The clearance of a bar fixed to the bottom of the screen: measured with
 * `getBoundingClientRect` against the screen that both the bar and sonner's
 * notices are fixed in, whose height its computed `bottom` and
 * `margin-bottom` give (`fixedScreenHeight` says why the root element's
 * `clientHeight` is not enough on a phone, and stands in only when the
 * browser gives no `bottom`).
 *
 * @param element - the bar.
 * @returns its clearance.
 */
const fixedBarClearance: Clearance = (element) => {
  const { top, bottom, height } = element.getBoundingClientRect()
  const style = element.ownerDocument.defaultView?.getComputedStyle(element)
  // parseFloat reads the pixels of "8px", and gives NaN for "auto" and for
  // jsdom's empty value, which fixedScreenHeight then answers with
  // clientHeight.
  const screenHeight = fixedScreenHeight(
    {
      bottom,
      inset: Number.parseFloat(style?.bottom ?? ""),
      marginBottom: Number.parseFloat(style?.marginBottom ?? ""),
    },
    element.ownerDocument.documentElement.clientHeight
  )
  return clearanceOf({ top, height }, screenHeight)
}

/**
 * The clearance of a sticky bar, which stands in the page and sticks to the
 * bottom of the screen while the page is scrolled past it: measured with
 * `getBoundingClientRect` against the window's height (`stickyScreenHeight`),
 * and counted only while the bar's bottom edge is in the notices' band
 * (`stickyClearanceOf`).
 *
 * @param element - the bar.
 * @returns its clearance.
 */
const stickyBarClearance: Clearance = (element) => {
  const { top, bottom, height } = element.getBoundingClientRect()
  const screenHeight = stickyScreenHeight(
    element.ownerDocument.documentElement.clientHeight,
    element.ownerDocument.defaultView?.innerHeight ?? Number.NaN
  )
  return stickyClearanceOf({ top, bottom, height }, screenHeight)
}

/**
 * Reports a bar's clearance while it is mounted, measuring it when it is
 * mounted, whenever its size changes (in a narrow window a toolbar stacks
 * its buttons, and a resource may add buttons of its own) and whenever the
 * window's size does, and, for a bar that moves with the page, whenever
 * the page or a box in it scrolls, at most once a frame, and whenever an
 * element that it stands in changes its size.
 *
 * The last one is how a bar in the page moves without a scroll: the messages
 * of a refused save, another tab or a field that loads late make the form
 * above it higher, and push it down into the notices' band. The elements
 * around the bar grow with that content, so their sizes tell it.
 *
 * @param clearance - how the bar is measured; the same function on every
 *   render.
 * @param movesWithPage - whether the bar stands in the page, and so moves
 *   when the page scrolls or the content around it grows.
 * @returns the bar's `ref`; it relies on React 19's cleanup of a ref
 *   callback, which runs when the bar is unmounted.
 */
function useReportedBar<T extends HTMLElement>(
  clearance: Clearance,
  movesWithPage: boolean
): RefCallback<T> {
  const { report, forget } = useContext(ReportsContext)
  return useCallback(
    (element: T | null) => {
      if (element === null) {
        return
      }
      const bar = {}
      const document = element.ownerDocument
      const view = document.defaultView
      const measure = () => {
        report(bar, clearance(element))
      }
      let frame: number | undefined
      const measureOnNextFrame = () => {
        if (view === null || frame !== undefined) {
          return
        }
        frame = view.requestAnimationFrame(() => {
          frame = undefined
          measure()
        })
      }
      measure()
      const observer = new ResizeObserver(measure)
      observer.observe(element)
      view?.addEventListener("resize", measure)
      if (movesWithPage) {
        for (
          let around = element.parentElement;
          around !== null;
          around = around.parentElement
        ) {
          observer.observe(around)
        }
        // A box's scroll does not bubble, so the document hears it only in
        // the capture phase.
        document.addEventListener("scroll", measureOnNextFrame, {
          capture: true,
          passive: true,
        })
      }
      return () => {
        observer.disconnect()
        view?.removeEventListener("resize", measure)
        if (movesWithPage) {
          document.removeEventListener("scroll", measureOnNextFrame, {
            capture: true,
          })
        }
        if (frame !== undefined) {
          view?.cancelAnimationFrame(frame)
        }
        forget(bar)
      }
    },
    [report, forget, clearance, movesWithPage]
  )
}

/**
 * Keeps the notices above a bar fixed to the bottom of the screen while it
 * is mounted.
 *
 * A bar that moves without changing its size, which a fixed bar does only
 * with the window, is measured again on the window's `resize`.
 *
 * @returns the bar's `ref`; it relies on React 19's cleanup of a ref
 *   callback, which runs when the bar is unmounted.
 */
export function useClearedBar<T extends HTMLElement>(): RefCallback<T> {
  return useReportedBar<T>(fixedBarClearance, false)
}

/**
 * Keeps the notices above a sticky bar while it is mounted and its bottom
 * edge is in their band: a form's toolbar, which sticks to the bottom of
 * the screen while the form is longer than the window
 * (`src/components/admin/simple-form.tsx`).
 *
 * The bar moves with the page until it sticks, so it is also measured again
 * whenever the page scrolls, and whenever an element that it stands in
 * changes its size, as a form does when a refused save shows its messages.
 *
 * @returns the bar's `ref`; it relies on React 19's cleanup of a ref
 *   callback, which runs when the bar is unmounted.
 */
export function useClearedStickyBar<T extends HTMLElement>(): RefCallback<T> {
  return useReportedBar<T>(stickyBarClearance, true)
}
