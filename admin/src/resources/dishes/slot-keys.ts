/**
 * The keyboard of a dish slot in the week editor's grid, „Heti étlap”
 * (parity NEW-11): what a key pressed on a slot's button does, and what the
 * slot's search then holds. Pure, so that the rules are tested on their own
 * (`slot-keys.test.ts`), with properties where they have some;
 * `DishPicker.tsx` applies them when its holder asks for keyboard entry
 * (`keyboardEntry`).
 *
 * What the ADR decides and what it leaves open: ADR 0018 §4.2 ("Keyboard")
 * says that Tab moves through the slots row by row and that Enter picks the
 * highlighted dish, and §4.3 that the dish picker is a type-ahead. Neither
 * says how a search is opened or a dish taken off from the keyboard. That
 * typing on a slot opens its search, that Delete and Backspace take its dish
 * off, and that the dish's „×” is no Tab stop are choices of the slice that
 * built this, which the ADR does not state.
 *
 * Why the slot's button needs rules of its own: each slot is a button that
 * opens the dish picker's popup, whose search box takes the typing and whose
 * Enter picks the highlighted dish. A week is entered a slot at a time, so
 * the button takes the typing as the search box does:
 *
 * - **A typed character** opens the search with that character in it, so a
 *   name is typed right after Tab, with no Enter to open the popup first.
 *   The popup moves the focus into its search box a frame after it opens
 *   (Base UI's focus manager), so the characters typed meanwhile still reach
 *   the button, and each of them joins the search ({@link searchTextAfter}),
 *   a space included, which on a closed slot presses the button.
 * - **Delete and Backspace** take the slot's dish off, which is what the
 *   dish's own „×” does. That button is no Tab stop in the week editor, so
 *   that Tab moves from slot to slot, row by row, and these keys are its
 *   keyboard.
 * - **Every other key** is the browser's: Tab and Shift+Tab move the focus
 *   in the page's order, which is the grid's order of the rows and their
 *   slots, Enter and Space open the popup as any button's press does, with an
 *   empty search, and a key with Ctrl, Alt or the Command key is a shortcut,
 *   never a character, except AltGr's characters (Windows reports AltGr as
 *   Ctrl and Alt together).
 *
 * One rule holds for every dish slot, the single-day form's too: a held
 * Enter acts once ({@link repeatsEnter}).
 */

/**
 * The keys that take a slot's dish off ({@link slotKeyAction}), as
 * `aria-keyshortcuts` names them.
 */
export const CLEAR_KEYS = ["Delete", "Backspace"] as const

/** {@link CLEAR_KEYS} as the value of the button's `aria-keyshortcuts`. */
export const CLEAR_KEY_SHORTCUTS = CLEAR_KEYS.join(" ")

/** What a key press on a slot's button carries, as a `KeyboardEvent` has it. */
export interface SlotKeyPress {
  /** The key's value: the character it types, or the key's name. */
  readonly key: string
  /** Whether Ctrl was held. */
  readonly ctrlKey: boolean
  /** Whether the Command key (or the Windows key) was held. */
  readonly metaKey: boolean
  /** Whether Alt (Option) was held. */
  readonly altKey: boolean
  /**
   * Whether AltGr was held (`getModifierState("AltGraph")`), which types the
   * characters of a key's third level, such as `@` on a Hungarian keyboard.
   */
  readonly altGraph: boolean
  /** Whether an input method is composing a character meanwhile. */
  readonly isComposing: boolean
}

/**
 * Whether a key press is the repeat of an Enter that is held down, which a
 * slot ignores on its button and in its search box. The first press picks
 * the highlighted dish and gives the focus back to the button; a repeat
 * would press that button, and the next one would pick the first dish of the
 * new, empty search in place of the chosen one.
 *
 * @param press - the key press, as a `KeyboardEvent` has it.
 * @returns `true` for every Enter after the first while the key is down.
 */
export function repeatsEnter({
  key,
  repeat,
}: {
  readonly key: string
  readonly repeat: boolean
}): boolean {
  return repeat && key === "Enter"
}

/** What a slot is like when a key is pressed on its button. */
export interface SlotState {
  /** Whether it holds a dish, which Delete and Backspace take off. */
  readonly holdsDish: boolean
  /**
   * Whether its popup is open: the key was pressed before the search box had
   * the focus.
   */
  readonly isOpen: boolean
}

/** What a key pressed on a slot's button does. */
export type SlotKeyAction =
  /** Opens the slot's search, or goes on with it, with `text` typed. */
  | { readonly kind: "search"; readonly text: string }
  /** Takes the slot's dish off. */
  | { readonly kind: "clear" }
  /** Nothing of the slot's own: the browser's default stands. */
  | { readonly kind: "pass" }

/**
 * Whether a key press types a character.
 *
 * @param press - the key press.
 * @returns `true` for a key whose value is one character, a space included,
 *   pressed without Ctrl, Alt or the Command key, or with AltGr, outside an
 *   input method's composition.
 */
export function typesCharacter(press: SlotKeyPress): boolean {
  if (press.isComposing || press.metaKey) {
    return false
  }
  // Windows reports AltGr as Ctrl and Alt together; its characters are
  // typed, while every other press with Ctrl or Alt is a shortcut.
  if ((press.ctrlKey || press.altKey) && !press.altGraph) {
    return false
  }
  // A key's name (`Enter`, `ArrowDown`, `F5`, `Dead`) is longer than one
  // character; the value of a key that types is the character itself.
  return Array.from(press.key).length === 1
}

/**
 * What a key pressed on a slot's button does.
 *
 * @param press - the key press.
 * @param slot - the slot's state.
 * @returns `search` with the typed character for a key that types one
 *   ({@link typesCharacter}), white space only while the popup is open, since
 *   Space presses the button of a closed slot; `clear` for Delete or
 *   Backspace without a modifier on a closed slot that holds a dish;
 *   otherwise `pass`.
 */
export function slotKeyAction(
  press: SlotKeyPress,
  { holdsDish, isOpen }: SlotState
): SlotKeyAction {
  if (typesCharacter(press) && (isOpen || press.key.trim() !== "")) {
    return { kind: "search", text: press.key }
  }
  const isPlain =
    !press.ctrlKey && !press.metaKey && !press.altKey && !press.isComposing
  if (
    holdsDish &&
    // On an open slot these keys are about the search, not about the dish.
    !isOpen &&
    isPlain &&
    (CLEAR_KEYS as readonly string[]).includes(press.key)
  ) {
    return { kind: "clear" }
  }
  return { kind: "pass" }
}

/**
 * The slot's search once a character was typed on its button.
 *
 * @param text - what the search holds now.
 * @param isOpen - whether the popup is open: a character typed while it
 *   opens, before its search box has the focus, joins the search, while one
 *   typed on a closed slot starts a new search, as every opening does.
 * @param typed - the typed character.
 * @param maxLength - the longest search that the search box takes.
 * @returns the new search: `typed` alone on a closed slot, `text` and
 *   `typed` on an open one, and without `typed` when that would be longer
 *   than `maxLength` (counted as the search box's `maxlength` counts, in
 *   UTF-16 code units), as the search box takes no more.
 */
export function searchTextAfter(
  text: string,
  isOpen: boolean,
  typed: string,
  maxLength: number
): string {
  const before = isOpen ? text : ""
  const next = before + typed
  return next.length > maxLength ? before : next
}
