/**
 * A save reads the date fields of a form as they stand, also the one that the
 * editor is still typing in (ADR 0021 §5): a text that names no day or time
 * refuses the save at its field, however the save comes, and a readable one is
 * saved. The fields' own tests save with a button that takes the focus out of
 * the field first (`DateInput.test.tsx`, `WallTimeInput.test.tsx`); here the
 * cursor stays in it, as it does for Enter and for a button that Safari does
 * not focus.
 */
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  ResourceContextProvider,
  ResourceDefinitionContextProvider,
  TestMemoryRouter,
  testDataProvider,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { DateInput } from "./DateInput"
import { ResourceCreate, ResourceForm } from "./ResourceForms"
import { WallTimeInput } from "./WallTimeInput"

/** A resource whose fields have Hungarian names; the form is this test's own. */
const RESOURCE = "events"

const { fields } = hu.resources.events
const { form } = hu.app

/** The two fields: which one it is, and its error. */
const FIELDS = {
  day: { label: fields.ends_at, error: form.invalid_day },
  time: { label: fields.starts_at, error: form.invalid_wall_time },
} as const

/** Presses a button of the toolbar without the focus. */
const press = (name: string) => () => {
  act(() => {
    screen.getByRole("button", { name }).click()
  })
}

/** Every way to save the form, none of which leaves the field. */
const WAYS: readonly (readonly [string, (input: Element) => unknown])[] = [
  [form.save_and_back, press(form.save_and_back)],
  [form.save_and_edit, press(form.save_and_edit)],
  [form.save_and_new, press(form.save_and_new)],
  ["Enter", () => userEvent.keyboard("{Enter}")],
  ["a submit event", (input) => fireEvent.submit(input)],
]

/** A text for each field, and what a save makes of it. */
const TEXTS = [
  ["day", "x", undefined],
  ["day", "2026. 10", undefined],
  ["day", "2026.9.1", "2026-09-01"],
  ["time", "2026. 10. 24.", undefined],
  ["time", "2026. 10. 24. 19:", undefined],
  ["time", "2026.10.24. 9:05", "2026-10-24 09:05:00"],
] as const

/**
 * Mounts the create page of a form with one field of each kind.
 *
 * @returns the data provider's `create`, which answers no save.
 */
function mount() {
  const create = vi.fn(() => new Promise<never>(() => undefined))
  render(
    <TestMemoryRouter>
      <CoreAdminContext
        dataProvider={testDataProvider({ create })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      >
        <ResourceDefinitionContextProvider
          definitions={{
            [RESOURCE]: { name: RESOURCE, hasCreate: true, hasEdit: true },
          }}
        >
          <ResourceContextProvider value={RESOURCE}>
            <ResourceCreate>
              <ResourceForm>
                <DateInput source="ends_at" />
                <WallTimeInput source="starts_at" pickedTime="00:00:00" />
              </ResourceForm>
            </ResourceCreate>
          </ResourceContextProvider>
        </ResourceDefinitionContextProvider>
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return create
}

describe.each(WAYS)("a save by „%s” from inside a date field", (_way, save) => {
  it.each(TEXTS)("reads the %s „%s” as %s", async (kind, text, expected) => {
    const create = mount()
    const { label, error } = FIELDS[kind]
    const input = await screen.findByRole("textbox", {
      name: new RegExp(label),
    })
    await userEvent.type(input, text)
    expect(screen.queryByText(error)).toBeNull()
    await save(input)

    if (expected === undefined) {
      expect(await screen.findByText(error)).toBeVisible()
      expect(input).toHaveAccessibleDescription(error)
      expect(input).toHaveValue(text)
      expect(create).not.toHaveBeenCalled()
    } else {
      await waitFor(() => {
        expect(create).toHaveBeenCalledTimes(1)
      })
      expect(create).toHaveBeenCalledWith(
        RESOURCE,
        expect.objectContaining({
          data: expect.objectContaining({
            [kind === "day" ? "ends_at" : "starts_at"]: expected,
          }),
        })
      )
    }
    expect(input).toHaveFocus()
  })
})
