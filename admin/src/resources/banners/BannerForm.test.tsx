/**
 * The partner banner forms (parity NEW-02; SHR-07, SHR-08, SHR-13, SHR-18)
 * in the whole admin over one `fetch` stub: the image picked from the media
 * library, which only an account with `manage media` is offered, what each
 * save sends, a new banner shown at the image's own height, the height's
 * digits, the refusals at their inputs, and a revert that keeps whether the
 * home page shows the banner (ADR 0092). What every resource form shares
 * is tested with the labels (`labels/LabelForm.test.tsx`). The rules are the
 * server's (`tests/requests/admin_banners.rs`, and `e2e/banners.spec.ts`
 * against backend3). Every banner and file is invented.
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
import type { BannerResponse } from "@/bindings/BannerResponse"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

import { formatHeight, parseHeight } from "./BannerForm"

/** An invented banner, the second of the list. */
const BANNER: BannerResponse = {
  id: 7,
  image: "uploads/partnerek/régi logó.png",
  image_src: "/storage/uploads/partnerek/r%C3%A9gi%20log%C3%B3.png",
  alt: "Partner iskola",
  link: "/pages/partner",
  height: 90,
  visible: true,
  position: 1,
  version: "2026-12-18T08:00:00.000001Z",
}

/** The two revisions of banner 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-18T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  revert_of: null,
  actor: { kind: "user", name: "Próba Szerkesztő", active: true },
}))

/**
 * The fields of banner 7's first revision: hidden, at the image's own
 * height, under another alternative text.
 */
const FIRST_REVISION: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "image", value: BANNER.image, purged_ids: [] },
    { name: "alt", value: "Régi partner", purged_ids: [] },
    { name: "link", value: "https://example.org/", purged_ids: [] },
    { name: "height", value: null, purged_ids: [] },
    { name: "visible", value: false, purged_ids: [] },
  ],
}

/** The fields of banner 7's second revision: {@link BANNER}. */
const SECOND_REVISION: RevisionFieldsResponse = {
  revision_no: 2,
  fields: [
    { name: "image", value: BANNER.image, purged_ids: [] },
    { name: "alt", value: BANNER.alt, purged_ids: [] },
    { name: "link", value: BANNER.link, purged_ids: [] },
    { name: "height", value: BANNER.height, purged_ids: [] },
    { name: "visible", value: BANNER.visible, purged_ids: [] },
  ],
}

/** An invented image of the library, in its `partnerek` folder. */
const IMAGE: MediaEntryResponse = {
  id: "uploads/partnerek/új.webp",
  name: "új.webp",
  kind: "image",
  size: 2048,
  modified_at: "2026-12-18T07:00:00Z",
  src: "/storage/uploads/partnerek/%C3%BAj.webp",
  public_url: "https://example.org/storage/uploads/partnerek/%C3%BAj.webp",
}

/** The library's folders, as `GET /media?path=` answers them. */
const FOLDERS: Readonly<Record<string, readonly MediaEntryResponse[]>> = {
  uploads: [
    {
      id: "uploads/partnerek",
      name: "partnerek",
      kind: "folder",
      size: null,
      modified_at: "2026-12-18T07:00:00Z",
      src: null,
      public_url: null,
    },
  ],
  "uploads/partnerek": [IMAGE],
}

/**
 * An invented account with `edit banners`, and `manage media` when
 * `withMedia` is set.
 *
 * @param withMedia - whether it may read the media library.
 * @returns its `/auth/me` answer.
 */
function account(withMedia: boolean): MeResponse {
  const banners = [
    "list",
    "show",
    "create",
    "edit",
    "delete",
    "restore",
    "history",
  ] as const
  return {
    pid: "3e5a7c9b-2d4f-4a61-8b3c-5d7e9f1a2b4c",
    name: "Próba Szerkesztő",
    email: "bannerek@example.test",
    scope: "admin",
    roles: [],
    permissions: withMedia
      ? ["manage media", "edit banners"]
      : ["edit banners"],
    is_admin: false,
    totp_enabled: false,
    version: "2026-12-09T08:00:00.000001Z",
    access: withMedia
      ? { banners: [...banners], media: ["list", "create"] }
      : { banners: [...banners] },
  }
}

const { save_and_back, save_and_edit, library_file } = hu.app.form
const { fields, help } = hu.resources.banners

/**
 * Mounts the admin at `entry` over a stub that answers {@link BANNER} to
 * every read and save of a banner.
 *
 * @param entry - the initial path.
 * @param options - `refuse`: the answer to the first save, if it is
 *   refused; `withMedia`: whether the account has `manage media` (by
 *   default it has).
 * @returns the memory router and the saves received so far, each as its
 *   method and path and its body, parsed.
 */
