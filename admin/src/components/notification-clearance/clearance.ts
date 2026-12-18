/**
 * Where the notices at the bottom of the screen stand when a bar is fixed
 * there, such as the toolbar of a list's selected rows: above the bar, never
 * on it.
 *
 * sonner puts the notices at the bottom centre, 24 pixels above the edge of
 * the screen (16 in a window up to 600 pixels wide), draws them over every
 * other element, and keeps them open while the pointer is on them. A bar at
 * the bottom would be under them, its buttons out of reach for as long as a
 * notice is open. So the bar's top edge counts as the bottom of the screen
 * for the notices: the bar's clearance, how far its top edge is from the
 * bottom edge of the screen, is added to their bottom offset. The notices
 * move up by that much, as one stack: their order, their time, the pointer
 * pause and the focus of a button in them stay as they were, and the
 * notices at the top (the lasting notices of `refusal-notice.tsx`) do not
 * move at all.
 *
 * These are the pure rules. `NotificationClearance.tsx` measures the bars
 * and hands the offsets to the kit's `Notification`.
 */

/**
 * The bottom offset of the notices, in CSS pixels, in a window wider than
 * 600 pixels: sonner's own (`VIEWPORT_OFFSET` of sonner 2.0.8, which the
 * package does not export), so that nothing moves while no bar is shown.
 */
export const NOTICE_OFFSET = 24

/**
 * The bottom offset of the notices in a window up to 600 pixels wide:
 * sonner's own (`MOBILE_VIEWPORT_OFFSET`), for the same reason.
 */
export const MOBILE_NOTICE_OFFSET = 16

/** The part of a bar's box that its clearance depends on, in CSS pixels. */
export interface BarBox {
  /** The distance of the bar's top edge from the top of the screen. */
  readonly top: number
  /** The bar's height; zero while it is not displayed. */
  readonly height: number
}

/** Where the bottom edge of a fixed bar stands, in CSS pixels. */
export interface BarBottom {
  /**
   * The distance of the bar's bottom edge from the top of the screen, as
   * `getBoundingClientRect` gives it.
   */
  readonly bottom: number
  /**
   * The bar's computed `bottom`, as `getComputedStyle` gives it: the
   * distance of its margin edge from the bottom of the screen that it is
   * fixed in. Not a number when the browser gives no length, as for a bar
   * that is not positioned (`auto`) or in a test without a layout (an
   * empty value).
   */
  readonly inset: number
  /** The bar's computed `margin-bottom`; not a number counts as 0. */
  readonly marginBottom: number
}

/**
 * The height of the screen that a fixed bar, and sonner's notices, stand in.
 *
 * Mostly the root element's `clientHeight`, but not on a phone whose browser
 * hides its address bar while the page scrolls. The screen of fixed elements
 * then grows by the address bar's height, so the bar and the notices move
 * down to the new bottom edge, while `clientHeight` keeps the height with
 * the address bar shown: it is the height of the initial containing block,
 * which Chrome does not resize with the address bar
 * (https://developer.chrome.com/blog/url-bar-resizing), and other phone
 * browsers whose bars slide away may keep it too. Against `clientHeight`,
 * the bar would seem lower by the address bar's height, and the notices
 * would cover its top. So the bar's own position gives the height: the
 * screen that it is fixed in ends its `bottom` offset and its bottom margin
 * below its bottom edge. A transform that moves the bar up or down, as a
 * slide-in does, moves its top and bottom edges alike, so the clearance
 * stays that of the bar's place without it.
 *
 * @param bar - where the bar's bottom edge stands.
 * @param rootHeight - the root element's `clientHeight`, which counts when
 *   the bar's edge or its `bottom` offset is not a finite number.
 * @returns the height in CSS pixels.
 */
export function fixedScreenHeight(bar: BarBottom, rootHeight: number): number {
  const { bottom, inset, marginBottom } = bar
  if (!Number.isFinite(bottom) || !Number.isFinite(inset)) {
    return rootHeight
  }
  return bottom + inset + (Number.isFinite(marginBottom) ? marginBottom : 0)
}

/**
 * How far the notices must stand above the bottom of the screen to clear a
 * bar.
 *
 * At most half of the screen: the notices keep the other half, so that they
 * stay on the screen and can be read, even beside a bar that is taller than
 * any that the admin has.
 *
 * @param box - the bar's box, as `getBoundingClientRect` gives it.
 * @param viewportHeight - the height of the screen that the bar and the
 *   notices are fixed in ({@link fixedScreenHeight}).
 * @returns the distance of the bar's top edge from the bottom of the
 *   screen, rounded up to a whole pixel; 0 for a bar that is not displayed
 *   or lies below the screen, and for a measurement that is not a finite
 *   number.
 */
export function clearanceOf(box: BarBox, viewportHeight: number): number {
  const { top, height } = box
  if (
    !Number.isFinite(top) ||
    !Number.isFinite(height) ||
    !Number.isFinite(viewportHeight) ||
    height <= 0 ||
    viewportHeight <= 0
  ) {
    return 0
  }
  const clearance = Math.ceil(viewportHeight - top)
  return Math.min(Math.max(clearance, 0), Math.floor(viewportHeight / 2))
}

/**
 * The clearance that every shown bar needs at once.
 *
 * @param clearances - the clearance of each shown bar.
 * @returns the largest one, or 0 for none; a value that is not a finite,
 *   positive number counts as 0.
 */
export function highestClearance(clearances: Iterable<number>): number {
  let highest = 0
  for (const clearance of clearances) {
    if (Number.isFinite(clearance) && clearance > highest) {
      highest = clearance
    }
  }
  return highest
}

/** The bottom offsets of the notices, as sonner's `Toaster` takes them. */
export interface NoticeOffsets {
  /** The offset in a window wider than 600 pixels (`offset`). */
  readonly offset: { readonly bottom: number }
  /** The offset in a window up to 600 pixels wide (`mobileOffset`). */
  readonly mobileOffset: { readonly bottom: number }
}

/**
 * The bottom offsets of the notices beside the bars.
 *
 * Only the bottom one changes: sonner gives a side that the object leaves
 * out its own default, so the notices at the top and the sides stay where
 * they were.
 *
 * @param clearance - the clearance of the shown bars
 *   ({@link highestClearance}); a value that is not a finite, positive
 *   number counts as 0.
 * @returns sonner's offsets, raised by the clearance.
 */
export function noticeOffsets(clearance: number): NoticeOffsets {
  const lift = Number.isFinite(clearance) && clearance > 0 ? clearance : 0
  return {
    offset: { bottom: NOTICE_OFFSET + lift },
    mobileOffset: { bottom: MOBILE_NOTICE_OFFSET + lift },
  }
}
