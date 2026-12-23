/**
 * The date and time input of an event's start and end in ra-core's form
 * (ADR 0010, ADR 0021 §5): it shows and reads the Hungarian form on the
 * 24-hour clock, gives the form the API's `YYYY-MM-DD HH:MM:SS`, never
 * converts the time, and never lets a text that names no time be saved; and
 * its calendar button opens the admin's own calendar
 * (`src/components/day-calendar/`, whose keyboard and words are tested
 * there), whose picked day keeps the field's time. On the event form it is
 * tested in `events/EventForm.test.tsx`, and in a browser in
 * `e2e/event-forms.spec.ts`.
 */
import {
  act,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  required,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { WallTimeInput, type WallTimeInputProps } from "./WallTimeInput"

/** The label of the field under test, which its calendar button shares. */
const LABEL = hu.resources.events.fields.starts_at

/** The error of a text that names no time. */
const INVALID = hu.app.form.invalid_wall_time

/** The browser's clock in every test: 2026-12-21 in Budapest. */
const NOW = Date.parse("2026-12-21T10:00:00Z")

/**
 * Mounts a form with one date and time input and a save button, under the
 * layout's calendar clock at {@link NOW}.
 *
 * @param wall - the form's initial value.
 * @param props - further props of the input.
 * @returns the form's `onSubmit` stub.
 */
function mountForm(wall: unknown, props: Partial<WallTimeInputProps> = {}) {
  const onSubmit = vi.fn()
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <CalendarClockProvider now={() => NOW}>
        <ResourceContextProvider value="events">
          <Form record={{ starts_at: wall }} onSubmit={onSubmit}>
            <WallTimeInput
              source="starts_at"
              pickedTime="00:00:00"
              {...props}
            />
            <button type="submit">{hu.ra.action.save}</button>
          </Form>
        </ResourceContextProvider>
      </CalendarClockProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/** The text field. */
const field = () => screen.getByRole("textbox", { name: new RegExp(LABEL) })

/** The field's calendar button. */
const opener = () => screen.getByRole("button", { name: LABEL })

/**
 * Opens the calendar with its button.
 *
 * @returns the calendar's dialog.
 */
async function openCalendar() {
  await userEvent.click(opener())
  return screen.findByRole("dialog", { name: hu.app.form.calendar.label })
}

/**
 * A day's button of the open calendar.
 *
 * @param name - its name, such as „2026. október 24., szombat”.
 * @returns the button.
 */
const day = (name: string) => screen.getByRole("button", { name })

/** Presses the save button. */
const save = () =>
  userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))

/**
 * Waits for the form's one save.
 *
 * @param onSubmit - the form's stub.
 * @returns the saved wall time.
 */
async function saved(onSubmit: ReturnType<typeof mountForm>): Promise<unknown> {
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
  return (onSubmit.mock.calls[0]?.[0] as Record<string, unknown>).starts_at
}

