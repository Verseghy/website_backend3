/**
 * The Diáktoll issue forms (parity NEW-04; SHR-07, SHR-09, SHR-18; ADR 0019
 * §5) in the whole admin over one `fetch` stub: the required fields, the
 * PDF and the cover picked from the media library (`LibraryFileInput`),
 * the picker's refusal of a PDF outside `uploads/diaktoll`, what each save
 * sends, the server's refusals at their inputs, the form without
 * `manage media`, and a revert that keeps the publishing switch (ADR 0092).
 * What every resource form shares is tested with the labels
 * (`labels/LabelForm.test.tsx`). The rules are the server's
 * (`tests/requests/admin_diaktoll_issues_write.rs`,
 * and `e2e/diaktoll.spec.ts` against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { accessChecksAnswered } from "@/test/access-checks"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

/** An invented issue with a cover, hidden. */
const ISSUE: DiaktollIssueResponse = {
  id: 7,
  title: "2021 ősz",
  date: "2021-11-15",
  pdf: "uploads/diaktoll/2021 ősz.pdf",
  pdf_src: "/storage/uploads/diaktoll/2021%20%C5%91sz.pdf",
  cover_image: "uploads/diaktoll/borito.jpg",
  cover_image_src: "/storage/uploads/diaktoll/borito.jpg",
  published: false,
  version: "2026-12-18T08:00:00.000001Z",
}

/** An invented account with `edit diaktoll` and `manage media`. */
const ME: MeResponse = {
  pid: "7b9d1f3a-5c7e-4a9b-8d2f-4e6a8c0b2d4f",
  name: "Próba Szerkesztő",
  email: "diaktoll@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit diaktoll", "manage media"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    diaktoll_issues: [
      "list",
      "show",
      "create",
      "edit",
      "delete",
      "restore",
      "history",
    ],
    media: ["list", "create"],
  },
}

/** The same account without `manage media`: it reads no library. */
const WITHOUT_MEDIA: MeResponse = {
  ...ME,
  permissions: ["edit diaktoll"],
  access: { diaktoll_issues: ME.access.diaktoll_issues ?? [] },
}

/**
 * The entry of the library at `id`: a folder, or a file of `kind`.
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
    size: isFile ? 2048 : null,
    modified_at: "2026-12-18T08:00:00Z",
    src: isFile ? `/storage/${id}` : null,
    public_url: isFile ? `https://example.org/storage/${id}` : null,
  }
}

/** The invented folders of the library that the picker reads. */
const FOLDERS: Readonly<Record<string, readonly MediaEntryResponse[]>> = {
  uploads: [
    entry("uploads/diaktoll"),
    entry("uploads/Meghivo.pdf", "pdf"),
    entry("uploads/kep.jpg", "image"),
  ],
  "uploads/diaktoll": [
    entry("uploads/diaktoll/regi"),
    entry("uploads/diaktoll/2022tavasz.pdf", "pdf"),
    entry("uploads/diaktoll/borito.jpg", "image"),
  ],
  "uploads/diaktoll/regi": [entry("uploads/diaktoll/regi/2019.pdf", "pdf")],
}

/** The two revisions of issue 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-18T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  revert_of: null,
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of issue 7's first revision: it was published, without a
 * cover, under another title.
 */
const FIRST_REVISION: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "title", value: "Ősz", purged_ids: [] },
    { name: "date", value: "2021-11-14", purged_ids: [] },
    { name: "pdf", value: "uploads/diaktoll/osz.pdf", purged_ids: [] },
    { name: "cover_image", value: null, purged_ids: [] },
    { name: "published", value: true, purged_ids: [] },
  ],
}

/** The fields of issue 7's second revision: {@link ISSUE}. */
const SECOND_REVISION: RevisionFieldsResponse = {
  revision_no: 2,
  fields: [
    { name: "title", value: ISSUE.title, purged_ids: [] },
    { name: "date", value: ISSUE.date, purged_ids: [] },
    { name: "pdf", value: ISSUE.pdf, purged_ids: [] },
    { name: "cover_image", value: ISSUE.cover_image, purged_ids: [] },
    { name: "published", value: ISSUE.published, purged_ids: [] },
  ],
}

const { save_and_back, save_and_edit, library_file } = hu.app.form
const { fields, help, state } = hu.resources.diaktoll_issues

