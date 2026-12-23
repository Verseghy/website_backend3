/**
 * The admin's calendar in jsdom: its Hungarian words and Monday-first
 * columns, the keyboard of the WAI-ARIA date picker, the month buttons, and
 * the popup of `DayCalendarButton` with the day it opens on, the focus that
 * is back on the button at once, and a held Enter. Its use in a form is in
 * `src/resources/DateInput.test.tsx` and `WallTimeInput.test.tsx`, and in a
 * real browser in `e2e/canteen-day-form.spec.ts`, `e2e/event-forms.spec.ts`
 * and `e2e/users.spec.ts`.
 */
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext } from "ra-core"
import { useId, useState, type ReactNode } from "react"
import { describe, expect, it, onTestFinished, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { fadePopupsForever } from "@/test/fading-popups"

import { CalendarClockProvider, FALLBACK_DAY } from "./CalendarClock"
import { DayCalendar, DayCalendarButton } from "./DayCalendar"

const { calendar } = hu.app.form

/**
 * Renders inside ra-core's i18n context, which reports a missing key.
 *
 * @param children - what to render.
 * @returns Testing Library's result.
 */
function renderInAdmin(children: ReactNode) {
  return render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      {children}
    </CoreAdminContext>
  )
}

/**
 * Renders a calendar.
 *
 * @param initial - the day that has the focus first.
 * @param selected - the field's day.
 * @returns the `onPick` stub.
 */
function mountCalendar(initial: string, selected?: string) {
  const onPick = vi.fn()
  renderInAdmin(
    <DayCalendar selected={selected} initial={initial} onPick={onPick} />
  )
  return onPick
}

/** The month's title, which labels the grid. */
const grid = () => screen.getByRole("grid")

/**
 * A day's button.
 *
 * @param name - its name, such as „2026. október 24., szombat”.
 * @returns the button.
 */
const day = (name: string) => screen.getByRole("button", { name })

/** The button that has the focus. */
const focused = () => document.activeElement

