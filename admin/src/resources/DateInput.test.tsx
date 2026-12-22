/**
 * The date input in ra-core's form (ADR 0021 §5): it shows and reads the
 * Hungarian form, gives the form an ISO day, and never lets a text that names
 * no day be saved, and its calendar button opens the admin's own calendar
 * (`src/components/day-calendar/`, whose keyboard and words are tested
 * there). As a list's filter it is tested in `users/users.test.tsx`.
 */
import { readFileSync, readdirSync } from "node:fs"
import { join, relative } from "node:path"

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

import { DateInput, type DateInputProps } from "./DateInput"

/** The label of the field under test, which its calendar button shares. */
const LABEL = hu.resources.users.fields.last_login_before

/** The words of the calendar. */
const { calendar } = hu.app.form

/** The browser's clock in every test: 2026-12-21 in Budapest. */
const NOW = Date.parse("2026-12-21T10:00:00Z")

/**
 * Mounts a form with one date input and a save button, under the layout's
 * calendar clock at {@link NOW}.
 *
 * @param day - the form's initial value.
 * @param props - further props of the input.
 * @returns the form's `onSubmit` stub.
 */
function mountForm(day: unknown, props: Partial<DateInputProps> = {}) {
  const onSubmit = vi.fn()
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <CalendarClockProvider now={() => NOW}>
        <ResourceContextProvider value="users">
          <Form record={{ last_login_before: day }} onSubmit={onSubmit}>
            <DateInput
              source="last_login_before"
              invalidMessage="errors.invalid_filter"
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

/** Presses the save button. */
const save = () =>
  userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))

/**
 * Waits for the form's one save.
 *
 * @param onSubmit - the form's stub.
 * @returns the saved day.
 */
async function saved(onSubmit: ReturnType<typeof mountForm>): Promise<unknown> {
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(1)
  })
  return (onSubmit.mock.calls[0]?.[0] as Record<string, unknown>)
    .last_login_before
}