/**
 * Mounts the admin at `entry` over a stub that answers {@link ISSUE} to
 * every read and save of an issue, and {@link FOLDERS} to the library.
 *
 * @param path - the initial path.
 * @param options - `me`: the signed-in account; `refuse`: the answer to the
 *   first save, if it is refused.
 * @returns the memory router, the query client and the saves received so
 *   far, each as its method and path and its body, parsed.
 */
function mount(
  path: string,
  { me = ME, refuse }: { me?: MeResponse; refuse?: () => Response } = {}
) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const route = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      saves.push([`${method} ${route}`, JSON.parse(String(init?.body))])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(ISSUE, { status: method === "POST" ? 201 : 200 })
    }
    switch (route) {
      case "/auth/me":
        return Response.json(me)
      case "/diaktoll-issues/7":
        return Response.json(ISSUE)
      case "/diaktoll-issues":
        return Response.json({ data: [ISSUE], total: 1 })
      case "/diaktoll-issues/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/diaktoll-issues/7/revisions/1":
        return Response.json(FIRST_REVISION)
      case "/diaktoll-issues/7/revisions/2":
        return Response.json(SECOND_REVISION)
      case "/diaktoll-issues/7/activity":
        return Response.json({ data: [], total: 0 })
      case "/media": {
        const data = FOLDERS[url.searchParams.get("path") ?? ""]
        if (data !== undefined) {
          return Response.json({ data, total: data.length })
        }
        break
      }
    }
    throw new Error(`unexpected request: ${method} ${route}${url.search}`)
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const queryClient = new QueryClient()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [path] }
  )
  render(<RouterProvider router={router} />)
  return { router, queryClient, saves }
}

/** The title input, once the form is on screen. */
const titleInput = () => screen.findByRole("textbox", { name: /^Cím/ })

/** The day input. */
const dateInput = () => screen.getByRole("textbox", { name: /^Dátum/ })

/**
 * The group of a file field, by its label.
 *
 * @param label - the field's label, without the marker.
 * @returns the group.
 */
const fileField = (label: string) =>
  screen.findByRole("group", { name: new RegExp(`^${label}`) })

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/**
 * Picks a file of the library in the open picker.
 *
 * @param path - the folders to open, from the one it shows, and then the
 *   file's name.
 */
