/**
 * The clearance of the notices with bars that a test measures itself: jsdom
 * lays nothing out, so each bar says where it stands in `data-top` and
 * `data-height`, which the stubbed `getBoundingClientRect` reads, the
 * screen is 720 pixels high, and the test calls the `ResizeObserver`'s
 * callback itself. jsdom computes no `bottom` from a stylesheet, so a bar
 * is measured against the root element's `clientHeight`, unless the test
 * gives it a `bottom` of its own, as the browser computes one for a fixed
 * bar. The kit's toolbar and `Notification` with the whole admin are in
 * `src/resources/trash/delete-selected.test.tsx`.
 */
import { act, render, screen } from "@testing-library/react"
import { useState } from "react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import {
  NotificationClearanceProvider,
  useClearedBar,
  useClearedStickyBar,
  useNoticeOffsets,
} from "./NotificationClearance"

/** The height of the screen in every test. */
const SCREEN = 720

/** A `ResizeObserver` whose callback the test calls. */
class FakeResizeObserver {
  /** Every observer made, in order. */
  static made: FakeResizeObserver[] = []

  /**
   * Tells every observer of an element that its size changed.
   *
   * @param element - the element; one that nothing observes tells nobody.
   */
  static resize(element: Element) {
    for (const observer of FakeResizeObserver.made) {
      if (observer.observed.has(element)) {
        observer.callback()
      }
    }
  }

  /** The elements that it observes. */
  readonly observed = new Set<Element>()
  /** Whether it was disconnected. */
  disconnected = false
  /** What a size change calls. */
  readonly callback: () => void

  /** @param callback - what a size change calls. */
  constructor(callback: () => void) {
    this.callback = callback
    FakeResizeObserver.made.push(this)
  }

  /** @param element - the element to observe. */
  observe(element: Element) {
    this.observed.add(element)
  }

  /** @param element - the element to stop observing. */
  unobserve(element: Element) {
    this.observed.delete(element)
  }

  /** Stops observing every element. */
  disconnect() {
    this.observed.clear()
    this.disconnected = true
  }
}

beforeEach(() => {
  FakeResizeObserver.made = []
  vi.stubGlobal("ResizeObserver", FakeResizeObserver)
  vi.spyOn(document.documentElement, "clientHeight", "get").mockReturnValue(
    SCREEN
  )
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(
    function (this: HTMLElement) {
      const top = Number(this.dataset.top ?? 0)
      const height = Number(this.dataset.height ?? 0)
      const box = { x: 0, y: top, top, left: 0, width: 300, height }
      return { ...box, right: 300, bottom: top + height, toJSON: () => box }
    }
  )
})

afterEach(() => {
  FakeResizeObserver.made = []
})

/** Shows the offsets of the notices, as the `Toaster` gets them. */
function Offsets() {
  const { offset, mobileOffset } = useNoticeOffsets()
  return (
    <output aria-label="offsets">
      {`${String(offset.bottom)} ${String(mobileOffset.bottom)}`}
    </output>
  )
}

/**
 * A bar fixed to the bottom, measured by the hook.
 *
 * @param props.top - its top edge, from the top of the screen.
 * @param props.height - its height.
 * @param props.inset - its CSS `bottom`, if it has one.
 * @returns the bar.
 */
function Bar({
  top,
  height,
  inset,
}: {
  readonly top: number
  readonly height: number
  readonly inset?: string
}) {
  const ref = useClearedBar<HTMLDivElement>()
  return (
    <div
      ref={ref}
      data-testid="bar"
      data-top={top}
      data-height={height}
      style={inset === undefined ? undefined : { bottom: inset }}
    />
  )
}

/** The text of {@link Offsets}. */
const offsets = () => screen.getByRole("status", { name: "offsets" })

