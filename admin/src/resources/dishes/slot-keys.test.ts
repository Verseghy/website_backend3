/**
 * The keyboard of a dish slot in the week editor's grid (`slot-keys.ts`,
 * ADR 0018 §4.2 "Keyboard"): which key presses type into the slot's search,
 * which take its dish off and which stay the browser's, and what the search
 * holds as characters arrive while the popup opens. Examples first, then the
 * properties that hold for every key press. In the screen it is tested in
 * `DishPicker.test.tsx` and `canteen-weeks/CanteenWeekPage.test.tsx`, and in
 * a browser in `e2e/canteen-week-keyboard.spec.ts`.
 */
import fc from "fast-check"
import { describe, expect, it } from "vitest"

import {
  CLEAR_KEYS,
  CLEAR_KEY_SHORTCUTS,
  repeatsEnter,
  searchTextAfter,
  slotKeyAction,
  typesCharacter,
  type SlotKeyPress,
  type SlotState,
} from "./slot-keys"

/** The search box's `maxlength` in the picker (`MAX_TERM`). */
const MAX = 200

/**
 * A key press without a modifier.
 *
 * @param key - the key's value.
 * @param more - the modifiers to set.
 * @returns the press.
 */
function press(key: string, more: Partial<SlotKeyPress> = {}): SlotKeyPress {
  return {
    key,
    ctrlKey: false,
    metaKey: false,
    altKey: false,
    altGraph: false,
    isComposing: false,
    ...more,
  }
}

/** A closed slot without a dish. */
const EMPTY: SlotState = { holdsDish: false, isOpen: false }

/** A closed slot that holds a dish. */
const FILLED: SlotState = { holdsDish: true, isOpen: false }

/** A slot whose popup is open, before the search box has the focus. */
const OPENING: SlotState = { holdsDish: true, isOpen: true }

/** AltGr as Windows reports it: Ctrl and Alt together, with AltGraph. */
const ALT_GR = { ctrlKey: true, altKey: true, altGraph: true } as const

/** Named keys of the `KeyboardEvent.key` values. */
const NAMED_KEYS = [
  "Enter",
  "Tab",
  "Escape",
  "ArrowDown",
  "ArrowUp",
  "ArrowLeft",
  "ArrowRight",
  "Home",
  "End",
  "PageUp",
  "PageDown",
  "Insert",
  "F2",
  "F5",
  "Shift",
  "Control",
  "Alt",
  "AltGraph",
  "Meta",
  "CapsLock",
  "Dead",
  "Unidentified",
] as const

/** Any key press, with any modifiers. */
const anyPress = (key: fc.Arbitrary<string>) =>
  fc.record({
    key,
    ctrlKey: fc.boolean(),
    metaKey: fc.boolean(),
    altKey: fc.boolean(),
    altGraph: fc.boolean(),
    isComposing: fc.boolean(),
  })

/** One code point, of the whole Unicode range. */
const oneCodePoint = fc.string({ unit: "binary", minLength: 1, maxLength: 1 })

/** Any state of a slot. */
const anySlot = fc.record({ holdsDish: fc.boolean(), isOpen: fc.boolean() })

/** A key's name: one of {@link NAMED_KEYS}, or any longer value. */
const keyName = fc.oneof(
  fc.constantFrom(...NAMED_KEYS),
  fc.string({ unit: "grapheme", minLength: 2, maxLength: 8 })
)

