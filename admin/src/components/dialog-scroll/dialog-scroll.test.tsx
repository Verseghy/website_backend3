/**
 * The scroll area of a dialog with heights that a test makes up: jsdom lays
 * nothing out, so the area says its two heights itself and the test calls the
 * `ResizeObserver`'s callback. How the shared dialog looks and scrolls in a low
 * window is in `dialog-scroll.browser.test.tsx`.
 */
import { act, render, screen } from "@testing-library/react"
import { useEffect } from "react"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { SCROLLS, useDialogScroll, type DialogScroll } from "./dialog-scroll"

/** What the area shows and what it holds, in pixels. */
let shown = 0
let held = 0
/** How much longer the lists in it are while it is marked, in pixels. */
let longer = 0
/** The callback of each `ResizeObserver` that still observes something. */
const resized = new Set<() => void>()
/** What `scrollIntoView` was called on. */
let broughtIntoView: Element[] = []

/** A `ResizeObserver` whose callback the test calls. */
class FakeResizeObserver {
  /** What a size change calls. */
  readonly callback: () => void

  /** @param callback - what a size change calls. */
  constructor(callback: () => void) {
    this.callback = callback
  }

  /** Starts to observe; every test has one area. */
  observe() {
    resized.add(this.callback)
  }

  /** Stops observing. */
  disconnect() {
    resized.delete(this.callback)
  }
}

/** What the dialog's popup would ask for its first focus, as last rendered. */
let initialFocus: DialogScroll["initialFocus"]

/** Props of {@link Probe}. */
interface ProbeProps {
  /** Whether the area stands on the page. */
  readonly isOpen?: boolean
  /** The refusal in the area; none without a text. */
  readonly refusal?: string
}

/**
 * A dialog's elements with the hook, without Base UI.
 *
 * @param props - see {@link ProbeProps}.
 * @returns the elements.
 */
function Probe({ isOpen = true, refusal }: ProbeProps) {
  const { area, initialFocus: latest } = useDialogScroll()
  useEffect(() => {
    initialFocus = latest
  })
  return isOpen ? (
    <div role="dialog">
      <div data-testid="area" ref={area} tabIndex={-1}>
        <input />
        {refusal === undefined ? null : (
          <div>
            <p role="alert">{refusal}</p>
          </div>
        )}
      </div>
    </div>
  ) : null
}

/**
 * Gives the area new heights, tells its observer and waits for the next frame,
 * in which the area is measured.
 *
 * @param nextShown - the height that it shows.
 * @param nextHeld - the height of what it holds.
 */
async function resize(nextShown: number, nextHeld: number): Promise<void> {
  shown = nextShown
  held = nextHeld
  for (const callback of resized) {
    callback()
  }
  await nextFrame()
}

/** Waits until the browser would draw again. */
function nextFrame(): Promise<unknown> {
  return new Promise((resolve) => {
    requestAnimationFrame(resolve)
  })
}

beforeEach(() => {
  shown = 300
  held = 300
  longer = 0
  resized.clear()
  broughtIntoView = []
  vi.stubGlobal("ResizeObserver", FakeResizeObserver)
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockImplementation(
    () => shown
  )
  vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(
    function (this: HTMLElement) {
      return held + (this.hasAttribute(SCROLLS) ? longer : 0)
    }
  )
  Element.prototype.scrollIntoView = function (this: Element) {
    broughtIntoView.push(this)
  }
})

