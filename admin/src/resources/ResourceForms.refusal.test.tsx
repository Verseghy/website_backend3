/**
 * Where an edit form that stays on its page shows a refusal of its save
 * (`refused-values.ts`): at the input while it holds what was refused, and in
 * a notice of its own when it was corrected before the answer came.
 *
 * „Mentés és szerkesztés”, „Mentés” of a form edited in place, and „Mentés így
 * is” of the stale-save notice. The answer is held back until the test lets it
 * go. A form whose save leads to another page has no such refusal, because it
 * takes no input before the answer: `SaveOnce.test.tsx` ("a create form after a
 * refused save") and `SaveOnce.edit.test.tsx` ("an edit form after a refused
 * save that leads away") type into it, and find the text of the press with the
 * refusal at it. The rows of a list are tested with the site settings
 * (`site-settings/SiteSettingsPage.test.tsx`).
 */
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdmin,
  HttpError,
  Resource,
  testDataProvider,
  type DataProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { TextInput } from "@/components/admin"
import { Notification } from "@/components/admin/notification"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { RESOURCE, button, held, press, settled } from "@/test/saved-form"

import { ResourceEdit, ResourceForm } from "./ResourceForms"

const { fields } = hu.resources.posts
const { save_and_edit, stale_save } = hu.app.form

/** The record as it is stored before the first save. */
const RECORD = {
  id: 7,
  title: "Sport",
  description: "Hírek",
  content: "<p>Régi</p>",
  author_id: 3,
  version: "1",
}

/** What the server answers to a save. */
type Answer = Awaited<ReturnType<DataProvider["update"]>>

/** The provider's `update`, which each test answers. */
const update =
  vi.fn<
    (
      resource: string,
      params: { readonly data: Readonly<Record<string, unknown>> }
    ) => Promise<Answer>
  >()

/** The forms that stay on their page, each with its save button. */
const STAYING = [
  ["„Mentés és szerkesztés”", save_and_edit, false],
  ["„Mentés” of a form edited in place", hu.ra.action.save, true],
] as const

/** The refusal of a text, in the server's words. */
const TOO_LONG = "Legfeljebb 5 karakter lehet."

/**
 * The server's refusal of values, as the data provider rejects with it.
 *
 * @param names - the refused fields.
 */
const refusalOf = (...names: readonly string[]) =>
  new HttpError("errors.field_too_long", 422, {
    errors: Object.fromEntries(
      names.map((name) => [
        name,
        '@@react-admin@@{"message":"errors.field_too_long","args":{"max":5}}',
      ])
    ),
  })

/**
 * The notice of a refusal that came after its input was corrected.
 *
 * @param field - the input's label.
 */
const toldLate = (field: string) =>
  `A mentés nem sikerült. ${field}: ${TOO_LONG} Ha közben már javítottad, mentsd el újra!`

/**
 * Mounts the edit page of record 7.
 *
 * @param inPlace - whether the form is edited in place.
 */
function mount(inPlace: boolean) {
  const page = () => (
    <ResourceEdit redirect={false}>
      <ResourceForm
        inPlace={inPlace}
        ownLabels={{ author_id: "resources.posts.fields.author_name" }}
      >
        <TextInput source="title" />
        <TextInput source="description" />
        {/* Stands for the body editor, whose field has this name. */}
        <TextInput source="content" />
        <TextInput
          source="author_id"
          label="resources.posts.fields.author_name"
        />
      </ResourceForm>
    </ResourceEdit>
  )
  const layout = ({ children }: { readonly children?: ReactNode }) => (
    <>
      {children}
      <Notification />
    </>
  )
  const admin = (
    <CoreAdmin
      dataProvider={testDataProvider({
        getOne: (() =>
          Promise.resolve({
            data: RECORD,
          })) as unknown as DataProvider["getOne"],
        update: update as unknown as DataProvider["update"],
      })}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      layout={layout}
    >
      <Resource name={RESOURCE} edit={page} />
    </CoreAdmin>
  )
  const router = createMemoryRouter([{ path: "/*", element: admin }], {
    initialEntries: [`/${RESOURCE}/7`],
  })
  render(<RouterProvider router={router} />)
}

/**
 * An input of the form.
 *
 * @param name - its label.
 */
const input = (name: string) => screen.findByRole("textbox", { name })

/**
 * Presses a save button and waits until its save is on its way.
 *
 * @param name - the button.
 * @returns what refuses the save.
 */