describe("a key pressed on a slot's button", () => {
  it("types a character into the search, with Shift, an accent or AltGr", () => {
    expect(slotKeyAction(press("g"), EMPTY)).toEqual({
      kind: "search",
      text: "g",
    })
    // Shift gives the key's capital, which is the key's value then.
    expect(slotKeyAction(press("Á"), FILLED)).toEqual({
      kind: "search",
      text: "Á",
    })
    expect(slotKeyAction(press("ő"), EMPTY)).toEqual({
      kind: "search",
      text: "ő",
    })
    expect(slotKeyAction(press("7"), EMPTY)).toEqual({
      kind: "search",
      text: "7",
    })
    // AltGr+V on a Hungarian keyboard.
    expect(slotKeyAction(press("@", ALT_GR), EMPTY)).toEqual({
      kind: "search",
      text: "@",
    })
  })

  it("leaves Space, Enter, Tab and the other named keys on a closed slot to the browser", () => {
    for (const key of [" ", ...NAMED_KEYS]) {
      expect(slotKeyAction(press(key), FILLED)).toEqual({ kind: "pass" })
    }
  })

  it("types a space into the search while the popup opens, and leaves the slot's dish alone then", () => {
    expect(slotKeyAction(press(" "), OPENING)).toEqual({
      kind: "search",
      text: " ",
    })
    for (const key of CLEAR_KEYS) {
      expect(slotKeyAction(press(key), OPENING)).toEqual({ kind: "pass" })
    }
  })

  it("leaves a shortcut with Ctrl, Alt or the Command key to the browser", () => {
    expect(slotKeyAction(press("s", { ctrlKey: true }), EMPTY)).toEqual({
      kind: "pass",
    })
    expect(slotKeyAction(press("f", { altKey: true }), EMPTY)).toEqual({
      kind: "pass",
    })
    expect(slotKeyAction(press("r", { metaKey: true }), EMPTY)).toEqual({
      kind: "pass",
    })
    // Ctrl and Alt without AltGr are a shortcut too.
    expect(
      slotKeyAction(press("a", { ctrlKey: true, altKey: true }), EMPTY)
    ).toEqual({ kind: "pass" })
  })

  it("types nothing while an input method composes", () => {
    expect(slotKeyAction(press("a", { isComposing: true }), EMPTY)).toEqual({
      kind: "pass",
    })
  })

  it("takes the dish off with Delete or Backspace, only from a slot that holds one, and only without a modifier", () => {
    for (const key of CLEAR_KEYS) {
      expect(slotKeyAction(press(key), FILLED)).toEqual({ kind: "clear" })
      expect(slotKeyAction(press(key), EMPTY)).toEqual({ kind: "pass" })
      expect(slotKeyAction(press(key, { ctrlKey: true }), FILLED)).toEqual({
        kind: "pass",
      })
      expect(slotKeyAction(press(key, ALT_GR), FILLED)).toEqual({
        kind: "pass",
      })
    }
    expect(CLEAR_KEY_SHORTCUTS).toBe("Delete Backspace")
  })
})

describe("a held key", () => {
  it("is a repeated Enter only for an Enter after the first", () => {
    expect(repeatsEnter({ key: "Enter", repeat: false })).toBe(false)
    expect(repeatsEnter({ key: "Enter", repeat: true })).toBe(true)
  })

  it("is never one for another key, held or not", () => {
    fc.assert(
      fc.property(
        fc.oneof(oneCodePoint, keyName).filter((key) => key !== "Enter"),
        fc.boolean(),
        (key, repeat) => {
          expect(repeatsEnter({ key, repeat })).toBe(false)
        }
      )
    )
  })
})