async function pick(...path: readonly string[]): Promise<void> {
  const dialog = await screen.findByRole("dialog")
  for (const name of path) {
    await userEvent.click(
      await within(dialog).findByRole("button", {
        name: new RegExp(`^${name.replace(".", "\\.")}`),
      })
    )
  }
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("creating an issue", () => {
  it("marks the title, the day and the PDF as required, and refuses an empty form without a request", async () => {
    const { saves } = mount("/admin/diaktoll_issues/create")
    expect(
      await screen.findByRole("heading", {
        name: "Diáktoll-szám létrehozása",
      })
    ).toBeInTheDocument()
    expect(await titleInput()).toBeRequired()
    expect(dateInput()).toBeRequired()
    expect(dateInput()).toHaveAccessibleDescription(help.date)
    const pdf = await fileField(fields.pdf)
    // The button takes no aria-required, so the help text says it.
    expect(await within(pdf).findByText(help.pdf)).toBeInTheDocument()
    expect(within(pdf).getByText("*")).toBeInTheDocument()
    const cover = await fileField(fields.cover_image)
    expect(within(cover).queryByText("*")).toBeNull()
    expect(
      screen.getByRole("switch", { name: state.published })
    ).not.toBeChecked()
    await click(save_and_back)
    await waitFor(() => {
      expect(
        screen.getAllByText(hu.ra.validation.required).length
      ).toBeGreaterThanOrEqual(3)
    })
    expect(saves).toEqual([])
  })

  it("picks the PDF from uploads/diaktoll and a cover, and saves the new issue hidden", async () => {
    const { router, saves } = mount("/admin/diaktoll_issues/create")
    await userEvent.type(await titleInput(), " 2022 tavasz ")
    await userEvent.type(dateInput(), "2022. 4. 1.")
    const pdf = await fileField(fields.pdf)
    await userEvent.click(
      await within(pdf).findByRole("button", { name: library_file.choose })
    )
    // The picker opens on the issues' folder, and offers its PDFs only.
    expect(
      await screen.findByText("Mappa: uploads/diaktoll")
    ).toBeInTheDocument()
    expect(
      within(screen.getByRole("dialog")).queryByRole("button", {
        name: /^borito/,
      })
    ).toBeNull()
    await pick("regi", "2019.pdf")
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    expect(
      within(pdf).getByText("Fájl: uploads/diaktoll/regi/2019.pdf")
    ).toBeInTheDocument()
    expect(
      within(pdf).getByRole("link", { name: library_file.open })
    ).toHaveAttribute("href", "/storage/uploads/diaktoll/regi/2019.pdf")

    const cover = await fileField(fields.cover_image)
    await userEvent.click(
      within(cover).getByRole("button", { name: library_file.choose })
    )
    await pick("borito.jpg")
    expect(
      await within(cover).findByRole("img", { name: library_file.image })
    ).toHaveAttribute("src", "/storage/uploads/diaktoll/borito.jpg")

    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/diaktoll_issues")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      [
        "POST /diaktoll-issues",
        {
          title: " 2022 tavasz ",
          date: "2022-04-01",
          pdf: "uploads/diaktoll/regi/2019.pdf",
          cover_image: "uploads/diaktoll/borito.jpg",
          published: false,
        },
      ],
    ])
  })

  it("refuses a PDF outside uploads/diaktoll in the picker, which stays open", async () => {
    const { saves } = mount("/admin/diaktoll_issues/create")
    const pdf = await fileField(fields.pdf)
    await userEvent.click(
      await within(pdf).findByRole("button", { name: library_file.choose })
    )
    await click(hu.media.picker.up)
    await pick("Meghivo.pdf")
    const dialog = screen.getByRole("dialog")
    expect(within(dialog).getByRole("alert")).toHaveTextContent(
      "Ide csak a médiatár „uploads/diaktoll” mappájából vagy annak almappáiból választhatsz fájlt."
    )
    expect(within(pdf).queryByText(/^Fájl:/)).toBeNull()
    expect(saves).toEqual([])
  })

  it("tells an account without manage media that it cannot add an issue, and offers no picker", async () => {
    const { queryClient, saves } = mount("/admin/diaktoll_issues/create", {
      me: WITHOUT_MEDIA,
    })
    await titleInput()
    await accessChecksAnswered(queryClient)
    const pdf = await fileField(fields.pdf)
    // The create page holds no PDF, so there is no other one to keep.
    expect(within(pdf).getByText(help.pdf_no_picker_empty)).toBeInTheDocument()
    expect(within(pdf).queryByText(help.pdf_no_picker)).toBeNull()
    const cover = await fileField(fields.cover_image)
    expect(
      within(cover).getByText(help.cover_image_no_picker)
    ).toBeInTheDocument()
    expect(
      screen.queryByRole("button", { name: library_file.choose })
    ).toBeNull()
    await click(save_and_back)
    await waitFor(() => {
      expect(
        screen.getAllByText(hu.ra.validation.required).length
      ).toBeGreaterThanOrEqual(3)
    })
    expect(saves).toEqual([])
  })
})

