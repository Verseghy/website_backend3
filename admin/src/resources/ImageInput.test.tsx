/**
 * The image input in ra-core's form (ADR 0015 §6): what it shows, what it
 * gives the form, and what it refuses before anything is sent. The save
 * itself is tested with the write handlers
 * (`src/data-provider/write-handlers.test.tsx`) and the first form that has
 * the input (`authors/AuthorForm.test.tsx`).
 */
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  RecordContextProvider,
  ResourceContextProvider,
  required,
} from "ra-core"
import type { ReactNode } from "react"
import { useFormContext } from "react-hook-form"
import { describe, expect, it, vi } from "vitest"

import { noteStoredFile } from "@/data-provider/stored-files"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { ImageInput } from "./ImageInput"

const TEXTS = hu.app.form.image

/** The address of a saved image. */
const SAVED = "/storage/authors_images/0f1e.png"

/**
 * Mounts a form with one image input and a save button.
 *
 * @param record - the form's record; without an `id` it is a create page's.
 * @param refuse - whether the save is refused at the image.
 * @param input - the image input; without a rule by default.
 * @returns the form's `onSubmit` stub.
 */
function mountForm(
  record: { readonly id?: number; readonly image?: string | null },
  refuse = false,
  input: ReactNode = <ImageInput source="image" />
) {
  const onSubmit = vi.fn(async () =>
    refuse ? { image: "errors.image_not_allowed" } : undefined
  )
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value="authors">
        <RecordContextProvider value={record}>
          <Form record={record} onSubmit={onSubmit}>
            {input}
            <button type="submit">{hu.ra.action.save}</button>
          </Form>
        </RecordContextProvider>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/**
 * An invented PNG.
 *
 * @param name - the file's name.
 * @returns the file.
 */
const png = (name: string) => new File(["x"], name, { type: "image/png" })

/**
 * Chooses a file in the browser's dialog, whose filter an editor can switch
 * off.
 *
 * @param file - the file.
 */
const choose = (file: File) =>
  userEvent.upload(screen.getByLabelText("Kép", { selector: "input" }), file, {
    applyAccept: false,
  })

/** A button of the input. */
const button = (name: string) => screen.getByRole("button", { name })

/**
 * Saves the form.
 *
 * @param onSubmit - the form's stub.
 * @returns the saved image.
 */
async function saved(onSubmit: ReturnType<typeof mountForm>): Promise<unknown> {
  await userEvent.click(button(hu.ra.action.save))
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledOnce()
  })
  const [values] = onSubmit.mock.calls[0] as unknown as [{ image: unknown }]
  return values.image
}