describe("useDialogScroll", () => {
  it("marks the area while it holds more than it shows", async () => {
    render(<Probe />)
    const area = screen.getByTestId("area")
    expect(area).not.toHaveAttribute(SCROLLS)
    // The browser rounds the two heights, each by itself.
    await resize(299, 300)
    expect(area).not.toHaveAttribute(SCROLLS)
    await resize(298, 300)
    expect(area).toHaveAttribute(SCROLLS)
    await resize(310, 300)
    expect(area).not.toHaveAttribute(SCROLLS)
  })

  it("marks an area that is too high from the start, before a frame passes", () => {
    held = 400
    render(<Probe />)
    expect(screen.getByTestId("area")).toHaveAttribute(SCROLLS)
  })

  it("asks what the area holds with the lists' own heights", async () => {
    longer = 400
    render(<Probe />)
    const area = screen.getByTestId("area")
    await resize(200, 300)
    expect(area).toHaveAttribute(SCROLLS)
    // Too high with the long lists, but not with the short ones.
    await resize(320, 300)
    expect(area).not.toHaveAttribute(SCROLLS)
    await resize(200, 300)
    expect(area).toHaveAttribute(SCROLLS)
  })

  it("leaves the area's place alone, unless the shorter lists moved it", async () => {
    held = 500
    longer = 400
    let place = 550
    const setPlace = vi.fn<(next: number) => void>((next) => {
      place = next
    })
    // As in a browser: whoever asks for the height has the area laid out, and
    // its place is then no further than the end of what it holds.
    vi.spyOn(HTMLElement.prototype, "scrollHeight", "get").mockImplementation(
      function (this: HTMLElement) {
        const all = held + (this.hasAttribute(SCROLLS) ? longer : 0)
        place = Math.min(place, all - shown)
        return all
      }
    )
    vi.spyOn(HTMLElement.prototype, "scrollTop", "get").mockImplementation(
      () => place
    )
    vi.spyOn(HTMLElement.prototype, "scrollTop", "set").mockImplementation(
      setPlace
    )
    render(<Probe />)
    setPlace.mockClear()
    place = 550
    // The size is the same: a scroll that is going on is not ended.
    await resize(300, 500)
    expect(place).toBe(550)
    expect(setPlace).not.toHaveBeenCalled()

    await resize(250, 500)
    expect(place).toBe(550)
    expect(setPlace).toHaveBeenCalledOnce()

    // A place that the shorter lists reach too is not set again.
    place = 100
    await resize(200, 500)
    expect(place).toBe(100)
    expect(setPlace).toHaveBeenCalledOnce()
  })

  it("marks an area whose content grows while its own size stays", async () => {
    const { rerender } = render(<Probe />)
    held = 400
    rerender(<Probe refusal="Nem sikerült." />)
    await act(async () => {})
    expect(screen.getByTestId("area")).toHaveAttribute(SCROLLS)
  })

  it("brings the focused input into view when the area gets lower", async () => {
    held = 500
    render(<Probe />)
    await resize(200, 500)
    expect(broughtIntoView).toEqual([])

    const input = screen.getByRole("textbox")
    input.focus()
    await resize(250, 600)
    expect(broughtIntoView).toEqual([])
    await resize(150, 600)
    expect(broughtIntoView).toEqual([input])
  })

  it("does not scroll to the area itself when that has the focus", async () => {
    held = 500
    render(<Probe />)
    screen.getByTestId("area").focus()
    await resize(200, 500)
    expect(broughtIntoView).toEqual([])
  })

  it("brings a refusal into view, only where there is something to scroll", async () => {
    const { rerender } = render(<Probe />)
    rerender(<Probe refusal="Nem sikerült." />)
    await act(async () => {})
    expect(broughtIntoView).toEqual([])

    rerender(<Probe />)
    held = 500
    rerender(<Probe refusal="Nem sikerült." />)
    await act(async () => {})
    expect(broughtIntoView).toEqual([screen.getByRole("alert")])
  })

  it("ends its watch when the dialog closes", async () => {
    const { rerender } = render(<Probe />)
    expect(resized.size).toBe(1)
    rerender(<Probe />)
    expect(resized.size).toBe(1)

    // A new size in the last moment, which nothing measures any more.
    const area = screen.getByTestId("area")
    shown = 200
    for (const callback of resized) {
      callback()
    }
    rerender(<Probe isOpen={false} />)
    expect(resized.size).toBe(0)
    await nextFrame()
    expect(area).not.toHaveAttribute(SCROLLS)
  })

  it("focuses the area of a dialog that does not fit, so that it opens at its start", () => {
    render(<Probe />)
    expect(initialFocus("mouse")).toBe(true)
    held = 500
    expect(initialFocus("mouse")).toBe(screen.getByTestId("area"))
    expect(initialFocus("keyboard")).toBe(screen.getByTestId("area"))
  })

  it("focuses the popup after a touch, whether the dialog fits or not", () => {
    render(<Probe />)
    expect(initialFocus("touch")).toBe(screen.getByRole("dialog"))
    held = 500
    expect(initialFocus("touch")).toBe(screen.getByRole("dialog"))
  })

  it("leaves the choice to Base UI while there is no area", () => {
    render(<Probe isOpen={false} />)
    expect(initialFocus("mouse")).toBe(true)
    expect(initialFocus("touch")).toBe(true)
  })
})
