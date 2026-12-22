import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  MOBILE_NOTICE_OFFSET,
  NOTICE_BAND,
  NOTICE_OFFSET,
  clearanceOf,
  fixedScreenHeight,
  highestClearance,
  noticeOffsets,
  stickyClearanceOf,
  stickyScreenHeight,
} from "./clearance"

/** A measurement: any number, those that are not finite included. */
const anyNumber = fc.oneof(
  fc.double(),
  fc.constantFrom(Number.NaN, Infinity, -Infinity)
)

/** A screen height that a browser may report, in CSS pixels. */
const viewportHeight = fc.integer({ min: 1, max: 4000 })

describe("clearanceOf", () => {
  it.each([
    // The kit's toolbar in a 1280 × 720 window: 8 pixels above the edge.
    [{ top: 658, height: 54 }, 720, 62],
    // Its column of buttons in a phone's window.
    [{ top: 734.4, height: 102 }, 844, 110],
    // A bar at the very bottom, and one only partly on the screen.
    [{ top: 700, height: 20 }, 720, 20],
    [{ top: 710, height: 40 }, 720, 10],
  ])("gives the bar %j in a screen of %d pixels %d", (box, height, cleared) => {
    expect(clearanceOf(box, height)).toBe(cleared)
  })

  it.each([
    ["not displayed", { top: 0, height: 0 }, 720],
    ["below the screen", { top: 720, height: 54 }, 720],
    ["far below the screen", { top: 900, height: 54 }, 720],
    ["with no screen", { top: 658, height: 54 }, 0],
    ["with a measured NaN", { top: Number.NaN, height: 54 }, 720],
    ["with an endless height", { top: 658, height: Infinity }, 720],
    ["in an endless screen", { top: 658, height: 54 }, Infinity],
  ])("gives a bar %s nothing", (_case, box, height) => {
    expect(clearanceOf(box, height)).toBe(0)
  })

  it("leaves the notices at least half of the screen", () => {
    expect(clearanceOf({ top: 100, height: 620 }, 720)).toBe(360)
    expect(clearanceOf({ top: -50, height: 800 }, 721)).toBe(360)
  })

  it("is a whole number of pixels from 0 to half of the screen", () => {
    fc.assert(
      fc.property(anyNumber, anyNumber, anyNumber, (top, height, screen) => {
        const cleared = clearanceOf({ top, height }, screen)
        expect(Number.isInteger(cleared)).toBe(true)
        expect(cleared).toBeGreaterThanOrEqual(0)
        if (cleared > 0) {
          expect(cleared).toBeLessThanOrEqual(screen / 2)
        }
      })
    )
  })

  it("never puts the notices below the bar's top edge, unless the bar takes more than half of the screen", () => {
    fc.assert(
      fc.property(
        viewportHeight,
        fc.double({ min: 0, max: 1, noNaN: true }),
        fc.integer({ min: 1, max: 400 }),
        (screen, share, height) => {
          const top = screen * share
          const cleared = clearanceOf({ top, height }, screen)
          // The notices' bottom edge is at or above the bar's top edge, or
          // they keep exactly the upper half of the screen.
          expect(
            screen - cleared <= top || cleared === Math.floor(screen / 2)
          ).toBe(true)
        }
      )
    )
  })

  it("grows as the bar's top edge rises", () => {
    fc.assert(
      fc.property(
        viewportHeight,
        fc.double({ min: -1000, max: 5000, noNaN: true }),
        fc.double({ min: 0, max: 1000, noNaN: true }),
        (screen, top, rise) => {
          const lower = clearanceOf({ top, height: 10 }, screen)
          const higher = clearanceOf({ top: top - rise, height: 10 }, screen)
          expect(higher).toBeGreaterThanOrEqual(lower)
        }
      )
    )
  })
})

