/**
 * The image of the media library in a record's form
 * (`./LibraryImageInput.tsx`): the address of a stored path on the admin's
 * own host, and the input in an ra-core form over a stubbed data provider,
 * for an account with and without `manage media`. The picker itself is
 * tested in `media/MediaLibraryPicker.test.tsx`, and the input in a whole
 * form with the banners (`banners/BannerForm.test.tsx`). Every file is
 * invented.
 */
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  type AuthProvider,
  type DataProvider,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import { LibraryImageInput, libraryFileSrc } from "./LibraryImageInput"

describe("libraryFileSrc", () => {
  it("puts /storage/ before the path, each segment percent-encoded", () => {
    expect(libraryFileSrc("uploads/a.png")).toBe("/storage/uploads/a.png")
    expect(libraryFileSrc("uploads/partnerek/régi logó.png")).toBe(
      "/storage/uploads/partnerek/r%C3%A9gi%20log%C3%B3.png"
    )
    expect(libraryFileSrc("uploads/a#b?c%.png")).toBe(
      "/storage/uploads/a%23b%3Fc%25.png"
    )
  })

  it.each([
    ["the folder alone", "uploads"],
    ["another folder", "images/a.png"],
    ["an absolute path", "/uploads/a.png"],
    ["an empty segment", "uploads//a.png"],
    ["a trailing slash", "uploads/a/"],
    ["a parent segment", "uploads/../a.png"],
    ["a hidden file", "uploads/.a.png"],
    ["an address", "https://example.org/uploads/a.png"],
    ["nothing", ""],
  ])("gives no address for %s", (_what, path) => {
    expect(libraryFileSrc(path)).toBeUndefined()
  })
})

/** An invented image of the library's top folder. */
const IMAGE: MediaEntryResponse = {
  id: "uploads/logo.png",
  name: "logo.png",
  kind: "image",
  size: 1024,
  modified_at: "2026-12-18T07:00:00Z",
  src: "/storage/uploads/logo.png",
  public_url: "https://example.org/storage/uploads/logo.png",
}

/**
 * Mounts the input in a form of the `banners` resource.
 *
 * @param mayPick - whether the account may list the media library.
 * @param image - the form's stored value.
 * @returns the function that `Form` saves with, and the access stub.
 */
function mount(mayPick: boolean, image: string | null) {
  const onSubmit = vi.fn<(values: Record<string, unknown>) => void>()
  const getList = async () => ({ data: [IMAGE], total: 1 })
  const canAccess = vi.fn<NonNullable<AuthProvider["canAccess"]>>(
    async ({ resource }) => resource !== "media" || mayPick
  )
  const authProvider: AuthProvider = {
    login: async () => undefined,
    logout: async () => undefined,
    checkAuth: async () => undefined,
    checkError: async () => undefined,
    canAccess,
  }
  render(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
      authProvider={authProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ResourceContextProvider value="banners">
        <Form record={{ id: 1, image }} onSubmit={onSubmit}>
          <LibraryImageInput
            source="image"
            helperText="resources.banners.help.image"
            noPickerHelperText="resources.banners.help.image_no_picker"
            noPickerEmptyHelperText="resources.banners.help.image_no_picker_empty"
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return { onSubmit, canAccess }
}

describe("LibraryImageInput", () => {
  it("shows the stored image from the admin's host and puts the picked image's path into the form", async () => {
    const { onSubmit } = mount(true, "uploads/régi.png")
    const { library_image } = hu.app.form
    expect(
      await screen.findByRole("img", { name: library_image.current })
    ).toHaveAttribute("src", "/storage/uploads/r%C3%A9gi.png")
    expect(screen.getByText("Fájl: uploads/régi.png")).toBeInTheDocument()
    // The button and its help show once the access answer is in.
    const replace = await screen.findByRole("button", {
      name: library_image.replace,
    })
    expect(
      screen.getByText(hu.resources.banners.help.image)
    ).toBeInTheDocument()

    await userEvent.click(replace)
    const dialog = await screen.findByRole("dialog")
    await userEvent.click(
      await within(dialog).findByRole("button", { name: /^logo\.png/ })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    // The path, never the address: the server stores the library's path.
    expect(screen.getByText("Fájl: uploads/logo.png")).toBeInTheDocument()
    expect(
      screen.getByRole("img", { name: library_image.current })
    ).toHaveAttribute("src", "/storage/uploads/logo.png")
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.save })
    )
    await waitFor(() => {
      expect(onSubmit).toHaveBeenCalledOnce()
    })
    expect(onSubmit.mock.calls[0][0]).toMatchObject({
      image: "uploads/logo.png",
    })
  })

  it("offers the choice of an image when the form holds none", async () => {
    mount(true, null)
    expect(
      await screen.findByRole("button", {
        name: hu.app.form.library_image.choose,
      })
    ).toBeInTheDocument()
    expect(screen.queryByRole("img")).toBeNull()
  })

  it("shows no preview of a value that names no file of the library", async () => {
    mount(true, "../titok.png")
    expect(await screen.findByText("Fájl: ../titok.png")).toBeInTheDocument()
    expect(screen.queryByRole("img")).toBeNull()
  })

  it("shows the image without a button to an account that may not read the library, and says so", async () => {
    const { canAccess } = mount(false, "uploads/régi.png")
    // Asked and answered: the absent button is the answer's, not a wait.
    await waitFor(() => {
      expect(canAccess).toHaveBeenCalledWith(
        expect.objectContaining({ resource: "media", action: "list" })
      )
    })
    await Promise.all(canAccess.mock.results.map(({ value }) => value))
    expect(
      await screen.findByText(hu.resources.banners.help.image_no_picker)
    ).toBeInTheDocument()
    expect(
      screen.queryByText(hu.resources.banners.help.image_no_picker_empty)
    ).toBeNull()
    expect(
      screen.getByRole("img", { name: hu.app.form.library_image.current })
    ).toBeInTheDocument()
    expect(
      screen.queryByRole("button", { name: hu.app.form.library_image.replace })
    ).toBeNull()
  })

  it("tells an account that may not read the library that it cannot choose an image when the form holds none", async () => {
    const { canAccess } = mount(false, null)
    await waitFor(() => {
      expect(canAccess).toHaveBeenCalledWith(
        expect.objectContaining({ resource: "media", action: "list" })
      )
    })
    await Promise.all(canAccess.mock.results.map(({ value }) => value))
    expect(
      await screen.findByText(hu.resources.banners.help.image_no_picker_empty)
    ).toBeInTheDocument()
    expect(
      screen.queryByText(hu.resources.banners.help.image_no_picker)
    ).toBeNull()
    expect(screen.queryByRole("img")).toBeNull()
    expect(screen.queryByRole("button", { name: /médiatárból/ })).toBeNull()
  })
})