function mount(
  entry: string,
  {
    refuse,
    withMedia = true,
  }: { refuse?: () => Response; withMedia?: boolean } = {}
) {
  const saves: [string, unknown][] = []
  const me = account(withMedia)
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(BANNER, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/banners/7":
        return Response.json(BANNER)
      case "/banners":
        return Response.json({ data: [BANNER], total: 1 })
      case "/media": {
        const folder = FOLDERS[url.searchParams.get("path") ?? ""] ?? []
        return Response.json({ data: folder, total: folder.length })
      }
      case "/banners/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/banners/7/revisions/1":
        return Response.json(FIRST_REVISION)
      case "/banners/7/revisions/2":
        return Response.json(SECOND_REVISION)
      case "/banners/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={new QueryClient()}
        sourceCommit={undefined}
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { router, saves }
}

/**
 * A text input of the form, once the form is on screen.
 *
 * @param label - the field's label, without the required marker.
 * @returns the input.
 */
const textbox = (label: string) =>
  screen.findByRole("textbox", { name: new RegExp(`^${label}`) })

/**
 * Clicks a button of the page.
 *
 * @param name - its label.
 */
async function click(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

beforeEach(() => {
  // Both outlive a test: ra-core's list parameters in localStorage, and
  // sonner's toasts in its module.
  localStorage.clear()
  toast.dismiss()
})

describe("the height input", () => {
  it("reads the digits as a whole number, and nothing as the image's own height", () => {
    expect(parseHeight("120")).toBe(120)
    expect(parseHeight(" 1a2 px")).toBe(12)
    expect(parseHeight("0090")).toBe(90)
    // At most four digits: 1000 is the largest height.
    expect(parseHeight("123456")).toBe(1234)
    for (const text of ["", " ", "px", "-"]) {
      expect(parseHeight(text), text).toBeNull()
    }
  })

  it("shows a stored height as its digits, and none as an empty input", () => {
    expect(formatHeight(90)).toBe("90")
    for (const value of [null, undefined, "", "90"]) {
      expect(formatHeight(value), String(value)).toBe("")
    }
  })
})

describe("creating a banner", () => {
  it("picks the image from the media library and saves a shown banner at the image's own height", async () => {
    const { router, saves } = mount("/admin/banners/create")
    expect(
      await screen.findByRole("heading", { name: "Partnerbanner létrehozása" })
    ).toBeInTheDocument()
    expect(await textbox(fields.alt)).toBeRequired()
    expect(await textbox(fields.link)).toBeRequired()
    expect(screen.getByText(help.image)).toBeInTheDocument()
    expect(screen.getByRole("switch", { name: fields.visible })).toBeChecked()

    await click(library_file.choose)
    const dialog = await screen.findByRole("dialog")
    await userEvent.click(
      await within(dialog).findByRole("button", { name: "partnerek" })
    )
    await userEvent.click(
      await within(dialog).findByRole("button", { name: /^új\.webp/ })
    )
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).toBeNull()
    })
    // The preview comes from the admin's own host (ADR 0015 §3).
    expect(
      screen.getByRole("img", { name: library_file.image })
    ).toHaveAttribute("src", "/storage/uploads/partnerek/%C3%BAj.webp")
    expect(screen.getByText(`Fájl: ${IMAGE.id}`)).toBeInTheDocument()

    await userEvent.type(await textbox(fields.alt), "Új partner")
    await userEvent.type(await textbox(fields.link), "https://example.org/")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/banners")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      [
        "POST /banners",
        {
          image: IMAGE.id,
          alt: "Új partner",
          link: "https://example.org/",
          height: null,
          visible: true,
        },
      ],
    ])
  })

  it("refuses a banner without an image, alternative text or link without a request", async () => {
    const { saves } = mount("/admin/banners/create")
    await textbox(fields.alt)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await textbox(fields.alt)).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    expect(await textbox(fields.link)).toHaveAccessibleDescription(
      expect.stringContaining(hu.ra.validation.required)
    )
    // The image's too: its button takes no `aria-required`.
    expect(screen.getAllByText(hu.ra.validation.required)).toHaveLength(3)
    expect(saves).toEqual([])
  })

  it("offers no picker to an account without manage media, and says that it cannot add a banner", async () => {
    mount("/admin/banners/create", { withMedia: false })
    await textbox(fields.alt)
    // The create page holds no image, so there is no other one to keep.
    expect(screen.getByText(help.image_no_picker_empty)).toBeInTheDocument()
    expect(screen.queryByText(help.image_no_picker)).toBeNull()
    expect(
      screen.queryByRole("button", { name: library_file.choose })
    ).toBeNull()
  })
})

