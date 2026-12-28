/**
 * A dialog that is higher than the window, and a popover beside it, in real
 * browsers: jsdom lays nothing out, so nothing there is ever too high or
 * outside the window. The rules of the helper alone, with measures that a test
 * makes up, are in `dialog-scroll.test.tsx`; the longest dialog of the media
 * library, with its own records, is in `e2e/media-trash.spec.ts`.
 */
import { screen, waitFor } from "@testing-library/react"
import { useState, type ReactNode } from "react"
import { afterEach, describe, expect, it, vi } from "vitest"
import { cdp, page, server, userEvent } from "vitest/browser"

import "@/index.css"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
} from "@/components/ui/select"
import { expectInWindow, scrollAreas } from "@/test/in-window"
import { renderHungarian } from "@/test/render"

/** How long a test may take, in ms: a loaded machine is slow with a mouse. */
const TIMEOUT = 60_000

/**
 * The low windows: two phones, a phone on its side, a laptop at 200 % zoom and
 * a phone with its keyboard open.
 */
const LOW_WINDOWS = [
  [390, 664],
  [320, 568],
  [844, 390],
  [640, 360],
  [390, 340],
] as const

/** The names of thirty invented files. */
const FILES = Array.from({ length: 30 }, (_, index) => `proba-${index + 1}.pdf`)

/** Props of {@link LongDialog}. */
interface LongDialogProps {
  /** What stands between the title and the list. */
  readonly children?: ReactNode
  /** Called by the last button of the dialog. */
  readonly onDelete?: () => void
}

/**
 * A question about many files, as the media library asks it: a list with a
 * height of its own, a text and two buttons.
 *
 * @param props - see {@link LongDialogProps}.
 * @returns the button that opens it, and the dialog.
 */
