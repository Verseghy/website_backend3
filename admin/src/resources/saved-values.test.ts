/**
 * `showSavedValues` over a form of react-hook-form: which values a stored save
 * puts into it, which ones it leaves, and what counts as typed afterwards. The
 * forms that use it are tested as a whole: `SaveOnce.edit.test.tsx`,
 * `site-settings/SiteSettingsPage.test.tsx` and `src/auth/AccountPage.test.tsx`.
 */
import { act, renderHook } from "@testing-library/react"
import { useForm, useFormState, type FieldValues } from "react-hook-form"
import { describe, expect, it } from "vitest"

import { showSavedValues } from "./saved-values"
import { hasTypedValue } from "./stale-save/typed-values"

/** The record as it was read. */
const RECORD = { name: "Hírek", color: "#E53935", phones: [{ number: "1" }] }

/** What the form holds at the press: a name with a space that is trimmed. */
const SENT = { ...RECORD, name: " Sport " }

/** The record as the save stored it. */
const SAVED = { ...RECORD, name: "Sport", version: "2" }

/**
 * A form of {@link RECORD} in which {@link SENT} was typed.
 *
 * @param keeps - whether the form keeps its typed values and its errors on a
 *   reset that says nothing about them, as the form of „Fiókom” does.
 * @returns the form's methods, what types a value into a field, and which
 *   fields count as typed.
 */
function typedForm(keeps = false) {
  const { result } = renderHook(() => {
    const form = useForm<FieldValues>({
      defaultValues: RECORD,
      resetOptions: { keepDirtyValues: keeps, keepErrors: keeps },
    })
    const { dirtyFields, errors } = useFormState({ control: form.control })
    // As the inputs of a form do at each render.
    for (const name of Object.keys(RECORD)) {
      form.register(name)
    }
    return { form, dirtyFields, errors }
  })
  const type = (name: string, value: unknown) => {
    act(() => {
      result.current.form.setValue(name, value, { shouldDirty: true })
    })
  }
  type("name", SENT.name)
  return {
    form: result.current.form,
    type,
    typed: () =>
      Object.entries(result.current.dirtyFields)
        .filter(([, dirty]) => hasTypedValue(dirty))
        .map(([name]) => name),
    refused: () => Object.keys(result.current.errors),
  }
}

describe("showSavedValues", () => {
  it.each([
    ["resets whole", false],
    ["keeps its typed values and its errors on a reset", true],
  ])(
    "shows the record as stored, without an error, when nothing changed since the press, in a form that %s",
    (_which, keeps) => {
      const { form, typed, refused } = typedForm(keeps)
      act(() => {
        form.setError("name", { type: "server", message: "Foglalt név." })
      })
      expect(typed()).toEqual(["name"])
      expect(refused()).toEqual(["name"])
      act(() => {
        showSavedValues(form, SAVED, SENT)
      })
      expect(form.getValues()).toEqual(SAVED)
      expect(typed()).toEqual([])
      expect(refused()).toEqual([])
    }
  )

  it.each([
    ["a text", "name", "Sportnap"],
    ["a text that is the old one again", "name", RECORD.name],
    ["a text that was emptied", "name", null],
    ["a field that nobody had typed into before", "color", "#8E24AA"],
    ["a list with a new item", "phones", [{ number: "1" }, { number: "2" }]],
    ["a list that was emptied", "phones", []],
  ])("keeps what changed since the press: %s", (_what, name, value) => {
    const { form, type, typed } = typedForm()
    type(name, value)
    act(() => {
      showSavedValues(form, SAVED, SENT)
    })
    expect(form.getValues()).toEqual({ ...SAVED, [name]: value })
    expect(typed()).toEqual([name])

    // A later reading of the record keeps it too.
    act(() => {
      form.reset({ ...RECORD, name: "Más" }, { keepDirtyValues: true })
    })
    expect(form.getValues(name)).toEqual(value)
  })

  it("counts a change to exactly what was stored as saved", () => {
    const { form, type, typed } = typedForm()
    type("name", SAVED.name)
    act(() => {
      showSavedValues(form, SAVED, SENT)
    })
    expect(form.getValues()).toEqual(SAVED)
    expect(typed()).toEqual([])
  })
})