async function saveHeld(name: string) {
  const answer = held<Answer>()
  update.mockReturnValueOnce(answer.promise)
  const before = update.mock.calls.length
  press(name)
  await waitFor(() => {
    expect(update).toHaveBeenCalledTimes(before + 1)
  })
  return async (refusal: Error) => {
    answer.refuse(refusal)
    await waitFor(() => {
      expect(button(name)).toBeEnabled()
    })
    await settled()
  }
}

/** The refusal that an input shows, if any. */
const shownAt = (field: HTMLElement) =>
  [TOO_LONG].find((message) =>
    (field.getAttribute("aria-describedby") ?? "")
      .split(" ")
      .some((id) => document.getElementById(id)?.textContent?.includes(message))
  )

beforeEach(() => {
  toast.dismiss()
  update.mockReset()
  // ra-core logs every rejected save.
  vi.spyOn(console, "error").mockImplementation(() => undefined)
})

describe.each(STAYING)(
  "a refusal of a save that stays on its page: %s",
  (_way, save, inPlace) => {
    it("is told in a notice when its input was corrected during the save, and holds nothing back", async () => {
      mount(inPlace)
      const title = await input(fields.title)
      await userEvent.type(title, "nap")
      const refuse = await saveHeld(save)
      await userEvent.type(title, "{Backspace}{Backspace}{Backspace}")
      await refuse(refusalOf("title"))

      expect(shownAt(title)).toBeUndefined()
      expect(await screen.findByText(toldLate(fields.title))).toBeVisible()
      expect(title).not.toHaveAttribute("aria-invalid", "true")
      expect(title).toHaveValue("Sport")
      expect(title).toHaveFocus()
      expect(screen.queryByText(hu.ra.message.invalid_form)).toBeNull()

      await saveHeld(save)
      expect(update.mock.lastCall?.[1].data).toMatchObject({ title: "Sport" })
    })

    it("stands at the input that holds what was refused, with the focus where it was", async () => {
      mount(inPlace)
      const title = await input(fields.title)
      const description = await input(fields.description)
      await userEvent.type(title, "nap")
      const refuse = await saveHeld(save)
      // Another input is no correction, and neither is a text typed back.
      await userEvent.type(title, "ok{Backspace}{Backspace}")
      await userEvent.type(description, " és")
      await refuse(refusalOf("title"))

      await waitFor(() => {
        expect(shownAt(title)).toBe(TOO_LONG)
      })
      expect(title).toHaveAttribute("aria-invalid", "true")
      expect(description).toHaveFocus()
      expect(
        await screen.findByText(hu.ra.message.invalid_form)
      ).toBeInTheDocument()
      expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
    })

    it("is one for each input, when one of two was corrected", async () => {
      mount(inPlace)
      const title = await input(fields.title)
      const description = await input(fields.description)
      const refuse = await saveHeld(save)
      await userEvent.type(description, " és")
      await refuse(refusalOf("title", "description"))

      expect(shownAt(title)).toBe(TOO_LONG)
      expect(shownAt(description)).toBeUndefined()
      expect(
        await screen.findByText(toldLate(fields.description))
      ).toBeVisible()
    })

    it("names an input by the label that it shows", async () => {
      mount(inPlace)
      const author = await input(fields.author_name)
      const refuse = await saveHeld(save)
      await userEvent.type(author, "4")
      await refuse(refusalOf("author_id"))

      expect(shownAt(author)).toBeUndefined()
      expect(
        await screen.findByText(toldLate(fields.author_name))
      ).toBeVisible()
    })

    it("stands under the body, which is typed into all the time", async () => {
      mount(inPlace)
      const content = await input(fields.content)
      const refuse = await saveHeld(save)
      await userEvent.type(content, "x")
      await refuse(refusalOf("content"))

      await waitFor(() => {
        expect(shownAt(content)).toBe(TOO_LONG)
      })
      expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
    })

    it("is told after „Mentés így is” too", async () => {
      mount(inPlace)
      const title = await input(fields.title)
      const refuseFirst = await saveHeld(save)
      await refuseFirst(
        new HttpError(hu.errors.record_changed, 409, {
          error: "record_changed",
          description: "",
        })
      )
      await screen.findByRole("button", { name: stale_save.overwrite })
      const refuse = await saveHeld(stale_save.overwrite)
      await userEvent.type(title, "{Backspace}")
      await refuse(refusalOf("title"))

      expect(shownAt(title)).toBeUndefined()
      expect(await screen.findByText(toldLate(fields.title))).toBeVisible()
      expect(title).toHaveValue("Spor")
    })
  }
)