function LongDialog({ children, onDelete }: LongDialogProps) {
  return (
    <Dialog>
      <DialogTrigger render={<Button />}>Megnyitás</DialogTrigger>
      <DialogContent>
        <DialogHeader>
          <DialogTitle>Próba törlése</DialogTitle>
          <DialogDescription>Harminc próbafájl.</DialogDescription>
        </DialogHeader>
        {children}
        <ul
          aria-label="Fájlok"
          className="max-h-40 overflow-y-auto in-data-scrolls:max-h-none"
        >
          {FILES.map((name) => (
            <li key={name}>{name}</li>
          ))}
        </ul>
        <p style={{ height: 260 }}>Hosszú szöveg.</p>
        <DialogFooter>
          <Button variant="outline">Mégse</Button>
          <Button variant="destructive" onClick={onDelete}>
            Törlés
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}

/**
 * Opens the dialog of the page with its button.
 *
 * @returns the dialog, once its opening animation has ended.
 */
async function openDialog(): Promise<HTMLElement> {
  await userEvent.click(screen.getByRole("button", { name: "Megnyitás" }))
  const dialog = await screen.findByRole("dialog")
  await settled(dialog)
  return dialog
}

/**
 * Waits for the animations of an element, which change its size.
 *
 * @param element - the element.
 */
async function settled(element: HTMLElement): Promise<void> {
  await waitFor(() => {
    expect(
      element.getAnimations().filter((one) => one.playState === "running")
    ).toEqual([])
  })
}

/**
 * Waits until the dialog has measured itself after a new size, of which the
 * browser tells it in one frame and which it looks at in the next.
 */
async function measured(): Promise<void> {
  for (let frame = 0; frame < 3; frame += 1) {
    await new Promise((resolve) => {
      requestAnimationFrame(resolve)
    })
  }
}

/** Chromium's own protocol, which Vitest leaves without types. */
interface Protocol {
  /** Sends one command, and answers once the browser has carried it out. */
  readonly send: (method: string, params: object) => Promise<unknown>
}

/** How much smaller than the window its visible part is made. */
const ZOOM = 2

/**
 * Moves a finger up over the middle of the visible part of the page.
 *
 * @param protocol - Chromium's protocol.
 * @param visible - the visible part of the page.
 */
async function swipeUp(protocol: Protocol, visible: VisualViewport) {
  const touch = (type: string, share?: number) =>
    protocol.send("Input.dispatchTouchEvent", {
      type,
      touchPoints:
        share === undefined
          ? []
          : [{ x: visible.width / 2, y: visible.height * share }],
    })
  await touch("touchStart", 0.8)
  for (let share = 0.75; share > 0.2; share -= 0.05) {
    await touch("touchMove", share)
  }
  await touch("touchEnd")
}

afterEach(async () => {
  // Vitest's own size, for the tests that set none.
  await page.viewport(414, 896)
})

describe("a dialog that is higher than the window", () => {
  it.each(LOW_WINDOWS)(
    "fits a window of %i x %i, opens at its title, and its last button is reached",
    { timeout: TIMEOUT },
    async (width, height) => {
      await page.viewport(width, height)
      const onDelete = vi.fn<() => void>()
      renderHungarian(<LongDialog onDelete={onDelete} />)

      const dialog = await openDialog()

      expectInWindow(dialog)
      expectInWindow(screen.getByRole("heading", { name: "Próba törlése" }))
      // One finger moves one thing: the list has given up its own scrolling.
      const [area, ...others] = scrollAreas(dialog)
      expect(others).toEqual([])
      expect(area).toHaveAttribute("data-slot", "dialog-scroll")
      const last = screen.getByRole("button", { name: "Törlés" })
      await userEvent.click(last)
      expect(onDelete).toHaveBeenCalledOnce()
      expectInWindow(last)
      expectInWindow(dialog)
    }
  )

  it(
    "is scrolled with the keyboard, before a button has the focus",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)
      renderHungarian(<LongDialog />)
      const dialog = await openDialog()

      const [area] = scrollAreas(dialog)
      expect(area).toHaveFocus()
      await userEvent.keyboard("{End}")
      await waitFor(() => {
        expectInWindow(screen.getByRole("button", { name: "Törlés" }))
      })
      // Tab goes on to the first button, and Escape closes as ever.
      await userEvent.keyboard("{Tab}")
      expect(screen.getByRole("button", { name: "Mégse" })).toHaveFocus()
      await userEvent.keyboard("{Escape}")
      await waitFor(() => {
        expect(dialog).not.toBeInTheDocument()
      })
      expect(screen.getByRole("button", { name: "Megnyitás" })).toHaveFocus()
    }
  )

  it(
    "keeps the input in use in view when a keyboard makes the window lower",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 664)
      renderHungarian(
        <LongDialog>
          <p style={{ height: 300 }}>Hosszú magyarázat.</p>
          <Input aria-label="Név" />
        </LongDialog>
      )
      const dialog = await openDialog()
      const input = screen.getByRole("textbox", { name: "Név" })
      await userEvent.click(input)

      await page.viewport(390, 340)

      await waitFor(() => {
        expect(window.innerHeight).toBe(340)
        expectInWindow(dialog)
        expectInWindow(input)
      })
      expect(input).toHaveFocus()
    }
  )

  it(
    "gives a long list its own height back once the window is high enough",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)
      renderHungarian(<LongDialog />)
      const dialog = await openDialog()
      const [area, ...others] = scrollAreas(dialog)
      expect(others).toEqual([])
      // In the middle of the list, further down than the dialog with the
      // shorter list would go.
      area.scrollTop = 400

      // Still too low: the list keeps its whole length, and the dialog its
      // place.
      await page.viewport(390, 360)
      await waitFor(() => {
        expect(area.clientHeight).toBe(328)
      })
      await measured()
      expect(scrollAreas(dialog)).toEqual([area])
      expect(area.scrollTop).toBe(400)

      await page.viewport(390, 844)
      await waitFor(() => {
        expect(scrollAreas(dialog)).toEqual([
          screen.getByRole("list", { name: "Fájlok" }),
        ])
      })
      expect(screen.getByRole("list").clientHeight).toBe(160)
      expectInWindow(dialog)
    }
  )

  it(
    "shows a refusal that comes above the button that was pressed",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)
      function Refusing() {
        const [isRefused, setRefused] = useState(false)
        return (
          <LongDialog onDelete={() => setRefused(true)}>
            {isRefused ? <p role="alert">Nem sikerült.</p> : null}
          </LongDialog>
        )
      }
      renderHungarian(<Refusing />)
      await openDialog()

      await userEvent.click(screen.getByRole("button", { name: "Törlés" }))

      const refusal = await screen.findByRole("alert")
      await waitFor(() => {
        expectInWindow(refusal)
      })
    }
  )

  it(
    "does not cut off the list of a select inside it",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)
      renderHungarian(
        <LongDialog>
          <Select>
            <SelectTrigger aria-label="Mappa">Válassz</SelectTrigger>
            <SelectContent>
              {FILES.slice(0, 4).map((name) => (
                <SelectItem key={name} value={name}>
                  {name}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
        </LongDialog>
      )
      const dialog = await openDialog()

      // With the keyboard: a mouse button that a busy machine lets go late
      // picks the entry under it, which closes the list again.
      screen.getByRole("combobox", { name: "Mappa" }).focus()
      await userEvent.keyboard("{Enter}")

      const list = await screen.findByRole("listbox")
      await settled(list)
      expect(dialog.contains(list)).toBe(false)
      const last = screen.getByRole("option", { name: "proba-4.pdf" })
      expectInWindow(last)
      await userEvent.click(last)
      // Base UI keeps the closed list on the page, hidden.
      await waitFor(() => {
        expect(list).not.toBeVisible()
      })
      expect(dialog).toBeVisible()
    }
  )
})

