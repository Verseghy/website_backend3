/**
 * The date and time input of an event's start and end in ra-core's form
 * (ADR 0010, ADR 0021 §5): it shows and reads the Hungarian form on the
 * 24-hour clock, gives the form the API's `YYYY-MM-DD HH:MM:SS`, never
 * converts the time, and never lets a text that names no time be saved. On
 * the event form it is tested in `events/EventForm.test.tsx`. jsdom has no
 * calendar popup, so `showPicker` is a stub.
 */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  required,
} from "ra-core"
import { afterEach, describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { WallTimeInput, type WallTimeInputProps } from "./WallTimeInput"

/** The label of the field under test, which its calendar button shares. */
const LABEL = hu.resources.events.fields.starts_at

/** The error of a text that names no time. */
const INVALID = hu.app.form.invalid_wall_time

/**
 * Mounts a form with one date and time input and a save button.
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
      <ResourceContextProvider value="events">
        <Form record={{ starts_at: wall }} onSubmit={onSubmit}>
          <WallTimeInput source="starts_at" pickedTime="00:00:00" {...props} />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/** The text field. */
const field = () => screen.getByRole("textbox", { name: new RegExp(LABEL) })

/** The invisible native date input behind the field. */
const native = () =>
  document.querySelector<HTMLInputElement>('input[type="date"]')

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

/**
 * Picks a day in the browser's calendar.
 *
 * @param day - the day, `YYYY-MM-DD`.
 */
function pick(day: string): void {
  fireEvent.change(native() as HTMLInputElement, { target: { value: day } })
}

afterEach(() => {
  // The stub of the calendar test; jsdom has no `showPicker` of its own.
  Reflect.deleteProperty(HTMLInputElement.prototype, "showPicker")
})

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

  it("opens the browser's day calendar from a button named like the field, and keeps the time", async () => {
    const showPicker = vi.fn()
    Object.defineProperty(HTMLInputElement.prototype, "showPicker", {
      configurable: true,
      value: showPicker,
    })
    const onSubmit = mountForm("2026-10-24 14:05:52")
    // A day calendar, not a date and time one, which would show the
    // browser's clock.
    expect(native()).toHaveValue("2026-10-24")
    expect(native()).toHaveAttribute("tabindex", "-1")
    expect(document.querySelector('input[type="datetime-local"]')).toBeNull()

    await userEvent.click(screen.getByRole("button", { name: LABEL }))
    expect(showPicker).toHaveBeenCalledTimes(1)
    expect(showPicker.mock.contexts[0]).toBe(native())

    pick("2026-12-06")
    expect(field()).toHaveValue("2026. 12. 06. 14:05:52")
    await save()
    expect(await saved(onSubmit)).toBe("2026-12-06 14:05:52")
  })

  it("keeps a typed time that the form has not saved yet", async () => {
    const onSubmit = mountForm(undefined)
    await userEvent.type(field(), "2026. 10. 24. 9:30")
    pick("2026-12-06")
    expect(field()).toHaveValue("2026. 12. 06. 09:30")
    await save()
    expect(await saved(onSubmit)).toBe("2026-12-06 09:30:00")
  })

  it.each([
    ["the start", "00:00:00", "2026. 12. 06. 00:00", "2026-12-06 00:00:00"],
    ["the end", "23:59:00", "2026. 12. 06. 23:59", "2026-12-06 23:59:00"],
  ])(
    "gives a day picked for an empty field the whole-day time of %s (EVT-03)",
    async (_which, pickedTime, shown, wall) => {
      const onSubmit = mountForm(undefined, { pickedTime })
      expect(native()).toHaveValue("")
      pick("2026-12-06")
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
    pick("2026-12-06")
    expect(field()).toHaveValue("2026. 12. 06. 23:59")
    expect(screen.queryByText(INVALID)).toBeNull()
    await save()
    expect(await saved(onSubmit)).toBe("2026-12-06 23:59:00")
  })

  it("shows a value that is no wall time as it is", () => {
    mountForm("holnap")
    expect(field()).toHaveValue("holnap")
  })
})
