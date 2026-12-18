/**
 * The image list in ra-core's form (parity POS-F02; ADR 0015 §6): what it
 * shows, what it gives the form, and what it refuses before anything is sent.
 * The save itself is tested with the write handlers
 * (`src/data-provider/write-handlers.test.tsx`) and the post form
 * (`posts/PostForm.test.tsx`).
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  RecordContextProvider,
  ResourceContextProvider,
} from "ra-core"
import { useFormContext } from "react-hook-form"
import { describe, expect, it, vi } from "vitest"

import { noteStoredFile } from "@/data-provider/stored-files"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { GalleryInput } from "./GalleryInput"

const TEXTS = hu.app.form.gallery

/** A gallery with a file that is no image, as a few old posts have. */
const SAVED = [
  "/storage/posts_images/b.JPG",
  "/storage/posts_images/r%C3%A9gi.pdf",
  "/storage/posts_images/a.png",
]

/** The form's values, as a save gets them. */
interface Values {
  readonly images: readonly unknown[]
}

/**
 * A button that puts another list into the form, as the history does when it
 * loads a revision.
 */
function Load() {
  const { setValue } = useFormContext()
  return (
    <button type="button" onClick={() => setValue("images", [SAVED[2]])}>
      Betöltés
    </button>
  )
}

/**
 * Mounts a form with the list and a save button.
 *
 * @param images - the saved list.
 * @param refuse - the errors of each save, if any.
 * @returns the form's `onSubmit` stub.
 */
function mountForm(
  images: readonly string[],
  refuse: (values: Values) => object | undefined = () => undefined
) {
  const onSubmit = vi.fn(async (values: Values) => refuse(values))
  const record = { id: 7, images }
  render(
    <CoreAdminContext
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value="posts">
        <RecordContextProvider value={record}>
          <Form
            record={record}
            onSubmit={(values: Record<string, unknown>) =>
              onSubmit(values as unknown as Values)
            }
          >
            <GalleryInput
              source="images"
              helperText="resources.posts.help.images"
            />
            <Load />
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
 * Chooses files in the browser's dialog, whose filter an editor can switch
 * off.
 *
 * @param files - the files.
 */
const choose = (...files: File[]) =>
  userEvent.upload(
    screen.getByLabelText("Galéria", { selector: "input" }),
    files,
    { applyAccept: false }
  )

/** A button of the form. */
const button = (name: string) => screen.getByRole("button", { name })

/** The entries of the list. */
const entries = () =>
  within(screen.getByRole("list", { name: "Galéria" })).getAllByRole("listitem")

/**
 * Saves the form.
 *
 * @param onSubmit - the form's stub.
 * @param times - how many saves there are then.
 * @returns the saved list.
 */
async function saved(
  onSubmit: ReturnType<typeof mountForm>,
  times = 1
): Promise<readonly unknown[] | undefined> {
  await userEvent.click(button(hu.ra.action.save))
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalledTimes(times)
  })
  return onSubmit.mock.lastCall?.[0].images
}

