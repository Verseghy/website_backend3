/**
 * The dialog of the toolbar's image button (editor.md §5.4): the upload tab
 * with its checks, the tab of the media library, and the upload tab of a
 * record that was never saved.
 */
import { screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext, type DataProvider } from "ra-core"
import { expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { renderHungarian } from "@/test/render"

import { ImageDialog, type ImageDialogProps } from "./ImageDialog"

const T = hu.editor.image

const ENTRY: MediaEntryResponse = {
  id: "uploads/kep.jpg",
  name: "kep.jpg",
  kind: "image",
  size: 2048,
  modified_at: "2026-10-24T12:05:00Z",
  src: "/storage/uploads/kep.jpg",
  public_url: "https://example.org/storage/uploads/kep.jpg",
}

const png = new File(
  [new Uint8Array([0x89, 0x50, 0x4e, 0x47, 13, 10, 26, 10])],
  "a.png",
  {
    type: "image/png",
  }
)

/** Mounts the open dialog and returns its stubs. */
function mount(props: Pick<ImageDialogProps, "onUpload">) {
  const onPick = vi.fn()
  const onOpenChange = vi.fn()
  const getList = async () => ({ data: [ENTRY], total: 1 })
  renderHungarian(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <ImageDialog
        {...props}
        open
        onOpenChange={onOpenChange}
        onPick={onPick}
        refuse={() => undefined}
      />
    </CoreAdminContext>
  )
  return { onPick, onOpenChange }
}

/** Chooses a file, past the `accept` that only the file dialog applies. */
const choose = (file: File) =>
  userEvent
    .setup({ applyAccept: false })
    .upload(screen.getByLabelText(T.choose_file, { selector: "input" }), file)

it("opens on the upload, and hands over a file that passed the checks", async () => {
  const onUpload = vi.fn()
  mount({ onUpload })
  expect(await screen.findByRole("dialog")).toHaveAccessibleName(T.dialog_title)
  expect(screen.getByRole("dialog")).toHaveAccessibleDescription(T.upload_hint)
  expect(screen.getByRole("tab", { name: T.tab_upload })).toHaveAttribute(
    "aria-selected",
    "true"
  )
  await choose(png)
  await vi.waitFor(() => expect(onUpload).toHaveBeenCalledExactlyOnceWith(png))
  expect(screen.queryByRole("alert")).toBeNull()
})

it("says why a file is refused, stays open and forgets it with the next file", async () => {
  const onUpload = vi.fn()
  const { onOpenChange } = mount({ onUpload })
  await screen.findByRole("dialog")
  for (const refused of [
    new File(["<svg/>"], "rajz.svg", { type: "image/svg+xml" }),
    new File(["<!doctype html>"], "oldal.png", { type: "image/png" }),
  ]) {
    await choose(refused)
    expect(await screen.findByRole("alert")).toHaveTextContent(
      hu.errors.image_not_allowed
    )
  }
  expect(onUpload).not.toHaveBeenCalled()
  expect(onOpenChange).not.toHaveBeenCalled()

  await choose(png)
  await vi.waitFor(() => expect(onUpload).toHaveBeenCalledOnce())
  expect(screen.queryByRole("alert")).toBeNull()
})

it("says so when the browser cannot read the file", async () => {
  const onUpload = vi.fn()
  mount({ onUpload })
  await screen.findByRole("dialog")
  const gone = new File(["x"], "a.png", { type: "image/png" })
  vi.spyOn(gone, "slice").mockImplementation(() => {
    throw new DOMException("gone", "NotReadableError")
  })
  await choose(gone)
  expect(await screen.findByRole("alert")).toHaveTextContent(T.upload_failed)
  expect(onUpload).not.toHaveBeenCalled()
})

it("picks a file of the media library on the other tab", async () => {
  const { onPick } = mount({ onUpload: vi.fn() })
  await userEvent.click(await screen.findByRole("tab", { name: T.tab_library }))
  await userEvent.click(
    await screen.findByRole("button", { name: /^kep\.jpg/ })
  )
  expect(onPick).toHaveBeenCalledExactlyOnceWith(ENTRY)
})

it("opens on the library before the first save, and says when an upload can be made", async () => {
  mount({ onUpload: undefined })
  expect(
    await screen.findByRole("button", { name: /^kep\.jpg/ })
  ).toBeInTheDocument()
  await userEvent.click(screen.getByRole("tab", { name: T.tab_upload }))
  expect(await screen.findByText(T.after_first_save)).toBeVisible()
  expect(screen.queryByLabelText(T.choose_file)).toBeNull()
  expect(T.after_first_save).toBe(
    "Képfeltöltés az első mentés után lehetséges."
  )
})
