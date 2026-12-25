/**
 * The probe form of the tests of a form that is being saved
 * (`src/resources/SaveOnce.tsx`), on a create page
 * (`src/resources/SaveOnce.test.tsx`) and on an edit page
 * (`src/resources/SaveOnce.edit.test.tsx`), and what the two do with it.
 *
 * Why it exists: both pages keep the same promise, that nothing is typed into
 * a form that is about to go, and save it once. So both are tried with the
 * same inputs, the same keys and clicks, and the same ways to press a save
 * button.
 *
 * None of the helpers waits for a slow moment: {@link held} keeps an answer or
 * a page back until the test lets it go.
 */
import { act, fireEvent, screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { useInput } from "ra-core"
import { useEffect } from "react"
import { createPortal } from "react-dom"
import { expect } from "vitest"

import { BooleanInput, TextInput } from "@/components/admin"
import { hu } from "@/i18n/hu"
import { DateInput } from "@/resources/DateInput"

/** The resource of the probe form, whose fields have Hungarian names. */
export const RESOURCE = "posts"

/** The instant at which the date input's calendar opens. */
export const NOW = Date.parse("2026-12-21T10:00:00Z")

/** The fields' Hungarian labels. */
const { title, date, featured } = hu.resources.posts.fields

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/** Every save button of a create page and of an edit page. */
export const SAVE_BUTTONS = [save_and_back, save_and_edit, save_and_new]

/** The name of the button that stands for an input's popup. */
const POPUP = "a felugró ablak"

/**
 * A promise that the test settles.
 *
 * @returns the promise, and what fulfils and rejects it.
 */
export function held<T>() {
  let letGo: (value: T) => void = () => undefined
  let refuse: (error: Error) => void = () => undefined
  const promise = new Promise<T>((resolve, reject) => {
    letGo = resolve
    refuse = reject
  })
  return { promise, letGo, refuse }
}

/**
 * An input whose popup, elsewhere in the page, takes a key by itself, as the
 * search of a record picker takes Enter.
 *
 * @param props.onOpened - called once for each form that is mounted.
 * @returns the popup, whose text is the input's value.
 */
function PopupInput({ onOpened }: { readonly onOpened: () => void }) {
  const { field } = useInput({ source: "color", defaultValue: "zárva" })
  useEffect(() => {
    onOpened()
  }, [onOpened])
  return createPortal(
    <button
      type="button"
      aria-label={POPUP}
      onKeyDown={() => {
        field.onChange("leütve")
      }}
    >
      {String(field.value)}
    </button>,
    document.body
  )
}

/**
 * The inputs of the probe form: a text, a day with a calendar, a switch, and
 * one with a popup of its own.
 *
 * @param props.onOpened - called once for each form that is mounted.
 * @returns the inputs.
 */
export function ProbeInputs({ onOpened }: { readonly onOpened: () => void }) {
  return (
    <>
      <TextInput source="title" />
      <DateInput source="date" />
      <BooleanInput source="featured" />
      <PopupInput onOpened={onOpened} />
    </>
  )
}

/** The text input, once the form is there. */
export const titleField = () => screen.findByRole("textbox", { name: title })

/** The day's input. */
export const dateField = () => screen.getByRole("textbox", { name: date })

/** The button that opens the day's calendar. */
export const calendarButton = () =>
  screen.getByRole("button", { name: new RegExp(`^${date}`) })

/** The switch. */
export const featuredSwitch = () =>
  screen.getByRole("switch", { name: featured })

/** What stands for an input's popup. */
export const popup = () => screen.getByRole("button", { name: POPUP })

/**
 * A button of the page.
 *
 * @param name - its label.
 */
export const button = (name: string) => screen.getByRole("button", { name })

/**
 * Lets everything that an answer started come to its end: the callbacks of the
 * save, the form's own end of it, and what React renders for both.
 */
export const settled = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        setTimeout(resolve)
      })
  )

/**
 * Watches a save button.
 *
 * @param saveButton - the button.
 * @returns whether it was closed at each change of the page since, for as
 *   long as it was on the screen.
 */
export function watch(saveButton: HTMLElement): readonly boolean[] {
  const closed: boolean[] = []
  new MutationObserver(() => {
    if (saveButton.isConnected) {
      closed.push(saveButton.matches(":disabled"))
    }
  }).observe(document.body, {
    attributes: true,
    childList: true,
    subtree: true,
  })
  return closed
}

/**
 * Presses a button as assistive technology does: without the focus, and
 * without closing a popup that is open.
 *
 * @param name - the button's label.
 */
export function press(name: string): void {
  act(() => {
    button(name).click()
  })
}

/** Tries every way to save the form on the screen once more. */
export async function saveAgainEveryWay(): Promise<void> {
  const field = await titleField()
  for (const name of SAVE_BUTTONS) {
    await userEvent.dblClick(button(name))
    press(name)
    await settled()
  }
  await userEvent.type(field, "{Enter}")
  // What a browser sends for Enter while the submit button works.
  fireEvent.submit(field)
  await settled()
}

/** Tries to change every input of the form on the screen. */
export async function changeEveryInput(): Promise<void> {
  const field = await titleField()
  await userEvent.type(field, " és{Backspace}")
  await userEvent.click(field)
  await userEvent.paste("beillesztve")
  // The letter that an input method composes: no `beforeinput` holds it up.
  fireEvent.change(field, { target: { value: "ékezet" } })
  await userEvent.type(dateField(), "1")
  await userEvent.click(calendarButton())
  expect(screen.queryByRole("dialog")).toBeNull()
  await userEvent.click(featuredSwitch())
  for (const control of [featuredSwitch(), popup()]) {
    act(() => {
      control.focus()
    })
    await userEvent.keyboard(" ")
  }
}

/** Expects the form as it was when it was saved. */
export async function expectUnchanged(): Promise<void> {
  expect(await titleField()).toHaveValue("Sport")
  expect(dateField()).toHaveValue("2026. 10. 24.")
  expect(featuredSwitch()).not.toBeChecked()
  expect(popup()).toHaveTextContent("zárva")
}