describe("DateInput", () => {
  it("shows the form's day in the Hungarian form, whatever the browser's language", () => {
    mountForm("2026-10-24")
    expect(field()).toHaveValue("2026. 10. 24.")
  })

  it("shows its help text, which describes the field beside an error", async () => {
    mountForm("", {
      helperText: "resources.posts.help.date",
      validate: required(),
    })
    const { date } = hu.resources.posts.help
    expect(screen.getByText(date)).toBeVisible()
    expect(field()).toHaveAccessibleDescription(date)
    await save()
    await waitFor(() => {
      expect(field()).toHaveAccessibleDescription(
        `${date} ${hu.ra.validation.required}`
      )
    })
  })

  it("gives the form an ISO day, and tidies the text when the editor leaves", async () => {
    const onSubmit = mountForm(undefined)
    await userEvent.type(field(), "2026.9.1")
    expect(field()).toHaveValue("2026.9.1")
    await userEvent.tab()
    expect(field()).toHaveValue("2026. 09. 01.")
    await save()
    expect(await saved(onSubmit)).toBe("2026-09-01")
  })

  it("shows no error while a day is half typed, and one after the editor leaves", async () => {
    const onSubmit = mountForm("2026-10-24")
    await userEvent.clear(field())
    await userEvent.type(field(), "2026. 1")
    expect(screen.queryByText(hu.errors.invalid_filter)).toBeNull()
    // The save button takes the focus, so the text reaches the form first.
    await save()
    expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
    expect(field()).toHaveValue("2026. 1")
    expect(field()).toBeInvalid()
    expect(field()).toHaveAccessibleDescription(hu.errors.invalid_filter)
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("shows the error when the editor leaves, before any save", async () => {
    mountForm("2026-10-24")
    await userEvent.type(field(), "x")
    expect(field()).toBeValid()
    await userEvent.tab()
    expect(screen.getByText(hu.errors.invalid_filter)).toBeVisible()
    expect(field()).toBeInvalid()
  })

  it.each([
    ["the day it had", "2026. 10. 24.", "2026-10-24"],
    ["another day", "2026. 12. 6.", "2026-12-06"],
    ["nothing", "", null],
  ])(
    "saves %s typed in place of a refused text",
    async (_case, typed, expected) => {
      const onSubmit = mountForm("2026-10-24")
      await userEvent.type(field(), "x")
      await save()
      expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
      await userEvent.clear(field())
      if (typed !== "") {
        await userEvent.type(field(), typed)
      }
      await waitFor(() => {
        expect(screen.queryByText(hu.errors.invalid_filter)).toBeNull()
      })
      await save()
      expect((await saved(onSubmit)) ?? null).toBe(expected)
    }
  )

  it("calls an unreadable text wrong, not missing, when a day is required", async () => {
    const onSubmit = mountForm("2026-10-24", { validate: required() })
    await userEvent.type(field(), "x")
    await save()
    expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
    expect(screen.queryByText(hu.ra.validation.required)).toBeNull()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("refuses a day that the form holds in the Hungarian form", async () => {
    // It looks right in the field, but the server does not read it.
    const onSubmit = mountForm("2026. 09. 15.")
    expect(field()).toHaveValue("2026. 09. 15.")
    fireEvent.submit(field())
    expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
    await act(() => Promise.resolve())
    expect(onSubmit).not.toHaveBeenCalled()
    // Passing through the field puts it right.
    await userEvent.click(field())
    await save()
    expect(await saved(onSubmit)).toBe("2026-09-15")
  })

  it("does not save the old day when Enter is pressed on a text that is none", async () => {
    const onSubmit = mountForm("2026-10-24")
    await userEvent.type(field(), "x{Enter}")
    expect(await screen.findByText(hu.errors.invalid_filter)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("can be emptied, unless it is required", async () => {
    const optional = mountForm("2026-10-24")
    await userEvent.clear(field())
    await save()
    // ra-core's form saves an emptied field as null.
    expect((await saved(optional)) ?? null).toBeNull()
  })

  it("marks and checks a required day", async () => {
    const onSubmit = mountForm("2026-10-24", { validate: required() })
    expect(field()).toBeRequired()
    await userEvent.clear(field())
    await save()
    expect(await screen.findByText(hu.ra.validation.required)).toBeVisible()
    expect(onSubmit).not.toHaveBeenCalled()
  })

  it("opens the admin's calendar on the field's day from a button named like the field, and puts the picked day into the form", async () => {
    const onSubmit = mountForm("2026-10-24")
    // No hidden input of the browser's own date picker.
    expect(document.querySelector('input[type="date"]')).toBeNull()
    const button = screen.getByRole("button", { name: LABEL })
    expect(button).toHaveAttribute("aria-haspopup", "dialog")

    await userEvent.click(button)
    const dialog = await screen.findByRole("dialog", { name: calendar.label })
    expect(within(dialog).getByRole("grid")).toHaveAccessibleName(
      "2026. október"
    )
    expect(
      within(dialog)
        .getAllByRole("columnheader")
        .map((header) => header.textContent)
    ).toEqual(["H", "K", "Sze", "Cs", "P", "Szo", "V"])
    const day = within(dialog).getByRole("button", {
      name: "2026. október 24., szombat",
    })
    expect(day.closest("td")).toHaveAttribute("aria-selected", "true")
    await waitFor(() => {
      expect(day).toHaveFocus()
    })

    // A week later, with the keyboard.
    await userEvent.keyboard("{ArrowDown}{Enter}")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(field()).toHaveValue("2026. 10. 31.")
    expect(button).toHaveFocus()
    await save()
    expect(await saved(onSubmit)).toBe("2026-10-31")
  })

  it("puts a picked day in place of a text that names none, and opens on today's Budapest day then", async () => {
    const onSubmit = mountForm("2026-10-24")
    await userEvent.type(field(), "x")
    await userEvent.tab()
    expect(screen.getByText(hu.errors.invalid_filter)).toBeVisible()

    await userEvent.click(screen.getByRole("button", { name: LABEL }))
    const dialog = await screen.findByRole("dialog", { name: calendar.label })
    // The clock's day, 2026-12-21 in Budapest.
    expect(within(dialog).getByRole("grid")).toHaveAccessibleName(
      "2026. december"
    )
    await userEvent.click(
      within(dialog).getByRole("button", {
        name: "2026. december 6., vasárnap",
      })
    )
    expect(field()).toHaveValue("2026. 12. 06.")
    expect(screen.queryByText(hu.errors.invalid_filter)).toBeNull()
    await save()
    expect(await saved(onSubmit)).toBe("2026-12-06")
  })

  it("opens the calendar on a day that is still being typed", async () => {
    mountForm(null)
    await userEvent.type(field(), "2027. 3. 5.")
    await userEvent.click(screen.getByRole("button", { name: LABEL }))
    const dialog = await screen.findByRole("dialog", { name: calendar.label })
    expect(within(dialog).getByRole("grid")).toHaveAccessibleName(
      "2027. március"
    )
    await waitFor(() => {
      expect(
        within(dialog).getByRole("button", { name: "2027. március 5., péntek" })
      ).toHaveFocus()
    })
  })

  it("calls a text that names no day wrong with the shared message by default", async () => {
    mountForm("2026-10-24", { invalidMessage: undefined })
    await userEvent.type(field(), "x")
    await userEvent.tab()
    expect(screen.getByText(hu.app.form.invalid_day)).toBeVisible()
  })

  it("keeps the calendar closed while the field is disabled", async () => {
    mountForm("2026-10-24", { disabled: true })
    const button = screen.getByRole("button", { name: LABEL })
    expect(button).toBeDisabled()
    await userEvent.click(button)
    expect(screen.queryByRole("dialog")).toBeNull()
  })

  it("shows a value that is no day as it is", () => {
    // A filter from a hand-edited address.
    mountForm("holnap")
    expect(field()).toHaveValue("holnap")
  })
})

/** The folder of the resource screens. */
const RESOURCES = import.meta.dirname

/** An import of the kit's date or date-time input. */
const KIT_DATE_INPUT_IMPORT =
  /import\s*\{[^}]*(?<!\w)Date(?:Time)?Input(?!\w)[^}]*\}\s*from\s*["']@\/components\/admin/

describe("the resource screens", () => {
  it("never use the kit's date inputs, which follow the browser's language", () => {
    const files = readdirSync(RESOURCES, { recursive: true, encoding: "utf8" })
      .filter((file) => /(?<!\.test)\.tsx$/.test(file))
      .map((file) => join(RESOURCES, file))
    expect(files).toContain(join(RESOURCES, "users", "UserList.tsx"))
    expect(
      files
        .filter((file) =>
          KIT_DATE_INPUT_IMPORT.test(readFileSync(file, "utf8"))
        )
        .map((file) => relative(RESOURCES, file))
    ).toEqual([])
  })

  it("recognises such an import", () => {
    for (const name of ["DateInput", "DateTimeInput"]) {
      expect(
        KIT_DATE_INPUT_IMPORT.test(
          `import { DataTable, ${name} } from "@/components/admin"`
        )
      ).toBe(true)
    }
    expect(
      KIT_DATE_INPUT_IMPORT.test(
        'import { DateInput } from "@/resources/DateInput"'
      )
    ).toBe(false)
  })
})
