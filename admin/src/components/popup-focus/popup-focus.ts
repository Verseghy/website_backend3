/**
 * The keyboard of a popup that a field's button opens and that a choice or
 * Escape closes: the record picker (`src/resources/RecordPicker.tsx`), the
 * dish picker (`src/resources/dishes/DishPicker.tsx`) and the calendar
 * (`src/components/day-calendar/DayCalendar.tsx`). An editor who fills a form
 * from the keyboard presses Enter to choose and Tab to go on, without a pause
 * between the two.
 *
 * The media library over the body editor's link form
 * (`src/components/site-rich-text/LinkPopover.tsx`) follows the same two
 * rules. It is a modal dialog, which nothing outside can take the focus from,
 * so the form gives the focus back without asking where it is, and shares
 * only {@link repeatsEnter}.
 *
 * Why Base UI's popover alone is not enough:
 *
 * - **The focus goes back late.** The popover gives it back to the button
 *   only once the popup has faded out and is gone. A Tab pressed before that
 *   moves the focus from where it was in the closing popup, and it ends on
 *   the button again or on no field at all: the Tab is lost, and so is what
 *   is typed next. {@link returnFocus} gives the focus back as the popup
 *   starts to close.
 * - **A held key repeats.** The first Enter chooses and gives the focus back
 *   to the button; the browser sends the repeats of the same press there,
 *   where Enter opens the popup again. {@link repeatsEnter} tells them apart.
 */

/**
 * Whether a key press is the repeat of an Enter that is held down, which the
 * button and the popup ignore: one press opens or chooses once, however long
 * the key is held. A Space needs no such rule, because a button is pressed
 * when Space is released.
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

/**
 * Gives the focus back to the button of a popup that is about to close, only
 * while the popup holds the focus: a popup may also close after the editor
 * has moved on (a dish whose create the server answers late), and the focus
 * then stays where the editor has put it.
 *
 * Call it when a choice or Escape closes the popup. A click outside keeps the
 * focus where it was clicked, and a Tab out of the popup moves it by itself.
 *
 * @param popup - the popup's element, or `null` when it is not shown.
 * @param button - the button that opened it, or `null` when it is gone.
 */
export function returnFocus(
  popup: HTMLElement | null,
  button: HTMLElement | null
): void {
  if (popup?.contains(popup.ownerDocument.activeElement) === true) {
    // Without a scroll, as Base UI's own return.
    button?.focus({ preventScroll: true })
  }
}