describe("DayCalendar", () => {
  it("shows the month in Hungarian with its weeks from Monday to Sunday", () => {
    mountCalendar("2026-10-24", "2026-10-24")
    expect(grid()).toHaveAccessibleName("2026. október")
    expect(
      screen.getAllByRole("columnheader").map((header) => header.textContent)
    ).toEqual(["H", "K", "Sze", "Cs", "P", "Szo", "V"])
    expect(
      screen
        .getAllByRole("columnheader")
        .map((header) => header.getAttribute("abbr"))
    ).toEqual(Object.values(calendar.weekdays))
    // 1 October 2026 is a Thursday: three empty places before it.
    const firstWeek = within(grid()).getAllByRole("row")[1]
    expect(
      within(firstWeek as HTMLElement)
        .getAllByRole("gridcell")
        .map((cell) => cell.textContent)
    ).toEqual(["", "", "", "1", "2", "3", "4"])
    expect(day("2026. október 24., szombat")).toHaveTextContent("24")
  })

  it("marks the field's day, and has only the focused day in the tab order", () => {
    mountCalendar("2026-10-20", "2026-10-24")
    const selected = day("2026. október 24., szombat")
    expect(selected.closest("td")).toHaveAttribute("aria-selected", "true")
    expect(day("2026. október 20., kedd").closest("td")).toHaveAttribute(
      "aria-selected",
      "false"
    )
    expect(day("2026. október 20., kedd")).toHaveAttribute("tabindex", "0")
    expect(selected).toHaveAttribute("tabindex", "-1")
    expect(
      within(grid())
        .getAllByRole("button")
        .filter((button) => button.tabIndex === 0)
    ).toHaveLength(1)
  })

  it.each([
    ["{ArrowRight}", "2026. október 25., vasárnap", "2026. október"],
    ["{ArrowLeft}", "2026. október 23., péntek", "2026. október"],
    ["{ArrowUp}", "2026. október 17., szombat", "2026. október"],
    ["{ArrowDown}", "2026. október 31., szombat", "2026. október"],
    ["{Home}", "2026. október 19., hétfő", "2026. október"],
    ["{End}", "2026. október 25., vasárnap", "2026. október"],
    ["{PageUp}", "2026. szeptember 24., csütörtök", "2026. szeptember"],
    ["{PageDown}", "2026. november 24., kedd", "2026. november"],
    ["{Shift>}{PageUp}{/Shift}", "2025. október 24., péntek", "2025. október"],
    [
      "{Shift>}{PageDown}{/Shift}",
      "2027. október 24., vasárnap",
      "2027. október",
    ],
  ])("moves the focus on %s to %s", async (keys, name, month) => {
    mountCalendar("2026-10-24")
    day("2026. október 24., szombat").focus()
    await userEvent.keyboard(keys)
    expect(focused()).toBe(day(name))
    expect(day(name)).toHaveAttribute("tabindex", "0")
    expect(grid()).toHaveAccessibleName(month)
  })

  it.each(["altKey", "ctrlKey", "metaKey"])(
    "leaves an arrow with the modifier %s to the browser",
    (modifier) => {
      mountCalendar("2026-10-24")
      const from = day("2026. október 24., szombat")
      from.focus()
      // fireEvent answers false for an event whose default was prevented.
      expect(
        fireEvent.keyDown(from, { key: "ArrowLeft", [modifier]: true })
      ).toBe(true)
      expect(from).toHaveFocus()
      expect(from).toHaveAttribute("tabindex", "0")
    }
  )

  it("crosses into the next month with the arrows", async () => {
    mountCalendar("2026-10-31")
    day("2026. október 31., szombat").focus()
    await userEvent.keyboard("{ArrowRight}")
    expect(grid()).toHaveAccessibleName("2026. november")
    expect(focused()).toBe(day("2026. november 1., vasárnap"))
  })

  it("picks the focused day with Enter or Space, and a day with the pointer", async () => {
    const onPick = mountCalendar("2026-10-24")
    day("2026. október 24., szombat").focus()
    await userEvent.keyboard("{ArrowRight}{Enter}")
    expect(onPick).toHaveBeenLastCalledWith("2026-10-25")
    await userEvent.keyboard("{ArrowRight}[Space]")
    expect(onPick).toHaveBeenLastCalledWith("2026-10-26")
    await userEvent.click(day("2026. október 1., csütörtök"))
    expect(onPick).toHaveBeenLastCalledWith("2026-10-01")
    expect(onPick).toHaveBeenCalledTimes(3)
  })

  it("shows the months around it from its buttons, which keep the focus", async () => {
    mountCalendar("2026-01-31")
    const next = screen.getByRole("button", { name: calendar.next_month })
    await userEvent.click(next)
    expect(grid()).toHaveAccessibleName("2026. február")
    expect(next).toHaveFocus()
    // The tab order's day is the same day of the month, or the last one.
    expect(day("2026. február 28., szombat")).toHaveAttribute("tabindex", "0")
    await userEvent.click(
      screen.getByRole("button", { name: calendar.previous_month })
    )
    await userEvent.click(
      screen.getByRole("button", { name: calendar.previous_month })
    )
    expect(grid()).toHaveAccessibleName("2025. december")
    expect(day("2025. december 28., vasárnap")).toHaveAttribute("tabindex", "0")
  })

  it.each([
    ["0001-01-15", calendar.previous_month, "1. január"],
    ["9999-12-15", calendar.next_month, "9999. december"],
  ])("goes no further than %s on „%s”", async (initial, disabled, month) => {
    mountCalendar(initial)
    expect(grid()).toHaveAccessibleName(month)
    expect(screen.getByRole("button", { name: disabled })).toBeDisabled()
    day(
      initial === "0001-01-15"
        ? "1. január 15., hétfő"
        : "9999. december 15., szerda"
    ).focus()
    await userEvent.keyboard(
      initial === "0001-01-15"
        ? "{Shift>}{PageUp}{/Shift}"
        : "{Shift>}{PageDown}{/Shift}"
    )
    expect(grid()).toHaveAccessibleName(month)
  })
})

/**
 * A field's label and its calendar button, as `DateInput` puts them, with
 * the picked day shown beside them.
 *
 * @param props.initial - the field's day at first.
 * @returns the label, the button and the day.
 */
function Field({ initial }: { readonly initial: unknown }) {
  const labelId = useId()
  const [held, setHeld] = useState(initial)
  return (
    <>
      <span id={labelId}>Dátum</span>
      <DayCalendarButton
        labelledBy={labelId}
        selected={held}
        onPick={setHeld}
      />
      <output>{String(held)}</output>
    </>
  )
}

/**
 * Renders a {@link Field}, with a clock or without one.
 *
 * @param initial - the field's day at first.
 * @param now - the clock's time; none renders no provider.
 */
function mountButton(initial: unknown, now?: number) {
  const field = <Field initial={initial} />
  renderInAdmin(
    now === undefined ? (
      field
    ) : (
      <CalendarClockProvider now={() => now}>{field}</CalendarClockProvider>
    )
  )
}

/** The calendar button. */
const opener = () => screen.getByRole("button", { name: "Dátum" })