describe("useNoticeOffsets", () => {
  it("gives sonner's own offsets while no bar is shown", () => {
    render(
      <NotificationClearanceProvider>
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("24 16")
  })

  it("gives sonner's own offsets outside the provider, where a bar is not measured", () => {
    render(
      <>
        <Bar top={658} height={54} />
        <Offsets />
      </>
    )
    expect(offsets()).toHaveTextContent("24 16")
    expect(FakeResizeObserver.made).toHaveLength(1)
  })
})

describe("useClearedBar", () => {
  it("lifts the notices above a bar while it is mounted", () => {
    const { rerender } = render(
      <NotificationClearanceProvider>
        <Bar top={658} height={54} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    // The bar's top edge is 62 pixels above the bottom of the screen.
    expect(offsets()).toHaveTextContent("86 78")
    const [observer] = FakeResizeObserver.made
    expect([...observer.observed]).toEqual([screen.getByTestId("bar")])

    rerender(
      <NotificationClearanceProvider>
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("24 16")
    expect(observer.disconnected).toBe(true)
  })

  it("measures the bar against the screen that it is fixed in, also when the root element is shorter", () => {
    // A phone whose address bar is hidden: fixed elements stand in 812
    // pixels, while the root element keeps the 664 with the address bar
    // shown. The bar's bottom edge is 8 pixels above the screen's.
    vi.spyOn(document.documentElement, "clientHeight", "get").mockReturnValue(
      664
    )
    render(
      <NotificationClearanceProvider>
        <Bar top={702} height={102} inset="8px" />
        <Offsets />
      </NotificationClearanceProvider>
    )
    // Its top edge is 110 pixels above the bottom of the screen; against
    // the root element it would seem below it, and the notices would not
    // move.
    expect(offsets()).toHaveTextContent("134 126")
  })

  it("measures the bar again when its size changes", () => {
    render(
      <NotificationClearanceProvider>
        <Bar top={658} height={54} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    // A narrow window stacks the buttons: the bar grows upwards.
    const bar = screen.getByTestId("bar")
    bar.dataset.top = "610"
    bar.dataset.height = "102"
    act(() => {
      FakeResizeObserver.made[0].callback()
    })
    expect(offsets()).toHaveTextContent("134 126")
  })

  it("measures the bar again when the window's size changes", () => {
    render(
      <NotificationClearanceProvider>
        <Bar top={658} height={54} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    screen.getByTestId("bar").dataset.top = "640"
    act(() => {
      window.dispatchEvent(new Event("resize"))
    })
    expect(offsets()).toHaveTextContent("104 96")
  })

  it("stops listening to the window once the bar is gone", () => {
    const removed = vi.spyOn(window, "removeEventListener")
    const { unmount } = render(
      <NotificationClearanceProvider>
        <Bar top={658} height={54} />
      </NotificationClearanceProvider>
    )
    unmount()
    expect(removed).toHaveBeenCalledWith("resize", expect.any(Function))
  })

  it("clears the highest of several bars, and the other one when that goes", () => {
    /** Two bars, of which a button hides the higher one. */
    function TwoBars() {
      const [high, setHigh] = useState(true)
      return (
        <>
          <Bar top={658} height={54} />
          {high ? <Bar top={600} height={40} /> : null}
          <button type="button" onClick={() => setHigh(false)}>
            hide
          </button>
          <Offsets />
        </>
      )
    }
    render(
      <NotificationClearanceProvider>
        <TwoBars />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("144 136")
    act(() => {
      screen.getByRole("button", { name: "hide" }).click()
    })
    expect(offsets()).toHaveTextContent("86 78")
  })

  it("leaves the notices where they are for a bar that is not displayed", () => {
    render(
      <NotificationClearanceProvider>
        <Bar top={0} height={0} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("24 16")
  })
})

/**
 * A form's toolbar, which stands in the page and sticks to the bottom of
 * the screen, measured by the sticky hook.
 *
 * @param props.top - its top edge, from the top of the screen.
 * @param props.height - its height.
 * @returns the bar.
 */
function StickyBar({
  top,
  height,
}: {
  readonly top: number
  readonly height: number
}) {
  const ref = useClearedStickyBar<HTMLDivElement>()
  return (
    <div ref={ref} data-testid="sticky" data-top={top} data-height={height} />
  )
}

describe("useClearedStickyBar", () => {
  /** The frames that the hook asked for, which the test runs itself. */
  let frames: Map<number, FrameRequestCallback>

  beforeEach(() => {
    frames = new Map()
    let next = 1
    vi.stubGlobal("innerHeight", SCREEN)
    vi.spyOn(window, "requestAnimationFrame").mockImplementation((callback) => {
      const id = next++
      frames.set(id, callback)
      return id
    })
    vi.spyOn(window, "cancelAnimationFrame").mockImplementation((id) => {
      frames.delete(id)
    })
  })

  /** Runs the frames that the hook asked for. */
  const runFrames = () => {
    act(() => {
      const due = [...frames.values()]
      frames.clear()
      due.forEach((callback) => callback(0))
    })
  }

  it("lifts the notices above a toolbar stuck to the bottom of the screen", () => {
    render(
      <NotificationClearanceProvider>
        <StickyBar top={676} height={44} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    // The toolbar of a form in a 1280 × 720 window: its buttons were under
    // a notice from 642 to 696.
    expect(offsets()).toHaveTextContent("68 60")
  })

  it("leaves the notices where they are while the toolbar is higher up the page", () => {
    render(
      <NotificationClearanceProvider>
        <StickyBar top={300} height={44} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("24 16")
  })

  it("measures the toolbar against the window, which a phone's hidden address bar makes taller than the root element", () => {
    vi.stubGlobal("innerHeight", 812)
    vi.spyOn(document.documentElement, "clientHeight", "get").mockReturnValue(
      664
    )
    render(
      <NotificationClearanceProvider>
        <StickyBar top={744} height={68} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("92 84")
  })

  it("measures the toolbar again once a frame while the page scrolls", () => {
    render(
      <NotificationClearanceProvider>
        <StickyBar top={676} height={44} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    // Scrolled to the end of the page, the toolbar stands in it, its
    // bottom edge in the notices' band.
    const bar = screen.getByTestId("sticky")
    bar.dataset.top = "552"
    act(() => {
      document.dispatchEvent(new Event("scroll"))
      document.dispatchEvent(new Event("scroll"))
    })
    expect(frames.size).toBe(1)
    expect(offsets()).toHaveTextContent("68 60")
    runFrames()
    expect(offsets()).toHaveTextContent("192 184")

    // A box in the page scrolls too: its scroll does not bubble.
    bar.dataset.top = "300"
    act(() => {
      screen.getByRole("status").dispatchEvent(new Event("scroll"))
    })
    runFrames()
    expect(offsets()).toHaveTextContent("24 16")
  })

  it("measures the toolbar again when the form that it stands in grows", () => {
    render(
      <NotificationClearanceProvider>
        <main>
          <form aria-label="form">
            <StickyBar top={500} height={44} />
          </form>
        </main>
        <Offsets />
      </NotificationClearanceProvider>
    )
    // A short form in a 1280 × 720 window: its toolbar ends above the
    // notices' band.
    expect(offsets()).toHaveTextContent("24 16")

    // The messages of a refused save move the toolbar down, into the band,
    // without a scroll and without a change of its own size.
    screen.getByTestId("sticky").dataset.top = "642"
    act(() => {
      FakeResizeObserver.resize(screen.getByRole("form", { name: "form" }))
    })
    expect(offsets()).toHaveTextContent("102 94")

    // So does what grows beside the form, in the page around it.
    screen.getByTestId("sticky").dataset.top = "676"
    act(() => {
      FakeResizeObserver.resize(screen.getByRole("main"))
    })
    expect(offsets()).toHaveTextContent("68 60")
  })

  it("stops listening to the page once the toolbar is gone, and drops its frame", () => {
    const removed = vi.spyOn(document, "removeEventListener")
    const { rerender } = render(
      <NotificationClearanceProvider>
        <StickyBar top={676} height={44} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    act(() => {
      document.dispatchEvent(new Event("scroll"))
    })
    expect(frames.size).toBe(1)
    rerender(
      <NotificationClearanceProvider>
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("24 16")
    expect(frames.size).toBe(0)
    expect(removed).toHaveBeenCalledWith("scroll", expect.any(Function), {
      capture: true,
    })
    expect(FakeResizeObserver.made[0]?.disconnected).toBe(true)
  })

  it("clears the higher of a fixed bar and a stuck toolbar", () => {
    render(
      <NotificationClearanceProvider>
        <StickyBar top={676} height={44} />
        <Bar top={600} height={40} />
        <Offsets />
      </NotificationClearanceProvider>
    )
    expect(offsets()).toHaveTextContent("144 136")
  })
})