describe("fixedScreenHeight", () => {
  it.each([
    // The kit's toolbar in a 1280 × 720 window: `bottom-2`, no margin.
    [{ bottom: 712, inset: 8, marginBottom: 0 }, 720, 720],
    // A phone whose address bar is hidden: fixed elements stand in 812
    // pixels, while the root element keeps the 664 with the bar shown.
    [{ bottom: 804, inset: 8, marginBottom: 0 }, 664, 812],
    // A bottom margin lifts the bar's edge above its margin edge.
    [{ bottom: 700, inset: 8, marginBottom: 12 }, 720, 720],
    // An offset below the screen's edge.
    [{ bottom: 730, inset: -10, marginBottom: 0 }, 720, 720],
    // A margin that the browser gave no length for counts as none.
    [{ bottom: 712, inset: 8, marginBottom: Number.NaN }, 720, 720],
  ])("gives the bar %j, with a root of %d pixels, %d", (bar, root, height) => {
    expect(fixedScreenHeight(bar, root)).toBe(height)
  })

  it.each([
    ["is not positioned (auto)", { bottom: 712, inset: Number.NaN }],
    ["has an endless offset", { bottom: 712, inset: Infinity }],
    ["has an edge that is not a number", { bottom: Number.NaN, inset: 8 }],
    ["has an endless edge", { bottom: -Infinity, inset: 8 }],
  ])("gives the root's height for a bar that %s", (_case, edge) => {
    expect(fixedScreenHeight({ ...edge, marginBottom: 0 }, 664)).toBe(664)
  })

  it("is the bar's edge with its offset and margin, or else the root's height", () => {
    fc.assert(
      fc.property(
        anyNumber,
        anyNumber,
        anyNumber,
        anyNumber,
        (bottom, inset, marginBottom, root) => {
          const height = fixedScreenHeight(
            { bottom, inset, marginBottom },
            root
          )
          if (Number.isFinite(bottom) && Number.isFinite(inset)) {
            const margin = Number.isFinite(marginBottom) ? marginBottom : 0
            expect(height).toBe(bottom + inset + margin)
          } else {
            expect(height).toBe(root)
          }
        }
      )
    )
  })

  it("keeps the notices off a bar however much taller than the root element the screen is", () => {
    fc.assert(
      fc.property(
        // The screen of fixed elements, at least 400 pixels, so that the
        // bar takes less than half of it, and the part of it that the root
        // element's clientHeight leaves out (a hidden address bar).
        fc.integer({ min: 400, max: 4000 }),
        fc.integer({ min: 0, max: 150 }),
        // The bar's height, offset and bottom margin.
        fc.integer({ min: 1, max: 99 }),
        fc.integer({ min: 0, max: 50 }),
        fc.integer({ min: 0, max: 50 }),
        (screen, hidden, height, inset, marginBottom) => {
          const bottom = screen - inset - marginBottom
          const top = bottom - height
          const cleared = clearanceOf(
            { top, height },
            fixedScreenHeight({ bottom, inset, marginBottom }, screen - hidden)
          )
          // The notices' bottom edge is at or above the bar's top edge.
          expect(screen - cleared).toBeLessThanOrEqual(top)
        }
      )
    )
  })
})

describe("highestClearance", () => {
  it.each([
    [[], 0],
    [[62], 62],
    [[62, 110, 0], 110],
    [[Number.NaN, 40, Infinity, -5], 40],
  ])("gives of %j %d", (clearances, highest) => {
    expect(highestClearance(clearances)).toBe(highest)
  })

  it("takes the values of a map", () => {
    const bars = new Map<object, number>([
      [{}, 62],
      [{}, 30],
    ])
    expect(highestClearance(bars.values())).toBe(62)
  })

  it("is the largest finite, positive value, or 0", () => {
    fc.assert(
      fc.property(fc.array(anyNumber), (clearances) => {
        const counted = clearances.filter(
          (value) => Number.isFinite(value) && value > 0
        )
        expect(highestClearance(clearances)).toBe(Math.max(0, ...counted))
      })
    )
  })
})

describe("noticeOffsets", () => {
  it("are sonner's own while no bar is shown", () => {
    expect(noticeOffsets(0)).toEqual({
      offset: { bottom: 24 },
      mobileOffset: { bottom: 16 },
    })
    expect([NOTICE_OFFSET, MOBILE_NOTICE_OFFSET]).toEqual([24, 16])
  })

  it("stand that far above the bar", () => {
    expect(noticeOffsets(62)).toEqual({
      offset: { bottom: 86 },
      mobileOffset: { bottom: 78 },
    })
  })

  it.each([-10, Number.NaN, Infinity, -Infinity])(
    "count the clearance %d as 0",
    (clearance) => {
      expect(noticeOffsets(clearance)).toEqual(noticeOffsets(0))
    }
  )

  /**
   * Any clearance up to a million pixels: to a huge double, adding 24 or 16
   * adds nothing, and the difference of 8 would be lost.
   */
  const clearances = fc.oneof(
    fc.double({ min: -1e6, max: 1e6 }),
    fc.constantFrom(Number.NaN, Infinity, -Infinity)
  )

  /**
   * Asserts that the offsets of `clearance` name only the bottom, which
   * stands at least sonner's own offset high, and that the two stand
   * sonner's 8 pixels apart, to the precision of a double.
   *
   * Each sum is rounded to its own precision, one unit in its last place,
   * and the two differ where only one of them has passed a power of two: for
   * a clearance of 10.11 pixels, 24 + 10.11 lies above 32 and 16 + 10.11
   * below it. The difference of the two sums is exact (Sterbenz: the larger
   * one is at most twice the smaller), so it is off by those two roundings
   * only, at most one unit in the last place of the larger sum, which is at
   * most `Number.EPSILON` times that sum.
   *
   * @param clearance - the clearance that the offsets are raised by.
   */
  function expectBottomOnly(clearance: number): void {
    const { offset, mobileOffset } = noticeOffsets(clearance)
    expect(Object.keys(offset)).toEqual(["bottom"])
    expect(Object.keys(mobileOffset)).toEqual(["bottom"])
    const apart = offset.bottom - mobileOffset.bottom
    expect(
      Math.abs(apart - (NOTICE_OFFSET - MOBILE_NOTICE_OFFSET))
    ).toBeLessThanOrEqual(Number.EPSILON * offset.bottom)
    expect(offset.bottom).toBeGreaterThanOrEqual(NOTICE_OFFSET)
  }

  it("name only the bottom, so that the other sides keep sonner's defaults", () => {
    fc.assert(fc.property(clearances, expectBottomOnly))
  })

  it("stand 8 pixels apart to a double's precision for fast-check's seed 2042705384", () => {
    // The seed made the property fail when it compared the difference with
    // 8 exactly: it shrank to this clearance, whose offsets are
    // 7.9999999999999964 pixels apart. The value stays here in case another
    // release of fast-check draws other values from the seed.
    expectBottomOnly(10.112658297871153)
    fc.assert(fc.property(clearances, expectBottomOnly), { seed: 2042705384 })
  })

  it("stand exactly 8 pixels apart for a whole number of pixels, as every clearance of clearanceOf is", () => {
    fc.assert(
      fc.property(fc.integer({ min: 0, max: 1_000_000 }), (clearance) => {
        const { offset, mobileOffset } = noticeOffsets(clearance)
        expect(offset.bottom).toBe(NOTICE_OFFSET + clearance)
        expect(mobileOffset.bottom).toBe(MOBILE_NOTICE_OFFSET + clearance)
      })
    )
  })
})

