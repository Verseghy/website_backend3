/**
 * The surface's room beside the sidebar (editor.md §4.5, "Surface width"):
 * the sidebar collapses once when the surface does not fit beside it, as soon
 * as the surface is first shown, and is brought back when the editor goes
 * away, unless the user has opened it since. jsdom lays nothing out, so the
 * container's width and its observer are the test's; a real window's are in
 * `e2e/editor-surface.spec.ts`.
 */
import { act, render, screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useLayoutEffect } from "react"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { SidebarProvider, useSidebar } from "@/components/ui/sidebar"

import { SURFACE_WIDTH, useSurfaceRoom } from "./use-surface-room"

/** The container's width, 0 while its tab is closed. */
let width = 0

/** The callbacks of the live observers. */
const observers = new Set<() => void>()

/** Calls the live observers, as the browser does after a layout. */
function observe(): void {
  for (const callback of [...observers]) {
    callback()
  }
}

/** Gives the container a width, as the browser's layout does. */
function resizeTo(px: number): void {
  width = px
  act(observe)
}

/** Whether the window is a phone's, where the sidebar is a sheet. */
function windowIsMobile(mobile: boolean): void {
  vi.spyOn(window, "innerWidth", "get").mockReturnValue(mobile ? 400 : 1100)
}

beforeEach(() => {
  width = 0
  observers.clear()
  vi.spyOn(Element.prototype, "clientWidth", "get").mockImplementation(
    () => width
  )
  vi.stubGlobal(
    "ResizeObserver",
    class {
      private readonly callback: () => void
      constructor(callback: () => void) {
        this.callback = callback
      }
      observe() {
        observers.add(this.callback)
      }
      unobserve() {}
      disconnect() {
        observers.delete(this.callback)
      }
    }
  )
})

/** A surface's container with the state of its button. */
function Surface() {
  const { containerRef, fullWidth, setFullWidth } = useSurfaceRoom()
  return (
    <div ref={containerRef}>
      <button onClick={() => setFullWidth(!fullWidth)}>
        {fullWidth === undefined ? "none" : fullWidth ? "full" : "beside"}
      </button>
    </div>
  )
}

/** The sidebar's state, and its own button. */
function Sidebar() {
  const { state, toggleSidebar } = useSidebar()
  return (
    <button data-testid="sidebar" onClick={toggleSidebar}>
      {state}
    </button>
  )
}

/**
 * Lays the page out within React's commit, before the effects of the same
 * render: a browser may do so between the two.
 */
function LaidOutBeforeEffects() {
  useLayoutEffect(observe, [])
  return null
}

/**
 * Mounts the surface beside the sidebar.
 *
 * @returns `leave`, which takes the surface away and keeps the sidebar, and
 *   `renderAndLayOut`, which renders the surface again and has the browser
 *   lay it out before that render's effects.
 */
function mount() {
  const ui = (surface: boolean, layOut = false) => (
    <SidebarProvider>
      <Sidebar />
      {surface ? <Surface /> : null}
      {layOut ? <LaidOutBeforeEffects /> : null}
    </SidebarProvider>
  )
  const { rerender } = render(ui(true))
  return {
    leave: () => rerender(ui(false)),
    renderAndLayOut: () => rerender(ui(true, true)),
  }
}

const sidebar = () => screen.getByTestId("sidebar")

describe("useSurfaceRoom", () => {
  it("collapses the sidebar when the surface does not fit beside it, and brings it back", () => {
    const { leave } = mount()
    resizeTo(SURFACE_WIDTH - 1)
    expect(sidebar()).toHaveTextContent("collapsed")
    expect(screen.getByRole("button", { name: "full" })).toBeVisible()
    leave()
    expect(sidebar()).toHaveTextContent("expanded")
  })

  it("brings the sidebar back also when a render's effect ran after the collapse", () => {
    const { leave, renderAndLayOut } = mount()
    width = SURFACE_WIDTH - 1
    renderAndLayOut()
    expect(sidebar()).toHaveTextContent("collapsed")
    leave()
    expect(sidebar()).toHaveTextContent("expanded")
  })

  it("leaves the sidebar alone when the surface fits", () => {
    const { leave } = mount()
    resizeTo(SURFACE_WIDTH)
    expect(sidebar()).toHaveTextContent("expanded")
    leave()
    expect(sidebar()).toHaveTextContent("expanded")
  })

  it("waits until the surface is shown, and measures it once", () => {
    mount()
    resizeTo(0)
    expect(sidebar()).toHaveTextContent("expanded")
    resizeTo(SURFACE_WIDTH + 40)
    // The window is made narrower later: the user has the button for that.
    resizeTo(500)
    expect(sidebar()).toHaveTextContent("expanded")
    expect(observers.size).toBe(0)
  })

  it("undoes nothing once the user has opened the sidebar", async () => {
    const { leave } = mount()
    resizeTo(500)
    await userEvent.click(sidebar())
    expect(sidebar()).toHaveTextContent("expanded")
    await userEvent.click(sidebar())
    leave()
    expect(sidebar()).toHaveTextContent("collapsed")
  })

  it("keeps a sidebar collapsed that the user had collapsed before", async () => {
    const { leave } = mount()
    await userEvent.click(sidebar())
    resizeTo(500)
    leave()
    expect(sidebar()).toHaveTextContent("collapsed")
  })

  it("keeps the user's own choice of the full width", async () => {
    const { leave } = mount()
    resizeTo(1200)
    await userEvent.click(screen.getByRole("button", { name: "beside" }))
    expect(sidebar()).toHaveTextContent("collapsed")
    leave()
    expect(sidebar()).toHaveTextContent("collapsed")
  })

  it("has nothing to choose on a phone, where the sidebar takes no room", () => {
    windowIsMobile(true)
    mount()
    resizeTo(360)
    expect(screen.getByRole("button", { name: "none" })).toBeVisible()
    expect(sidebar()).toHaveTextContent("expanded")
  })
})