describe("WallTimeInput", () => {
  it("shows the form's wall time in the Hungarian form on the 24-hour clock, whatever the browser's language", () => {
    mountForm("2026-10-24 14:05:00")
    expect(field()).toHaveValue("2026. 10. 24. 14:05")
  })

  it("shows a legacy second, and saves it unchanged when the field is left as it is", async () => {
    const onSubmit = mountForm("2026-09-01 00:00:52")
    expect(field()).toHaveValue("2026. 09. 01. 00:00:52")
    await userEvent.click(field())
    await save()
    expect(await saved(onSubmit)).toBe("2026-09-01 00:00:52")
  })

  it("shows its help text, which describes the field beside an error", async () => {
    mountForm("", {
      helperText: "resources.events.help.starts_at",
      validate: required(),
    })
    const { starts_at } = hu.resources.events.help
    expect(screen.getByText(starts_at)).toBeVisible()
    expect(field()).toHaveAccessibleDescription(starts_at)
    await save()
    await waitFor(() => {
      expect(field()).toHaveAccessibleDescription(
        `${starts_at} ${hu.ra.validation.required}`
      )
    })
  })

  it("gives the form the API's form, and tidies the text when the editor leaves", async () => {
    const onSubmit = mountForm(undefined)
    await userEvent.type(field(), "2026.9.1 8:05")
    expect(field()).toHaveValue("2026.9.1 8:05")
    await userEvent.tab()
    expect(field()).toHaveValue("2026. 09. 01. 08:05")
    await save()
    expect(await saved(onSubmit)).toBe("2026-09-01 08:05:00")
  })

  it("sends the typed time unconverted, even one that the spring change skips", async () => {
    // Only the server knows Budapest's clocks: it refuses this one at the
    // field (`field_invalid_time`). A conversion through the browser's zone
    // would have moved it.
    const onSubmit = mountForm(undefined)
    await userEvent.type(field(), "2026. 03. 29. 02:30")
    await save()
    expect(await saved(onSubmit)).toBe("2026-03-29 02:30:00")
  })

  it("shows no error while a time is half typed, and one after the editor leaves", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:00")
    await userEvent.clear(field())
    await userEvent.type(field(), "2026. 10. 24. 14")
    expect(screen.queryByText(INVALID)).toBeNull()
    // The save button takes the focus, so the text reaches the form first.
    await save()
    expect(await screen.findByText(INVALID)).toBeVisible()
    expect(field()).toHaveValue("2026. 10. 24. 14")
    expect(field()).toBeInvalid()
    expect(field()).toHaveAccessibleDescription(INVALID)
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("shows the error when the editor leaves, before any save", async () => {
    mountForm("2026-10-24 14:05:00")
    await userEvent.type(field(), "x")
    expect(field()).toBeValid()
    await userEvent.tab()
    expect(screen.getByText(INVALID)).toBeVisible()
    expect(field()).toBeInvalid()
  })

  it.each([
    ["the time it had", "2026. 10. 24. 14:05", "2026-10-24 14:05:00"],
    ["another time", "2026. 12. 6. 23:59", "2026-12-06 23:59:00"],
    ["nothing", "", null],
  ])(
    "saves %s typed in place of a refused text",
    async (_case, typed, expected) => {
      const onSubmit = mountForm("2026-10-24 14:05:00")
      await userEvent.type(field(), "x")
      await save()
      expect(await screen.findByText(INVALID)).toBeVisible()
      await userEvent.clear(field())
      if (typed !== "") {
        await userEvent.type(field(), typed)
      }
      await waitFor(() => {
        expect(screen.queryByText(INVALID)).toBeNull()
      })
      await save()
      expect((await saved(onSubmit)) ?? null).toBe(expected)
    }
  )

  it("calls an unreadable text wrong, not missing, when a time is required", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:00", { validate: required() })
    await userEvent.type(field(), "x")
    await save()
    expect(await screen.findByText(INVALID)).toBeVisible()
    expect(screen.queryByText(hu.ra.validation.required)).toBeNull()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("refuses a time that the form holds in another form than the API's", async () => {
    // It looks right in the field, but the server does not read it.
    const onSubmit = mountForm("2026-10-24T14:05:00")
    expect(field()).toHaveValue("2026-10-24T14:05:00")
    fireEvent.submit(field())
    expect(await screen.findByText(INVALID)).toBeVisible()
    await act(() => Promise.resolve())
    expect(onSubmit).not.toHaveBeenCalled()
    // Passing through the field puts it right.
    await userEvent.click(field())
    await save()
    expect(await saved(onSubmit)).toBe("2026-10-24 14:05:00")
  })

  it("does not save the old time when Enter is pressed on a text that is none", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:00")
    await userEvent.type(field(), "x{Enter}")
    expect(await screen.findByText(INVALID)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("can be emptied, unless it is required", async () => {
    const optional = mountForm("2026-10-24 14:05:00")
    await userEvent.clear(field())
    await save()
    // ra-core's form saves an emptied field as null.
    expect((await saved(optional)) ?? null).toBeNull()
  })

  it("marks and checks a required time", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:00", { validate: required() })
    expect(field()).toBeRequired()
    await userEvent.clear(field())
    await save()
    expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("shows a value that is no wall time as it is", () => {
    mountForm("holnap")
    expect(field()).toHaveValue("holnap")
  })
})

describe("the calendar of WallTimeInput", () => {
  it("opens the admin's calendar on the field's day from a button named like the field, and keeps the time", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:52")
    // No hidden input of the browser's own pickers, whose popups follow the
    // browser's language and clock.
    expect(
      document.querySelector('input[type="date"], input[type="datetime-local"]')
    ).toBeNull()
    expect(opener()).toHaveAttribute("aria-haspopup", "dialog")

    const dialog = await openCalendar()
    expect(within(dialog).getByRole("grid")).toHaveAccessibleName(
      "2026. október"
    )
    expect(
      within(dialog)
        .getAllByRole("columnheader")
        .map((header) => header.textContent)
    ).toEqual(["H", "K", "Sze", "Cs", "P", "Szo", "V"])
    const held = day("2026. október 24., szombat")
    expect(held.closest("td")).toHaveAttribute("aria-selected", "true")
    await waitFor(() => {
      expect(held).toHaveFocus()
    })

    // A week later, with the keyboard.
    await userEvent.keyboard("{ArrowDown}{Enter}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(field()).toHaveValue("2026. 10. 31. 14:05:52")
    expect(opener()).toHaveFocus()
    await save()
    expect(await saved(onSubmit)).toBe("2026-10-31 14:05:52")
  })

  it("keeps a typed time that the form has not saved yet", async () => {
    const onSubmit = mountForm(undefined)
    await userEvent.type(field(), "2026. 10. 24. 9:30")
    await openCalendar()
    await userEvent.click(day("2026. október 5., hétfő"))
    expect(field()).toHaveValue("2026. 10. 05. 09:30")
    await save()
    expect(await saved(onSubmit)).toBe("2026-10-05 09:30:00")
  })

  it.each([
    ["the start", "00:00:00", "2026. 12. 06. 00:00", "2026-12-06 00:00:00"],
    ["the end", "23:59:00", "2026. 12. 06. 23:59", "2026-12-06 23:59:00"],
  ])(
    "opens on today's Budapest day over an empty field, and gives a picked day the whole-day time of %s (EVT-03)",
    async (_which, pickedTime, shown, wall) => {
      const onSubmit = mountForm(undefined, { pickedTime })
      const dialog = await openCalendar()
      await waitFor(() => {
        expect(day("2026. december 21., hétfő")).toHaveFocus()
      })
      expect(dialog.querySelector('td[aria-selected="true"]')).toBeNull()
      await userEvent.click(day("2026. december 6., vasárnap"))
      expect(field()).toHaveValue(shown)
      await save()
      expect(await saved(onSubmit)).toBe(wall)
    }
  )

  it("puts a picked day in place of a text that names no time", async () => {
    const onSubmit = mountForm("2026-10-24 14:05:00", {
      pickedTime: "23:59:00",
    })
    await userEvent.clear(field())
    await userEvent.type(field(), "x")
    await userEvent.tab()
    expect(screen.getByText(INVALID)).toBeVisible()
    await openCalendar()
    await userEvent.click(day("2026. december 6., vasárnap"))
    expect(field()).toHaveValue("2026. 12. 06. 23:59")
    expect(screen.queryByText(INVALID)).toBeNull()
    await save()
    expect(await saved(onSubmit)).toBe("2026-12-06 23:59:00")
  })

  it("opens on a day that was typed without a time", async () => {
    mountForm("2026-10-24 14:05:00")
    await userEvent.clear(field())
    await userEvent.type(field(), "2027. 3. 5.")
    await openCalendar()
    await waitFor(() => {
      expect(day("2027. március 5., péntek")).toHaveFocus()
    })
  })

  it.each([
    // The clocks go forward: 02:30 does not exist on the last Sunday of
    // March. Only the server knows that, and refuses it at the field.
    [
      "2026-03-28 02:30:00",
      "2026. március 29., vasárnap",
      "2026-03-29 02:30:00",
    ],
    ["2026-03-29 23:59:00", "2026. március 30., hétfő", "2026-03-30 23:59:00"],
    [
      "2026-03-30 00:00:00",
      "2026. március 29., vasárnap",
      "2026-03-29 00:00:00",
    ],
    // The clocks go back: 02:30 exists twice on the last Sunday of October,
    // and the server takes the earlier one.
    [
      "2026-10-24 02:30:00",
      "2026. október 25., vasárnap",
      "2026-10-25 02:30:00",
    ],
    ["2026-10-25 23:59:00", "2026. október 26., hétfő", "2026-10-26 23:59:00"],
    [
      "2026-10-26 00:00:00",
      "2026. október 25., vasárnap",
      "2026-10-25 00:00:00",
    ],
  ])(
    "from %s picks %s as it is, at the same time, across a change of the clocks",
    async (wall, name, expected) => {
      const onSubmit = mountForm(wall)
      await openCalendar()
      await userEvent.click(day(name))
      await save()
      expect(await saved(onSubmit)).toBe(expected)
    }
  )

  it.each([
    ["1848-03-15 08:00:00", "1848. március 15., szerda", "1848-03-16 08:00:00"],
    [
      "1969-12-31 23:59:00",
      "1969. december 31., szerda",
      "1970-01-01 23:59:00",
    ],
    [
      "9999-12-30 12:00:00",
      "9999. december 30., csütörtök",
      "9999-12-31 12:00:00",
    ],
  ])(
    "opens on the day of %s, before 1970 or far ahead, and picks the next one",
    async (wall, name, next) => {
      const onSubmit = mountForm(wall)
      await openCalendar()
      await waitFor(() => {
        expect(day(name)).toHaveFocus()
      })
      await userEvent.keyboard("{ArrowRight}{Enter}")
      await save()
      expect(await saved(onSubmit)).toBe(next)
    }
  )

  it.each([
    ["Escape", () => userEvent.keyboard("{ArrowRight}{Escape}")],
    ["a click outside", () => userEvent.click(document.body)],
  ])(
    "keeps what the field holds, to the second, and shows no error when %s closes it without a choice",
    async (_how, close) => {
      const onSubmit = mountForm("2026-09-01 00:00:52")
      await openCalendar()
      await waitFor(() => {
        expect(day("2026. szeptember 1., kedd")).toHaveFocus()
      })
      await close()
      await waitFor(() => {
        expect(screen.queryByRole("dialog")).toBeNull()
      })
      expect(field()).toHaveValue("2026. 09. 01. 00:00:52")
      expect(field()).toBeValid()
      await save()
      expect(await saved(onSubmit)).toBe("2026-09-01 00:00:52")
    }
  )

  it("puts nothing into an empty field when it closes without a choice", async () => {
    const onSubmit = mountForm(undefined)
    await openCalendar()
    await userEvent.keyboard("{Escape}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(field()).toHaveValue("")
    await save()
    expect((await saved(onSubmit)) ?? null).toBeNull()
  })

  it("stays closed while the field is disabled", async () => {
    mountForm("2026-10-24 14:05:00", { disabled: true })
    expect(opener()).toBeDisabled()
    await userEvent.click(opener())
    expect(screen.queryByRole("dialog")).toBeNull()
  })
})
