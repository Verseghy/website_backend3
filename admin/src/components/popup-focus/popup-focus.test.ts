/**
 * The two rules of a popup's keyboard (`popup-focus.ts`): which key press is
 * the repeat of a held Enter, and when the focus goes back to the button. In
 * the fields that use them they are tested in `RecordPicker.test.tsx`,
 * `DishPicker.test.tsx` and `DayCalendar.test.tsx`, and in a browser, whose
 * popups fade out, in `e2e/record-picker.spec.ts`,
 * `e2e/canteen-week-keyboard.spec.ts` and `e2e/event-forms.spec.ts`.
 */
import fc from "fast-check"
import { afterEach, describe, expect, it } from "vitest"

import { repeatsEnter, returnFocus } from "./popup-focus"

describe("repeatsEnter", () => {
  it("is true only for an Enter after the first", () => {
    expect(repeatsEnter({ key: "Enter", repeat: false })).toBe(false)
    expect(repeatsEnter({ key: "Enter", repeat: true })).toBe(true)
  })

  it("is never true for another key, held or not", () => {
    fc.assert(
      fc.property(
        fc
          .oneof(
            fc.string({ unit: "grapheme", minLength: 1, maxLength: 1 }),
            fc.constantFrom("Tab", "Escape", " ", "ArrowDown", "Backspace")
          )
          .filter((key) => key !== "Enter"),
        fc.boolean(),
        (key, repeat) => {
          expect(repeatsEnter({ key, repeat })).toBe(false)
        }
      )
    )
  })
})

describe("returnFocus", () => {
  /**
   * Puts a button, a popup with an input and another input on the page.
   *
   * @returns the four elements.
   */
  function mount() {
    document.body.innerHTML =
      '<button id="opener"></button><div id="popup"><input id="inside" /></div><input id="elsewhere" />'
    const find = (id: string) => document.getElementById(id) as HTMLElement
    return {
      opener: find("opener"),
      popup: find("popup"),
      inside: find("inside"),
      elsewhere: find("elsewhere"),
    }
  }

  afterEach(() => {
    document.body.innerHTML = ""
  })

  it("gives the button the focus that the popup holds", () => {
    const { opener, popup, inside } = mount()
    inside.focus()
    returnFocus(popup, opener)
    expect(opener).toHaveFocus()
  })

  it("leaves the focus where the editor has moved it", () => {
    const { opener, popup, elsewhere } = mount()
    elsewhere.focus()
    returnFocus(popup, opener)
    expect(elsewhere).toHaveFocus()
  })

  it("does nothing without a popup, and nothing breaks without a button", () => {
    const { opener, popup, inside } = mount()
    inside.focus()
    returnFocus(null, opener)
    expect(inside).toHaveFocus()
    returnFocus(popup, null)
    expect(inside).toHaveFocus()
  })
})