describe("a gallery input", () => {
  it("shows the images in their order, and another file as a link", async () => {
    const onSubmit = mountForm(SAVED)
    expect(screen.getByRole("group", { name: "Galéria" })).toBeInTheDocument()
    expect(button(TEXTS.add)).toHaveAccessibleDescription(
      hu.resources.posts.help.images
    )
    const [first, second, third] = entries()
    expect(within(first!).getByRole("img", { name: "1. kép" })).toHaveAttribute(
      "src",
      SAVED[0]
    )
    const link = within(second!).getByRole("link", { name: "régi.pdf" })
    expect(link).toHaveAttribute("href", SAVED[1])
    expect(link).toHaveAttribute("target", "_blank")
    expect(within(second!).queryByRole("img")).toBeNull()
    expect(within(third!).getByRole("img", { name: "3. kép" })).toHaveAttribute(
      "src",
      SAVED[2]
    )
    await expect(saved(onSubmit)).resolves.toEqual(SAVED)
  })

  it("takes one entry out, and keeps the focus in the field", async () => {
    const onSubmit = mountForm(SAVED)
    const last = screen.getByRole("img", { name: "3. kép" })
    await userEvent.click(button("Eltávolítás: régi.pdf"))
    expect(button(TEXTS.add)).toHaveFocus()
    // The same element, so the browser does not load it again.
    expect(screen.getByRole("img", { name: "2. kép" })).toBe(last)
    await userEvent.click(button("Eltávolítás: 1. kép"))
    await expect(saved(onSubmit)).resolves.toEqual([SAVED[2]])
  })

  it("has no list without images, and adds the chosen files to the end", async () => {
    const onSubmit = mountForm([])
    expect(screen.queryByRole("list")).toBeNull()
    const [b, a, c] = ["b.png", "a.png", "c.png"].map(png)
    await choose(b!, a!)
    expect(entries().map((entry) => entry.textContent)).toEqual([
      "b.png: a mentéssel töltődik fel.",
      "a.png: a mentéssel töltődik fel.",
    ])
    await choose(c!)
    await userEvent.click(button("Eltávolítás: 2. kép"))
    const images = await saved(onSubmit)
    // The files themselves: the write handlers know them again by identity.
    expect(images?.[0]).toBe(b)
    expect(images?.[1]).toBe(c)
    expect(images).toHaveLength(2)
  })

  it("adds the images among the chosen files, and says why it left out the others", async () => {
    const onSubmit = mountForm([])
    const large = png("nagy.png")
    Object.defineProperty(large, "size", { value: 128 * 1024 * 1024 })
    const good = png("jo.png")
    await choose(new File(["x"], "terv.pdf"), good, large)
    const problems = () =>
      within(screen.getByRole("alert"))
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    expect(problems()).toEqual([
      `terv.pdf: ${hu.errors.image_not_allowed}`,
      "nagy.png: A fájl túl nagy: legfeljebb 128 MB lehet.",
    ])
    await choose(new File(["x"], "a.svg"))
    expect(problems()).toEqual([`a.svg: ${hu.errors.image_not_allowed}`])
    await expect(saved(onSubmit)).resolves.toEqual([good])
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it.each([
    ["the next choice", () => choose(png("jo.png"))],
    ["a removal", () => userEvent.click(button("Eltávolítás: 1. kép"))],
    ["a loaded revision", () => userEvent.click(button("Betöltés"))],
  ])("drops the message about a left out file with %s", async (_what, act) => {
    mountForm(SAVED)
    await choose(new File(["x"], "terv.pdf"))
    expect(screen.getByRole("alert")).toBeInTheDocument()
    await act()
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it("shows the server's refusals at their files until those are out, and saves again", async () => {
    // As `createWriteHandlers` rejects: the messages by place.
    const onSubmit = mountForm([SAVED[0]!], ({ images }) => {
      const bad = [...images.entries()].filter(
        ([, item]) => item instanceof File && item.name.startsWith("rossz")
      )
      return bad.length === 0
        ? undefined
        : {
            images: Object.fromEntries(
              bad.map(([index]) => [index, "errors.image_not_allowed"])
            ),
          }
    })
    const good = png("jo.png")
    await choose(png("rossz1.png"), good, png("rossz2.png"))
    await saved(onSubmit)
    const refused = () =>
      entries().map((entry) => within(entry).queryByRole("alert")?.textContent)
    const message = hu.errors.image_not_allowed
    await waitFor(() => {
      expect(refused()).toEqual([undefined, message, undefined, message])
    })
    // The other refusal stays at its file, which has another place now.
    await userEvent.click(button("Eltávolítás: 2. kép"))
    expect(refused()).toEqual([undefined, undefined, message])
    await userEvent.click(button("Eltávolítás: 3. kép"))
    expect(refused()).toEqual([undefined, undefined])
    await expect(saved(onSubmit, 2)).resolves.toEqual([SAVED[0], good])
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it("says which files a partly refused save uploaded already", async () => {
    const [good, bad, elsewhere] = ["jo.png", "rossz.png", "mas.png"].map(png)
    // As `createWriteHandlers` does: it uploads the good file, notes it, goes
    // on after the refused one, and rejects with that one at its place. The
    // third is noted for another record, which says nothing about this one.
    const onSubmit = mountForm([], () => {
      const address = "/storage/posts_images/2a3b.png"
      noteStoredFile(good!, { path: "/posts", id: 7, address })
      noteStoredFile(elsewhere!, { path: "/posts", id: 8, address })
      return { images: { 1: "errors.image_not_allowed" } }
    })
    await choose(good!, bad!, elsewhere!)
    await saved(onSubmit)
    await waitFor(() => {
      expect(entries().map((entry) => entry.textContent)).toEqual([
        "jo.png: már feltöltve és elmentve.",
        `rossz.png${hu.errors.image_not_allowed}`,
        "mas.png: a mentéssel töltődik fel.",
      ])
    })
  })

  it("shows a refusal of the whole list under the field", async () => {
    const onSubmit = mountForm(SAVED, () => ({
      images: "errors.field_unknown_image",
    }))
    await saved(onSubmit)
    await waitFor(() => {
      expect(button(TEXTS.add)).toHaveAccessibleDescription(
        `${hu.resources.posts.help.images} ${hu.errors.field_unknown_image}`
      )
    })
  })
})
