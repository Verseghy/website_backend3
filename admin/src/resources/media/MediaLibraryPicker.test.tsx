/**
 * The dialog that picks a file of the media library (parity FILE-02), over a
 * stubbed data provider. Every file is invented.
 */
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { CoreAdminContext, type DataProvider } from "ra-core"
import { useState } from "react"
import { expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"

import {
  MediaLibraryPicker,
  type MediaLibraryPickerProps,
} from "./MediaLibraryPicker"

/** The entry at `id`: a folder, or a file with its `kind`. */
function entry(
  id: string,
  kind: MediaEntryResponse["kind"] = "folder"
): MediaEntryResponse {
  const isFile = kind !== "folder"
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind,
    size: isFile ? 1536 : null,
    modified_at: "2026-10-24T12:05:00Z",
    src: isFile ? `/storage/${id}` : null,
    public_url: isFile ? `https://example.org/storage/${id}` : null,
  }
}

const IMAGE = entry("uploads/posts/kep.jpg", "image")
const JFIF = entry("uploads/posts/regi.jfif", "image")
const PDF = entry("uploads/posts/Meghivo.pdf", "pdf")

const FOLDERS: Record<string, MediaEntryResponse[]> = {
  uploads: [entry("uploads/docs"), entry("uploads/posts")],
  "uploads/docs": [],
  "uploads/posts": [IMAGE, JFIF, PDF],
}

/** Mounts the open picker, and returns its `onPick`. */
function mountPicker(
  props: Pick<MediaLibraryPickerProps, "kinds" | "initialFolder" | "refuse">
) {
  const onPick = vi.fn<MediaLibraryPickerProps["onPick"]>()
  const getList = async (
    _resource: string,
    { filter }: { filter: { path: string } }
  ) => {
    const data = FOLDERS[filter.path]
    if (data === undefined) {
      throw refusalError(404, {
        error: "not_found",
        description: "d",
        field: null,
        params: {},
      })
    }
    return { data, total: data.length }
  }
  function Harness() {
    const [open, setOpen] = useState(true)
    return (
      <MediaLibraryPicker
        {...props}
        open={open}
        onOpenChange={setOpen}
        onPick={onPick}
      />
    )
  }
  render(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
    >
      <Harness />
    </CoreAdminContext>
  )
  return onPick
}

it("browses the folders and picks a file of the wanted kinds", async () => {
  const onPick = mountPicker({ kinds: ["image"] })
  await userEvent.click(await screen.findByRole("button", { name: "docs" }))
  expect(await screen.findByText(hu.media.picker.empty)).toBeInTheDocument()
  await userEvent.click(
    screen.getByRole("button", { name: hu.media.picker.up })
  )
  // The top folder has no way up.
  const posts = await screen.findByRole("button", { name: "posts" })
  expect(screen.queryByRole("button", { name: hu.media.picker.up })).toBeNull()

  await userEvent.click(posts)
  const image = await screen.findByRole("button", { name: /^kep\.jpg/ })
  expect(screen.getByText("Mappa: uploads/posts")).toBeInTheDocument()
  expect(image).toHaveTextContent("1,5 kB")
  // ADR 0015 §3: root-relative, from the admin's own host.
  expect(image.querySelector("img")).toHaveAttribute("src", IMAGE.src)
  expect(screen.queryByRole("button", { name: /Meghivo/ })).toBeNull()

  await userEvent.click(image)
  expect(onPick).toHaveBeenCalledExactlyOnceWith(IMAGE)
  await waitFor(() => {
    expect(screen.queryByRole("dialog")).toBeNull()
  })
})

it("opens on the given folder", async () => {
  const onPick = mountPicker({ kinds: ["pdf"], initialFolder: "uploads/posts" })
  await userEvent.click(
    await screen.findByRole("button", { name: /^Meghivo\.pdf/ })
  )
  expect(onPick).toHaveBeenCalledExactlyOnceWith(PDF)
})

it("shows why the caller refuses a file, with what it offers instead", async () => {
  const link = vi.fn<() => void>()
  const onPick = mountPicker({
    kinds: ["image"],
    initialFolder: "uploads/posts",
    refuse: ({ name }) =>
      name.endsWith(".jfif") ? (
        <button type="button" onClick={link}>
          Beszúrás linkként
        </button>
      ) : undefined,
  })
  const choose = async (name: RegExp | string) =>
    userEvent.click(await screen.findByRole("button", { name }))
  await choose(/^regi\.jfif/)
  expect(screen.getByRole("alert")).toBeVisible()
  await choose("Beszúrás linkként")
  expect(link).toHaveBeenCalledOnce()
  expect(onPick).not.toHaveBeenCalled()

  // Another folder leaves the reason behind.
  await choose(hu.media.picker.up)
  expect(screen.queryByRole("alert")).toBeNull()
  await choose("posts")
  await choose(/^kep\.jpg/)
  expect(onPick).toHaveBeenCalledExactlyOnceWith(IMAGE)
})

it("says why a folder cannot be read, and leads back", async () => {
  vi.spyOn(console, "error").mockImplementation(() => {})
  mountPicker({ kinds: ["pdf"], initialFolder: "uploads/nincs" })
  expect(await screen.findByRole("alert")).toHaveTextContent(
    hu.errors.not_found
  )
  await userEvent.click(
    screen.getByRole("button", { name: hu.media.picker.up })
  )
  expect(await screen.findByRole("button", { name: "posts" })).toBeVisible()
  expect(screen.queryByRole("alert")).toBeNull()
})