describe("editing an issue", () => {
  it("shows the stored fields, takes the cover off, and saves with the version", async () => {
    const { saves } = mount("/admin/diaktoll_issues/7")
    expect(await titleInput()).toHaveValue(ISSUE.title)
    expect(dateInput()).toHaveValue("2021. 11. 15.")
    const pdf = await fileField(fields.pdf)
    expect(within(pdf).getByText(`Fájl: ${ISSUE.pdf}`)).toBeInTheDocument()
    // A required file has no removal.
    expect(
      within(pdf).queryByRole("button", { name: library_file.remove })
    ).toBeNull()
    expect(
      within(pdf).getByRole("link", { name: library_file.open })
    ).toHaveAttribute("href", ISSUE.pdf_src)
    const cover = await fileField(fields.cover_image)
    expect(
      within(cover).getByRole("img", { name: library_file.image })
    ).toHaveAttribute("src", ISSUE.cover_image_src)
    await userEvent.click(
      within(cover).getByRole("button", { name: library_file.remove })
    )
    expect(within(cover).queryByRole("img")).toBeNull()
    expect(
      within(cover).getByRole("button", { name: library_file.choose })
    ).toHaveFocus()
    await userEvent.click(screen.getByRole("switch", { name: state.published }))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /diaktoll-issues/7",
          {
            title: ISSUE.title,
            date: ISSUE.date,
            pdf: ISSUE.pdf,
            cover_image: null,
            published: true,
            version: ISSUE.version,
          },
        ],
      ])
    })
  })

  it("shows the files without a picker to an account without manage media, and saves them as stored", async () => {
    const { queryClient, saves } = mount("/admin/diaktoll_issues/7", {
      me: WITHOUT_MEDIA,
    })
    expect(await titleInput()).toHaveValue(ISSUE.title)
    await accessChecksAnswered(queryClient)
    const pdf = await fileField(fields.pdf)
    expect(within(pdf).getByText(help.pdf_no_picker)).toBeInTheDocument()
    expect(within(pdf).getByText(`Fájl: ${ISSUE.pdf}`)).toBeInTheDocument()
    const cover = await fileField(fields.cover_image)
    expect(
      within(cover).getByText(help.cover_image_no_picker)
    ).toBeInTheDocument()
    for (const name of [library_file.choose, library_file.replace]) {
      expect(screen.queryByRole("button", { name })).toBeNull()
    }
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /diaktoll-issues/7",
          expect.objectContaining({
            pdf: ISSUE.pdf,
            cover_image: ISSUE.cover_image,
          }),
        ],
      ])
    })
  })

  it("loads a revision but „Közzétéve”, names it in the notice, and saves a revert (ADR 0092)", async () => {
    const { saves } = mount("/admin/diaktoll_issues/7")
    expect(await titleInput()).toHaveValue(ISSUE.title)
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await titleInput()).toHaveValue("Ősz")
    })
    expect(dateInput()).toHaveValue("2021. 11. 14.")
    // The revision was published: the issue stays hidden.
    expect(
      screen.getByRole("switch", { name: state.published })
    ).not.toBeChecked()
    const kept = hu.history.revert.kept
      .split(" |||| ")[0]
      ?.replace("%{fields}", state.published)
    expect(screen.getByText(String(kept))).toBeVisible()
    const cover = await fileField(fields.cover_image)
    expect(within(cover).queryByRole("img")).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /diaktoll-issues/7",
          {
            title: "Ősz",
            date: "2021-11-14",
            pdf: "uploads/diaktoll/osz.pdf",
            cover_image: null,
            published: false,
            revert_of: 1,
            version: ISSUE.version,
          },
        ],
      ])
    })
  })
})

describe("a refused issue", () => {
  it.each([
    [
      "a file that holds no PDF",
      refusal(422, "field_not_pdf", "pdf"),
      hu.errors.field_not_pdf,
    ],
    [
      "a file that is gone from the library",
      refusal(422, "field_missing_library_file", "pdf"),
      hu.errors.field_missing_library_file,
    ],
    [
      "a PDF outside the folder",
      refusal(422, "field_outside_library_folder", "pdf", {
        folder: "uploads/diaktoll",
      }),
      "Ide csak a médiatár „uploads/diaktoll” mappájából vagy annak almappáiból választhatsz fájlt.",
    ],
  ])("shows %s at the PDF", async (_what, refuse, message) => {
    const { router, saves } = mount("/admin/diaktoll_issues/7", { refuse })
    expect(await titleInput()).toHaveValue(ISSUE.title)
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const pdf = await fileField(fields.pdf)
    expect(await within(pdf).findByText(message)).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/diaktoll_issues/7")
    expect(saves).toHaveLength(1)
  })

  it("shows a cover that is no image of the library at the cover", async () => {
    mount("/admin/diaktoll_issues/7", {
      refuse: refusal(422, "field_invalid_library_image", "cover_image"),
    })
    expect(await titleInput()).toHaveValue(ISSUE.title)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const cover = await fileField(fields.cover_image)
    expect(
      await within(cover).findByText(hu.errors.field_invalid_library_image)
    ).toBeInTheDocument()
  })

  it("shows a title that is too long at the title", async () => {
    mount("/admin/diaktoll_issues/7", {
      refuse: refusal(422, "field_too_long", "title", { max: 255 }),
    })
    const title = await titleInput()
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(title).toHaveAccessibleDescription(
        expect.stringContaining("Legfeljebb 255 karakter lehet.")
      )
    })
  })
})