describe("editing a banner", () => {
  it("shows the stored banner, and saves a new height with the version and without the place", async () => {
    const { saves } = mount("/admin/banners/7")
    expect(await textbox(fields.alt)).toHaveValue(BANNER.alt)
    expect(await textbox(fields.link)).toHaveValue(BANNER.link)
    const height = await textbox(fields.height)
    expect(height).toHaveValue("90")
    expect(
      screen.getByRole("img", { name: library_file.image })
    ).toHaveAttribute("src", BANNER.image_src)
    expect(
      screen.getByRole("button", { name: library_file.replace })
    ).toBeInTheDocument()
    await userEvent.clear(height)
    await userEvent.type(height, "12x0")
    expect(height).toHaveValue("120")
    await userEvent.click(screen.getByRole("switch", { name: fields.visible }))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /banners/7",
          {
            image: BANNER.image,
            alt: BANNER.alt,
            link: BANNER.link,
            height: 120,
            visible: false,
            version: BANNER.version,
          },
        ],
      ])
    })
  })

  it("saves an emptied height as the image's own", async () => {
    const { saves } = mount("/admin/banners/7")
    await userEvent.clear(await textbox(fields.height))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        ["PUT /banners/7", expect.objectContaining({ height: null })],
      ])
    })
  })

  it("keeps the stored image for an account without manage media, which may still save", async () => {
    const { saves } = mount("/admin/banners/7", { withMedia: false })
    expect(await textbox(fields.alt)).toHaveValue(BANNER.alt)
    expect(
      screen.getByRole("img", { name: library_file.image })
    ).toHaveAttribute("src", BANNER.image_src)
    // The form holds an image, so the help says only that another one needs
    // the permission.
    expect(await screen.findByText(help.image_no_picker)).toBeInTheDocument()
    expect(screen.queryByText(help.image_no_picker_empty)).toBeNull()
    expect(
      screen.queryByRole("button", { name: library_file.replace })
    ).toBeNull()
    await userEvent.type(await textbox(fields.alt), " új")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /banners/7",
          expect.objectContaining({
            image: BANNER.image,
            alt: `${BANNER.alt} új`,
          }),
        ],
      ])
    })
  })

  it("loads a revision but whether the home page shows it, names that in the notice, and saves a revert (ADR 0092)", async () => {
    const { saves } = mount("/admin/banners/7")
    expect(await textbox(fields.alt)).toHaveValue(BANNER.alt)
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await textbox(fields.alt)).toHaveValue("Régi partner")
    })
    expect(await textbox(fields.link)).toHaveValue("https://example.org/")
    expect(await textbox(fields.height)).toHaveValue("")
    // The revision was hidden: the banner stays on the home page.
    expect(screen.getByRole("switch", { name: fields.visible })).toBeChecked()
    const kept = hu.history.revert.kept
      .split(" |||| ")[0]
      ?.replace("%{fields}", fields.visible)
    expect(screen.getByText(String(kept))).toBeVisible()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /banners/7",
          {
            image: BANNER.image,
            alt: "Régi partner",
            link: "https://example.org/",
            height: null,
            visible: true,
            revert_of: 1,
            version: BANNER.version,
          },
        ],
      ])
    })
  })
})

describe("a refused banner", () => {
  it.each([
    [
      "a link of neither shape",
      fields.link,
      refusal(422, "field_invalid_link", "link"),
      hu.errors.field_invalid_link,
    ],
    [
      "a height out of range",
      fields.height,
      refusal(422, "field_out_of_range", "height", { min: 1, max: 1000 }),
      "1 és 1000 közötti egész szám legyen.",
    ],
    [
      "an alternative text that is too long",
      fields.alt,
      refusal(422, "field_too_long", "alt", { max: 255 }),
      "Legfeljebb 255 karakter lehet.",
    ],
  ])("shows %s at its input", async (_what, label, refuse, message) => {
    const { router, saves } = mount("/admin/banners/7", { refuse })
    await textbox(fields.alt)
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(async () => {
      expect(await textbox(label)).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/banners/7")
    expect(saves).toHaveLength(1)
  })

  it("shows an image that is no image of the library at the image", async () => {
    mount("/admin/banners/7", {
      refuse: refusal(422, "field_invalid_library_image", "image"),
    })
    await textbox(fields.alt)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    expect(
      await screen.findByText(hu.errors.field_invalid_library_image)
    ).toBeInTheDocument()
  })
})