describe("a dialog that fits the window", () => {
  it(
    "keeps a long list's own height and focuses its first button",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(1280, 900)
      renderHungarian(<LongDialog />)

      const dialog = await openDialog()

      expect(scrollAreas(dialog)).toEqual([
        screen.getByRole("list", { name: "Fájlok" }),
      ])
      expect(screen.getByRole("list").clientHeight).toBe(160)
      expect(screen.getByRole("button", { name: "Mégse" })).toHaveFocus()
    }
  )
})

// Some browsers lay a phone's keyboard over the page: the window stays as high
// as it was, and a finger moves the part of it that is left. A zoom makes the
// same smaller part, and only Chromium's protocol can do both, zoom and swipe.
describe.runIf(server.browser === "chromium")(
  "a dialog in a window of which only a part is visible",
  () => {
    it.each([
      ["fits the window", 844],
      ["is higher than the window", 664],
    ])(
      "that %s lets a finger on it move that part, down to its last button",
      { timeout: TIMEOUT },
      async (_kind, height) => {
        await page.viewport(390, height)
        renderHungarian(<LongDialog />)
        await openDialog()
        const last = screen.getByRole("button", { name: "Törlés" })
        // Vitest shows the test in a frame, and the zoom is the whole page's.
        const visible = window.parent.visualViewport
        if (visible === null) {
          throw new Error("Chromium has a visual viewport")
        }
        const protocol = cdp() as unknown as Protocol
        await protocol.send("Emulation.setPageScaleFactor", {
          pageScaleFactor: ZOOM,
        })
        try {
          await waitFor(() => {
            expect(visible.height).toBeCloseTo(height / ZOOM, 0)
          })
          expect(visible.offsetTop).toBe(0)
          await waitFor(
            async () => {
              await swipeUp(protocol, visible)
              const { top, bottom } = last.getBoundingClientRect()
              expect(top).toBeGreaterThanOrEqual(visible.offsetTop)
              expect(bottom).toBeLessThanOrEqual(
                visible.offsetTop + visible.height
              )
            },
            { timeout: TIMEOUT / 2 }
          )
        } finally {
          await protocol.send("Emulation.setPageScaleFactor", {
            pageScaleFactor: 1,
          })
        }
      }
    )
  }
)

describe("a popover that is higher than its place in the window", () => {
  it(
    "ends inside the window, and its last button is reached",
    { timeout: TIMEOUT },
    async () => {
      await page.viewport(390, 340)
      const onSave = vi.fn<() => void>()
      renderHungarian(
        <Popover>
          <PopoverTrigger render={<Button />}>Megnyitás</PopoverTrigger>
          <PopoverContent>
            <p style={{ height: 400 }}>Hosszú szöveg.</p>
            <Button onClick={onSave}>Mentés</Button>
          </PopoverContent>
        </Popover>
      )

      const popup = await openDialog()

      expectInWindow(popup)
      await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
      expect(onSave).toHaveBeenCalledOnce()
      expectInWindow(popup)
    }
  )
})
