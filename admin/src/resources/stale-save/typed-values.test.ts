/**
 * `hasTypedValue` over the shapes of react-hook-form's `dirtyFields`, and
 * over the reset that makes it needed: a new reading of the record with
 * `keepDirtyValues`, after which `isDirty` is `false` although a typed value
 * stays.
 */
import { act, renderHook, waitFor } from "@testing-library/react"
import { useForm, useFormState } from "react-hook-form"
import { describe, expect, it } from "vitest"

import { hasTypedValue } from "./typed-values"

/** A label's values, as a form reads them. */
interface LabelValues {
  readonly name: string
  readonly color: string
}

describe("hasTypedValue", () => {
  it.each([
    ["no dirty fields", {}, false],
    ["a field marked false", { name: false }, false],
    ["a typed field", { name: true }, true],
    ["a list with no typed item", { label_ids: [false, undefined] }, false],
    ["a list with a typed item", { label_ids: [false, true] }, true],
    ["a part of a field", { image: { file: true } }, true],
    ["parts that are all untouched", { image: { file: false } }, false],
    ["no object at all", undefined, false],
    ["a stray value", "name", false],
  ])("answers for %s", (_what, dirtyFields, expected) => {
    expect(hasTypedValue(dirtyFields)).toBe(expected)
  })

  it("still sees the typed value after a new reading that keeps it, unlike isDirty", async () => {
    const { result, rerender } = renderHook(
      ({ record }: { record: LabelValues }) => {
        const form = useForm<LabelValues>({
          values: record,
          resetOptions: { keepDirtyValues: true },
        })
        const { isDirty, dirtyFields } = useFormState({ control: form.control })
        return { form, isDirty, dirtyFields }
      },
      { initialProps: { record: { name: "Hírek", color: "#E53935" } } }
    )
    act(() => {
      result.current.form.setValue("name", "Hírek ma", { shouldDirty: true })
    })
    await waitFor(() => expect(result.current.isDirty).toBe(true))
    expect(hasTypedValue(result.current.dirtyFields)).toBe(true)

    // A new reading of the record, as the forms take it.
    rerender({ record: { name: "Más", color: "#8E24AA" } })
    await waitFor(() =>
      expect(result.current.form.getValues()).toEqual({
        name: "Hírek ma",
        color: "#8E24AA",
      })
    )
    expect(result.current.isDirty).toBe(false)
    expect(hasTypedValue(result.current.dirtyFields)).toBe(true)
  })
})
