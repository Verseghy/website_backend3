/**
 * The input of a file of the media library in ra-core's form (ADR 0015 §5):
 * what it shows for an image and for a PDF, what a pick and a removal give
 * the form, the picker's refusal, and the form of an account without
 * `manage media`, whose help text tells an empty field from one that holds
 * a file. The library and the access are stubbed; the first form
 * that has the input tests it with the server's answers
 * (`diaktoll/DiaktollIssueForm.test.tsx`).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  CoreAdminContext,
  Form,
  ResourceContextProvider,
  required,
  type AuthProvider,
  type DataProvider,
} from "ra-core"
import { describe, expect, it, vi } from "vitest"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { accessChecksAnswered } from "@/test/access-checks"

import {
  LibraryFileInput,
  type LibraryFileInputProps,
} from "./LibraryFileInput"

const TEXTS = hu.app.form.library_file

/**
 * The entry of the library at `id`.
 *
 * @param id - its path.
 * @param kind - what it is.
 * @returns the entry, as the media list answers it.
 */
function entry(
  id: string,
  kind: MediaEntryResponse["kind"] = "folder"
): MediaEntryResponse {
  const isFile = kind !== "folder"
  return {
    id,
    name: id.slice(id.lastIndexOf("/") + 1),
    kind,
    size: isFile ? 1024 : null,
    modified_at: "2026-12-18T08:00:00Z",
    src: isFile ? `/storage/${id}` : null,
    public_url: isFile ? `https://example.org/storage/${id}` : null,
  }
}

/** The one folder of the stubbed library. */
const UPLOADS = [
  entry("uploads/kep.jpg", "image"),
  entry("uploads/Szám 1.pdf", "pdf"),
  entry("uploads/titok.pdf", "pdf"),
]

/**
 * Mounts a form with one input and a save button.
 *
 * @param props - the input's props, beside `source` (`file`), its label and
 *   the two help texts that every field has.
 * @param options - `file`: the record's value; `mayPick`: whether the
 *   access lets the account list the library; `queryClient`: the client
 *   that ra-core caches the access answers in, for a test that waits for
 *   them (`accessChecksAnswered`).
 * @returns the form's `onSubmit` stub.
 */
function mountForm(
  props: Pick<
    LibraryFileInputProps,
    "kind" | "validate" | "refuse" | "noPickerEmptyHelperText"
  >,
  {
    file = null,
    mayPick = true,
    queryClient,
  }: { file?: string | null; mayPick?: boolean; queryClient?: QueryClient }
) {
  const onSubmit = vi.fn()
  const getList = async () => ({ data: UPLOADS, total: UPLOADS.length })
  const authProvider: AuthProvider = {
    login: async () => undefined,
    logout: async () => undefined,
    checkAuth: async () => undefined,
    checkError: async () => undefined,
    canAccess: async ({ resource }) => mayPick || resource !== "media",
  }
  const record = { id: 1, file }
  render(
    <CoreAdminContext
      dataProvider={{ getList } as unknown as DataProvider}
      authProvider={authProvider}
      i18nProvider={createI18nProvider({ reportMissingKeys: true })}
      queryClient={queryClient}
    >
      <ResourceContextProvider value="diaktoll_issues">
        <Form record={record} onSubmit={onSubmit}>
          <LibraryFileInput
            source="file"
            label="resources.diaktoll_issues.fields.pdf"
            helperText="resources.diaktoll_issues.help.pdf"
            noPickerHelperText="resources.diaktoll_issues.help.pdf_no_picker"
            {...props}
          />
          <button type="submit">{hu.ra.action.save}</button>
        </Form>
      </ResourceContextProvider>
    </CoreAdminContext>
  )
  return onSubmit
}

/** The field's group. */
const field = () => screen.getByRole("group", { name: /^PDF-fájl/ })

/**
 * Saves the form, and gives what it sent for the field.
 *
 * @param onSubmit - the form's stub.
 * @returns the field's value.
 */
async function saved(onSubmit: ReturnType<typeof mountForm>) {
  await userEvent.click(screen.getByRole("button", { name: hu.ra.action.save }))
  await waitFor(() => {
    expect(onSubmit).toHaveBeenCalled()
  })
  return (onSubmit.mock.calls.at(-1)?.[0] as { file: unknown }).file
}