describe("an image input", () => {
  it("shows the saved image and keeps its address", async () => {
    const onSubmit = mountForm({ id: 7, image: SAVED })
    expect(screen.getByRole("group", { name: "Kép" })).toBeInTheDocument()
    expect(screen.getByRole("img", { name: TEXTS.current })).toHaveAttribute(
      "src",
      SAVED
    )
    expect(button(TEXTS.replace)).toBeEnabled()
    await expect(saved(onSubmit)).resolves.toBe(SAVED)
  })

  it("clears the image, and keeps the focus in the field", async () => {
    const onSubmit = mountForm({ id: 7, image: SAVED })
    await userEvent.click(button(TEXTS.remove))
    expect(screen.queryByRole("img")).toBeNull()
    expect(button(TEXTS.choose)).toHaveFocus()
    expect(screen.queryByRole("button", { name: TEXTS.remove })).toBeNull()
    await expect(saved(onSubmit)).resolves.toBeNull()
  })

  it("shows each chosen file until another takes its place", async () => {
    vi.spyOn(URL, "createObjectURL").mockImplementation(
      (file) => `blob:${(file as File).name}`
    )
    const revoke = vi.spyOn(URL, "revokeObjectURL")
    const onSubmit = mountForm({ id: 7, image: null })
    const [first, second] = [png("elso.png"), png("masodik.png")]
    await choose(first)
    const chosen = screen.getByRole("img", { name: TEXTS.chosen })
    expect(chosen).toHaveAttribute("src", "blob:elso.png")
    expect(button(TEXTS.replace)).toHaveAccessibleDescription(
      "elso.png: a mentéssel töltődik fel."
    )
    expect(revoke).not.toHaveBeenCalled()
    await choose(second)
    expect(chosen).toHaveAttribute("src", "blob:masodik.png")
    expect(revoke.mock.calls).toEqual([["blob:elso.png"]])
    await expect(saved(onSubmit)).resolves.toBe(second)
  })

  it.each([
    ["the saved image", SAVED],
    ["no image", null],
  ])("goes back from a chosen file to %s", async (_what, image) => {
    const onSubmit = mountForm({ id: 7, image })
    await choose(png("rossz.png"))
    await userEvent.click(button(TEXTS.undo))
    expect(screen.queryByText(/rossz\.png/)).toBeNull()
    await expect(saved(onSubmit)).resolves.toBe(image)
  })

  it("takes the same file again after it was undone", async () => {
    const onSubmit = mountForm({ id: 7, image: null })
    const file = png("megis.png")
    await choose(file)
    await userEvent.click(button(TEXTS.undo))
    // Like a browser, user-event reports no change when the input still holds
    // the file.
    await choose(file)
    await expect(saved(onSubmit)).resolves.toBe(file)
  })

  it("refuses a file of another type, or too large a one, at once", async () => {
    const onSubmit = mountForm({ id: 7, image: SAVED })
    await choose(new File(["x"], "a.pdf"))
    expect(screen.getByRole("alert")).toHaveTextContent(
      hu.errors.image_not_allowed
    )
    const large = png("nagy.png")
    Object.defineProperty(large, "size", { value: 128 * 1024 * 1024 })
    await choose(large)
    expect(screen.getByRole("alert")).toHaveTextContent(
      "A fájl túl nagy: legfeljebb 128 MB lehet."
    )
    // The field keeps what it had.
    expect(screen.getByRole("img", { name: TEXTS.current })).toHaveAttribute(
      "src",
      SAVED
    )
    const good = png("jo.png")
    await choose(good)
    expect(screen.queryByRole("alert")).toBeNull()
    await expect(saved(onSubmit)).resolves.toBe(good)
  })

  it("drops the refusal of a file with the next save", async () => {
    const onSubmit = mountForm({ id: 7, image: SAVED })
    await choose(new File(["x"], "a.pdf"))
    expect(screen.getByRole("alert")).toBeInTheDocument()
    await expect(saved(onSubmit)).resolves.toBe(SAVED)
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it("shows the server's refusal until another file is chosen", async () => {
    const onSubmit = mountForm({ id: 7, image: null }, true)
    await choose(png("serult.png"))
    await saved(onSubmit)
    const message = await screen.findByText(hu.errors.image_not_allowed)
    expect(button(TEXTS.replace)).toHaveAccessibleDescription(
      new RegExp(hu.errors.image_not_allowed)
    )
    await choose(png("jo.png"))
    await waitFor(() => {
      expect(message).not.toBeInTheDocument()
    })
  })

  it.each([
    [7, "uj.png: már feltöltve és elmentve."],
    // Another record's: the form's file still waits for its save.
    [8, "uj.png: a mentéssel töltődik fel."],
  ])(
    "says whether a save stored the chosen file for this record (%s)",
    async (id, text) => {
      const onSubmit = mountForm({ id: 7, image: SAVED })
      const file = png("uj.png")
      await choose(file)
      // As `createWriteHandlers` notes an upload that went through before the
      // rest of its save was refused; the input reads it when the save ends.
      const address = "/storage/authors_images/2a3b.png"
      noteStoredFile(file, { path: "/authors", id, address })
      await saved(onSubmit)
      await waitFor(() => {
        expect(button(TEXTS.replace)).toHaveAccessibleDescription(text)
      })
    }
  )

  it("takes and drops a file for a new record too", async () => {
    const onSubmit = mountForm({})
    await choose(png("rossz.png"))
    await userEvent.click(button(TEXTS.undo))
    expect(screen.queryByRole("img")).toBeNull()
    await choose(new File(["x"], "a.pdf"))
    expect(screen.getByRole("alert")).toHaveTextContent(
      hu.errors.image_not_allowed
    )
    const file = png("jo.png")
    await choose(file)
    await expect(saved(onSubmit)).resolves.toBe(file)
  })
})

/** One validator for every render. */
const REQUIRED = required()

/**
 * A button that puts another image into the form, as the history does when it
 * loads a revision.
 *
 * @param props - `image`: the revision's image.
 */
function Load({ image }: { readonly image: string | null }) {
  const { setValue } = useFormContext()
  return (
    <button type="button" onClick={() => setValue("image", image)}>
      Betöltés
    </button>
  )
}

describe("a required image input", () => {
  it("has the marker and its help text, and refuses a save without an image", async () => {
    const onSubmit = mountForm(
      {},
      false,
      <ImageInput
        source="image"
        validate={REQUIRED}
        helperText="resources.posts.help.index_image"
      />
    )
    const help = hu.resources.posts.help.index_image
    expect(screen.getByRole("group", { name: "Kép" })).toHaveTextContent(
      /^Kép \*/
    )
    expect(button(TEXTS.choose)).toHaveAccessibleDescription(help)
    await userEvent.click(button(hu.ra.action.save))
    await waitFor(() => {
      expect(button(TEXTS.choose)).toHaveAccessibleDescription(
        `${help} ${hu.ra.validation.required}`
      )
    })
    expect(onSubmit).not.toHaveBeenCalled()

    const file = png("uj.png")
    await userEvent.upload(
      screen.getByLabelText(/^Kép/, { selector: "input" }),
      file
    )
    await expect(saved(onSubmit)).resolves.toBe(file)
  })

  it("is replaced and never removed", async () => {
    const onSubmit = mountForm(
      { id: 7, image: SAVED },
      false,
      <ImageInput source="image" validate={REQUIRED} />
    )
    expect(screen.queryByRole("button", { name: TEXTS.remove })).toBeNull()
    await userEvent.upload(
      screen.getByLabelText(/^Kép/, { selector: "input" }),
      png("rossz.png")
    )
    expect(screen.queryByRole("button", { name: TEXTS.remove })).toBeNull()
    await userEvent.click(button(TEXTS.undo))
    expect(screen.queryByRole("button", { name: TEXTS.undo })).toBeNull()
    await expect(saved(onSubmit)).resolves.toBe(SAVED)
  })

  it.each([null, "/storage/authors_images/2a3b.png"])(
    "goes back to the saved image after the history loaded %s",
    async (image) => {
      const onSubmit = mountForm(
        { id: 7, image: SAVED },
        false,
        <>
          <ImageInput source="image" validate={REQUIRED} />
          <Load image={image} />
        </>
      )
      await userEvent.click(button("Betöltés"))
      expect(screen.queryByRole("button", { name: TEXTS.remove })).toBeNull()
      await userEvent.click(button(TEXTS.undo))
      expect(screen.getByRole("img", { name: TEXTS.current })).toHaveAttribute(
        "src",
        SAVED
      )
      await expect(saved(onSubmit)).resolves.toBe(SAVED)
    }
  )
})
