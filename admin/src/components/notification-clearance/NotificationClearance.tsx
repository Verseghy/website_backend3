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
 * Keeps the notices above a bar fixed to the bottom of the screen while it
 * is mounted.
 *
 * The bar is measured with `getBoundingClientRect` against the screen that
 * both the bar and sonner's notices are fixed in, whose height its computed
 * `bottom` and `margin-bottom` give (`fixedScreenHeight` says why the root
 * element's `clientHeight` is not enough on a phone, and stands in only
 * when the browser gives no `bottom`). A bar that moves without changing
 * its size, which a fixed bar does only with the window, is measured again
 * on the window's `resize`.
 *
 * @returns the bar's `ref`; it relies on React 19's cleanup of a ref
 *   callback, which runs when the bar is unmounted.
 */
export function useClearedBar<T extends HTMLElement>(): RefCallback<T> {
  const { report, forget } = useContext(ReportsContext)
  return useCallback(
    (element: T | null) => {
      if (element === null) {
        return
      }
      const bar = {}
      const root = element.ownerDocument.documentElement
      const view = element.ownerDocument.defaultView
      const measure = () => {
        const { top, bottom, height } = element.getBoundingClientRect()
        const style = view?.getComputedStyle(element)
        // parseFloat reads the pixels of "8px", and gives NaN for "auto"
        // and for jsdom's empty value, which fixedScreenHeight then
        // answers with clientHeight.
        const screenHeight = fixedScreenHeight(
          {
            bottom,
            inset: Number.parseFloat(style?.bottom ?? ""),
            marginBottom: Number.parseFloat(style?.marginBottom ?? ""),
          },
          root.clientHeight
        )
        report(bar, clearanceOf({ top, height }, screenHeight))
      }
      measure()
      const observer = new ResizeObserver(measure)
      observer.observe(element)
      view?.addEventListener("resize", measure)
      return () => {
        observer.disconnect()
        view?.removeEventListener("resize", measure)
        forget(bar)
      }
    },
    [report, forget]
  )
}