describe("DayCalendarButton", () => {
  it("opens a dialog on the field's day, with the focus there", async () => {
    mountButton("2026-10-24", Date.parse("2030-05-05T12:00:00Z"))
    expect(opener()).toHaveAttribute("aria-haspopup", "dialog")
    await userEvent.click(opener())
    const dialog = await screen.findByRole("dialog", { name: calendar.label })
    expect(within(dialog).getByRole("grid")).toHaveAccessibleName(
      "2026. október"
    )
    await waitFor(() => {
      expect(focused()).toBe(day("2026. október 24., szombat"))
    })
  })

  it("opens on today's day in Budapest over an empty field, whatever the browser's zone", async () => {
    // 23:30 in UTC is already the next day in Budapest.
    mountButton("", Date.parse("2026-12-21T23:30:00Z"))
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    expect(grid()).toHaveAccessibleName("2026. december")
    await waitFor(() => {
      expect(focused()).toBe(day("2026. december 22., kedd"))
    })
    // Nothing is put into the field until a day is picked.
    expect(screen.getByRole("status")).toHaveTextContent(/^$/)
  })

  it.each([["holnap"], ["2026-02-30"], [null]])(
    "opens on today's day over a field that holds %j",
    async (held) => {
      mountButton(held, Date.parse("2026-12-21T10:00:00Z"))
      await userEvent.click(opener())
      await screen.findByRole("dialog")
      expect(grid()).toHaveAccessibleName("2026. december")
    }
  )

  it("opens on its fallback day without a clock", async () => {
    mountButton("")
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    expect(FALLBACK_DAY).toBe("2026-01-01")
    expect(grid()).toHaveAccessibleName("2026. január")
  })

  it("puts the picked day into the field, closes, and gives the focus back", async () => {
    mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
    opener().focus()
    await userEvent.keyboard("{Enter}")
    await screen.findByRole("dialog")
    await waitFor(() => {
      expect(focused()).toBe(day("2026. október 24., szombat"))
    })
    await userEvent.keyboard("{ArrowDown}{Enter}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(screen.getByRole("status")).toHaveTextContent("2026-10-31")
    expect(opener()).toHaveFocus()
  })

  it("closes on Escape without a pick", async () => {
    mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    await userEvent.keyboard("{ArrowRight}{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(screen.getByRole("status")).toHaveTextContent("2026-10-24")
    expect(opener()).toHaveFocus()
  })

  it("opens again on the field's day, not where the focus was left", async () => {
    mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    await userEvent.click(
      screen.getByRole("button", { name: calendar.next_month })
    )
    expect(grid()).toHaveAccessibleName("2026. november")
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    expect(grid()).toHaveAccessibleName("2026. október")
  })

  it.each([
    ["Enter picks a day", "{ArrowDown}{Enter}", "2026-10-31"],
    ["Escape closes it", "{Escape}", "2026-10-24"],
  ])(
    "has given the focus back already when %s, while the popup fades out",
    async (_how, keys, held) => {
      fadePopupsForever()
      mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
      await userEvent.click(opener())
      await waitFor(() => {
        expect(focused()).toBe(day("2026. október 24., szombat"))
      })
      await userEvent.keyboard(keys)
      // The popup is still there, and no longer holds the focus.
      expect(grid()).toBeInTheDocument()
      expect(opener()).toHaveFocus()
      expect(screen.getByRole("status")).toHaveTextContent(held)
    }
  )

  it("leaves the focus on what a click outside it chose", async () => {
    mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
    const elsewhere = document.createElement("input")
    document.body.append(elsewhere)
    onTestFinished(() => {
      elsewhere.remove()
    })
    await userEvent.click(opener())
    await screen.findByRole("dialog")
    await userEvent.click(elsewhere)
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(elsewhere).toHaveFocus()
    expect(screen.getByRole("status")).toHaveTextContent("2026-10-24")
  })

  it("opens and picks once however long Enter is held", async () => {
    const user = userEvent.setup()
    mountButton("2026-10-24", Date.parse("2026-12-21T10:00:00Z"))
    opener().focus()
    await user.keyboard("{Enter>8}")
    const from = await screen.findByRole("button", {
      name: "2026. október 24., szombat",
    })
    await waitFor(() => {
      expect(from).toHaveFocus()
    })
    // Still held down, now on the day. By hand: user-event starts each of
    // its calls with a press that is no repeat. fireEvent answers false for
    // an event whose default, the button's press, was prevented.
    expect(fireEvent.keyDown(from, { key: "Enter", repeat: true })).toBe(false)
    expect(from).toHaveFocus()

    // The next press of its own picks, and its repeats open nothing.
    await user.keyboard("{/Enter}{ArrowRight}{Enter>8/}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(screen.getByRole("status")).toHaveTextContent("2026-10-25")
    expect(opener()).toHaveFocus()
  })

  it("cannot be opened while the field is disabled", async () => {
    const labelId = "label"
    renderInAdmin(
      <>
        <span id={labelId}>Dátum</span>
        <DayCalendarButton
          labelledBy={labelId}
          selected="2026-10-24"
          disabled
          onPick={() => undefined}
        />
      </>
    )
    expect(opener()).toBeDisabled()
    await userEvent.click(opener())
    expect(screen.queryByRole("dialog")).toBeNull()
  })
})