describe("LibraryFileInput", () => {
  it("shows a PDF's path with a link that opens it from /storage in a tab of its own", async () => {
    mountForm({ kind: "pdf" }, { file: "uploads/diaktoll/2021 ősz.pdf" })
    const link = await within(field()).findByRole("link", { name: TEXTS.open })
    expect(link).toHaveAttribute(
      "href",
      "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf"
    )
    expect(link).toHaveAttribute("target", "_blank")
    expect(link).toHaveAttribute("rel", "noopener noreferrer")
    expect(
      within(field()).getByText("Fájl: uploads/diaktoll/2021 ősz.pdf")
    ).toBeInTheDocument()
    expect(within(field()).queryByRole("img")).toBeNull()
    expect(
      await within(field()).findByRole("button", { name: TEXTS.replace })
    ).toBeInTheDocument()
  })

  it("shows an image, with no link to open", async () => {
    mountForm({ kind: "image" }, { file: "uploads/kep.jpg" })
    expect(
      await within(field()).findByRole("img", { name: TEXTS.image })
    ).toHaveAttribute("src", "/storage/uploads/kep.jpg")
    expect(within(field()).queryByRole("link")).toBeNull()
  })

  it("loads nothing for a stored value that names no file of the library", async () => {
    mountForm({ kind: "pdf" }, { file: "../titok.pdf" })
    expect(
      await within(field()).findByText("Fájl: ../titok.pdf")
    ).toBeInTheDocument()
    expect(within(field()).queryByRole("link")).toBeNull()
  })

  it("gives the form the picked file's path, and offers only files of its kind", async () => {
    const onSubmit = mountForm({ kind: "pdf" }, {})
    await userEvent.click(
      await within(field()).findByRole("button", { name: TEXTS.choose })
    )
    const dialog = await screen.findByRole("dialog")
    await within(dialog).findByRole("button", { name: /^Szám 1\.pdf/ })
    expect(within(dialog).queryByRole("button", { name: /^kep/ })).toBeNull()
    await userEvent.click(
      within(dialog).getByRole("button", { name: /^Szám 1\.pdf/ })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(await saved(onSubmit)).toBe("uploads/Szám 1.pdf")
  })

  it("keeps the picker open with the refusal for a file it may not take", async () => {
    const onSubmit = mountForm(
      {
        kind: "pdf",
        refuse: (file) =>
          file.name === "titok.pdf" ? <span>{file.name}</span> : undefined,
      },
      {}
    )
    await userEvent.click(
      await within(field()).findByRole("button", { name: TEXTS.choose })
    )
    const dialog = await screen.findByRole("dialog")
    await userEvent.click(
      await within(dialog).findByRole("button", { name: /^titok\.pdf/ })
    )
    expect(within(dialog).getByRole("alert")).toHaveTextContent("titok.pdf")
    expect(screen.getByRole("dialog")).toBeInTheDocument()
    await userEvent.keyboard("{Escape}")
    expect(await saved(onSubmit)).toBeNull()
  })

  it("takes an optional file off, and moves the focus to the button", async () => {
    const onSubmit = mountForm({ kind: "image" }, { file: "uploads/kep.jpg" })
    await userEvent.click(
      await within(field()).findByRole("button", { name: TEXTS.remove })
    )
    expect(within(field()).queryByRole("img")).toBeNull()
    expect(
      within(field()).getByRole("button", { name: TEXTS.choose })
    ).toHaveFocus()
    expect(await saved(onSubmit)).toBeNull()
  })

  it("offers no removal of a required file, and marks it", async () => {
    mountForm(
      { kind: "pdf", validate: required() },
      { file: "uploads/Szám 1.pdf" }
    )
    expect(
      await within(field()).findByRole("button", { name: TEXTS.replace })
    ).toBeInTheDocument()
    expect(
      within(field()).queryByRole("button", { name: TEXTS.remove })
    ).toBeNull()
    expect(within(field()).getByText("*")).toBeInTheDocument()
  })

  it("offers no picker without manage media, says so, and keeps the stored file", async () => {
    const onSubmit = mountForm(
      { kind: "image" },
      { file: "uploads/kep.jpg", mayPick: false }
    )
    expect(
      await within(field()).findByText(
        hu.resources.diaktoll_issues.help.pdf_no_picker
      )
    ).toBeInTheDocument()
    expect(
      within(field()).queryByRole("button", { name: TEXTS.replace })
    ).toBeNull()
    // Taking a file off reads nothing of the library.
    expect(
      within(field()).getByRole("button", { name: TEXTS.remove })
    ).toBeInTheDocument()
    expect(await saved(onSubmit)).toBe("uploads/kep.jpg")
  })

  describe("the help text without manage media", () => {
    const { pdf_no_picker, pdf_no_picker_empty } =
      hu.resources.diaktoll_issues.help

    /**
     * Mounts a required PDF field for an account without `manage media`,
     * and waits until the access question is answered, so that a text
     * shown while it is open proves nothing.
     *
     * @param file - the record's value.
     * @param emptyText - whether the field has a text of its own for an
     *   empty field.
     */
    async function mountWithoutMedia(
      file: string | null,
      emptyText: boolean
    ): Promise<void> {
      const queryClient = new QueryClient()
      mountForm(
        {
          kind: "pdf",
          validate: required(),
          ...(emptyText
            ? {
                noPickerEmptyHelperText:
                  "resources.diaktoll_issues.help.pdf_no_picker_empty",
              }
            : {}),
        },
        { file, mayPick: false, queryClient }
      )
      await accessChecksAnswered(queryClient)
    }

    it("is the empty field's own for an empty field, as on a create page", async () => {
      await mountWithoutMedia(null, true)
      expect(within(field()).getByText(pdf_no_picker_empty)).toBeInTheDocument()
      expect(within(field()).queryByText(pdf_no_picker)).toBeNull()
      expect(
        within(field()).queryByRole("button", { name: TEXTS.choose })
      ).toBeNull()
    })

    it("is the no-picker text for a field that holds a file", async () => {
      await mountWithoutMedia("uploads/titok.pdf", true)
      expect(within(field()).getByText(pdf_no_picker)).toBeInTheDocument()
      expect(within(field()).queryByText(pdf_no_picker_empty)).toBeNull()
    })

    it("is the no-picker text for an empty field without a text of its own", async () => {
      await mountWithoutMedia(null, false)
      expect(within(field()).getByText(pdf_no_picker)).toBeInTheDocument()
    })
  })
})