describe("stickyScreenHeight", () => {
  it.each([
    // A desktop window: the root element and the window agree.
    [720, 720, 720],
    // A phone whose address bar is hidden: the window has grown.
    [664, 812, 812],
    // No window, as in a test: the root element's height.
    [720, Number.NaN, 720],
    [720, 0, 720],
    [720, -5, 720],
    [Number.NaN, 700, 700],
  ])("gives a root of %d and a window of %d %d", (root, window, height) => {
    expect(stickyScreenHeight(root, window)).toBe(height)
  })

  it("is never lower than the root element, nor than a window that has a height", () => {
    fc.assert(
      fc.property(viewportHeight, anyNumber, (root, window) => {
        const height = stickyScreenHeight(root, window)
        expect(height).toBeGreaterThanOrEqual(root)
        if (Number.isFinite(window) && window > 0) {
          expect(height).toBeGreaterThanOrEqual(window)
          expect([root, window]).toContain(height)
        } else {
          expect(height).toBe(root)
        }
      })
    )
  })
})

describe("stickyClearanceOf", () => {
  it.each([
    // A form's toolbar stuck to the bottom of a 1280 × 720 window: its
    // buttons from 684 to 720, under a notice from 642 to 696.
    [{ top: 676, bottom: 720, height: 44 }, 720, 44],
    // Its phone form, with padding above and below the buttons.
    [{ top: 776, bottom: 844, height: 68 }, 844, 68],
    // Scrolled past the end of the form: in the page, but in the band.
    [{ top: 552, bottom: 596, height: 44 }, 720, 168],
    // Its bottom edge on the band's upper edge is out of it.
    [{ top: 532, bottom: 576, height: 44 }, 720, 0],
    // Higher up the page, and below the screen.
    [{ top: 300, bottom: 344, height: 44 }, 720, 0],
    [{ top: 730, bottom: 774, height: 44 }, 720, 0],
  ])("gives the bar %j in a screen of %d pixels %d", (box, height, cleared) => {
    expect(stickyClearanceOf(box, height)).toBe(cleared)
  })

  it.each([
    ["a NaN bottom", { top: 676, bottom: Number.NaN, height: 44 }],
    ["an infinite bottom", { top: 676, bottom: Infinity, height: 44 }],
    ["no height", { top: 720, bottom: 720, height: 0 }],
    ["a NaN top", { top: Number.NaN, bottom: 720, height: 44 }],
  ])("gives a bar with %s 0", (_, box) => {
    expect(stickyClearanceOf(box, 720)).toBe(0)
  })

  it("is the fixed bar's clearance in the band, and 0 above it", () => {
    fc.assert(
      fc.property(
        viewportHeight,
        fc.double({ min: -4000, max: 8000, noNaN: true }),
        fc.double({ min: 0, max: 400, noNaN: true }),
        (screen, top, height) => {
          const box = { top, bottom: top + height, height }
          const cleared = stickyClearanceOf(box, screen)
          if (box.bottom > screen - NOTICE_OFFSET - NOTICE_BAND) {
            expect(cleared).toBe(clearanceOf(box, screen))
          } else {
            expect(cleared).toBe(0)
          }
        }
      )
    )
  })

  it("never leaves a bar in the band under the notices, unless it takes more than half of the screen", () => {
    fc.assert(
      fc.property(
        viewportHeight,
        fc.integer({ min: -100, max: 4000 }),
        fc.integer({ min: 1, max: 400 }),
        (screen, top, height) => {
          const bottom = top + height
          fc.pre(top < screen && height <= screen / 2 && top >= screen / 2)
          fc.pre(bottom > screen - NOTICE_OFFSET - NOTICE_BAND)
          const cleared = stickyClearanceOf({ top, bottom, height }, screen)
          // The notices' bottom edge stands at or above the bar's top edge.
          expect(screen - NOTICE_OFFSET - cleared).toBeLessThanOrEqual(top)
        }
      )
    )
  })
})