describe("the keyboard's properties", () => {
  it("types every character of one code point, pressed alone or with AltGr, whatever the slot holds, but white space on a closed slot", () => {
    fc.assert(
      fc.property(
        oneCodePoint,
        fc.boolean(),
        anySlot,
        (key, withAltGr, slot) => {
          const pressed = press(key, withAltGr ? ALT_GR : {})
          expect(typesCharacter(pressed)).toBe(true)
          expect(slotKeyAction(pressed, slot)).toEqual(
            slot.isOpen || key.trim() !== ""
              ? { kind: "search", text: key }
              : { kind: "pass" }
          )
        }
      )
    )
  })

  it("never acts while an input method composes or with the Command key", () => {
    fc.assert(
      fc.property(
        anyPress(fc.oneof(oneCodePoint, keyName)),
        anySlot,
        fc.constantFrom("isComposing", "metaKey"),
        (pressed, slot, held) => {
          expect(slotKeyAction({ ...pressed, [held]: true }, slot)).toEqual({
            kind: "pass",
          })
        }
      )
    )
  })

  it("never acts on Ctrl or Alt without AltGr: a shortcut stays the browser's", () => {
    fc.assert(
      fc.property(
        anyPress(
          fc.oneof(oneCodePoint, keyName, fc.constantFrom(...CLEAR_KEYS))
        ),
        anySlot,
        (pressed, slot) => {
          fc.pre(pressed.ctrlKey || pressed.altKey)
          expect(slotKeyAction({ ...pressed, altGraph: false }, slot)).toEqual({
            kind: "pass",
          })
        }
      )
    )
  })

  it("leaves every key's name to the browser but Delete and Backspace", () => {
    fc.assert(
      fc.property(anyPress(keyName), anySlot, (pressed, slot) => {
        expect(typesCharacter(pressed)).toBe(false)
        expect(slotKeyAction(pressed, slot)).toEqual({ kind: "pass" })
      })
    )
  })

  it("only ever types the pressed key itself, one code point, and takes a dish only off a closed slot that holds one", () => {
    fc.assert(
      fc.property(
        anyPress(
          fc.oneof(oneCodePoint, keyName, fc.constantFrom(...CLEAR_KEYS))
        ),
        anySlot,
        (pressed, slot) => {
          const action = slotKeyAction(pressed, slot)
          if (action.kind === "search") {
            expect(action.text).toBe(pressed.key)
            expect(Array.from(action.text)).toHaveLength(1)
          }
          if (action.kind === "clear") {
            expect(slot).toEqual(FILLED)
            expect(CLEAR_KEYS).toContain(pressed.key)
          }
        }
      )
    )
  })
})

describe("the search as characters arrive", () => {
  it("starts afresh on a closed slot and goes on while the popup opens", () => {
    expect(searchTextAfter("régi", false, "g", MAX)).toBe("g")
    expect(searchTextAfter("g", true, "u", MAX)).toBe("gu")
    expect(searchTextAfter("", true, "g", MAX)).toBe("g")
  })

  it("takes no character beyond the search box's length", () => {
    const full = "a".repeat(MAX)
    expect(searchTextAfter(full, true, "b", MAX)).toBe(full)
    expect(searchTextAfter(full.slice(1), true, "b", MAX)).toBe(
      `${full.slice(1)}b`
    )
    // A character of two code units does not fit into one left.
    expect(searchTextAfter(full.slice(1), true, "😀", MAX)).toBe(full.slice(1))
    expect(searchTextAfter("", false, "😀", 1)).toBe("")
  })

  it("holds every name typed a character at a time from a closed slot", () => {
    fc.assert(
      fc.property(fc.string({ unit: "grapheme", maxLength: 40 }), (name) => {
        // A grapheme may take several code units.
        fc.pre(name.length <= MAX)
        const typed = Array.from(name)
        expect(
          typed.reduce(
            (text, character, index) =>
              searchTextAfter(text, index > 0, character, MAX),
            "previous search"
          )
        ).toBe(typed.length === 0 ? "previous search" : name)
      })
    )
  })

  it("never grows beyond the search box's length, and forgets the old search on a closed slot", () => {
    fc.assert(
      fc.property(
        fc.nat({ max: 12 }),
        fc.string({ unit: "binary", maxLength: 12 }),
        fc.boolean(),
        oneCodePoint,
        (maxLength, before, isOpen, typed) => {
          fc.pre(before.length <= maxLength)
          const after = searchTextAfter(before, isOpen, typed, maxLength)
          expect(after.length).toBeLessThanOrEqual(maxLength)
          if (isOpen) {
            expect([before, before + typed]).toContain(after)
          } else {
            expect(["", typed]).toContain(after)
          }
        }
      )
    )
  })
})
