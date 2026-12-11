/**
 * The colleague forms (parity COL-02, COL-04; SHR-07, SHR-09, SHR-18) in the
 * whole admin over one `fetch` stub: the fields and the five categories in
 * the order of the public page's headings, what each save sends, the line
 * breaks of the free texts kept from the textarea to the request, the
 * history with the category named in Hungarian and the free-text roles as
 * written, a revert, the server's refusals at their inputs, and a save
 * refused for a newer version. What every resource form shares is tested
 * with the labels (`labels/LabelForm.test.tsx`). The rules are the server's
 * (`tests/requests/admin_colleagues_write.rs`, and
 * `e2e/colleague-forms.spec.ts` against backend3).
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
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"

/** An invented colleague with an image, which no save sends. */
const COLLEAGUE: ColleagueResponse = {
  id: 7,
  name: "Dr. Csiga Próba",
  jobs: "Igazgató\nOsztályfőnök",
  subjects: "Matematika",
  roles: null,
  awards: "Első díj\nMásodik díj",
  image: "/storage/colleagues_images/0f1e.png",
  category: "management",
  version: "2026-12-10T08:00:00.000001Z",
}

/** An invented account with `edit colleagues`, the secretary's permission. */
const ME: MeResponse = {
  pid: "2c4e6a80-1b3d-4f57-9a0c-e2f4a6b8d0c1",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit events", "edit canteens", "edit colleagues"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { colleagues: ["list", "show", "create", "edit", "history"] },
}

/** The two revisions of colleague 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-10T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of colleague 7's revisions: created as a lecturer with other
 * roles, then saved as {@link COLLEAGUE}. A revision holds the image as its
 * bare file name.
 */
const REVISION_FIELDS: Readonly<Record<string, RevisionFieldsResponse>> = {
  "/colleagues/7/revisions/1": {
    revision_no: 1,
    fields: [
      { name: "name", value: "Csiga Próba", purged_ids: [] },
      { name: "jobs", value: null, purged_ids: [] },
      { name: "subjects", value: "Matematika", purged_ids: [] },
      { name: "roles", value: "Diákönkormányzat", purged_ids: [] },
      { name: "category", value: "lecturers", purged_ids: [] },
      { name: "awards", value: "Első díj", purged_ids: [] },
      { name: "image", value: "0f1e.png", purged_ids: [] },
    ],
  },
  "/colleagues/7/revisions/2": {
    revision_no: 2,
    fields: [
      { name: "name", value: COLLEAGUE.name, purged_ids: [] },
      { name: "jobs", value: COLLEAGUE.jobs, purged_ids: [] },
      { name: "subjects", value: COLLEAGUE.subjects, purged_ids: [] },
      { name: "roles", value: null, purged_ids: [] },
      { name: "category", value: COLLEAGUE.category, purged_ids: [] },
      { name: "awards", value: COLLEAGUE.awards, purged_ids: [] },
      { name: "image", value: "0f1e.png", purged_ids: [] },
    ],
  },
}

const { save_and_back, save_and_edit } = hu.app.form
const { fields, help } = hu.resources.colleagues
const { colleague_category: headings } = hu.enums

/**
 * Mounts the admin at `entry` over a stub that answers `colleague` to every
 * read and save of a colleague.
 *
 * @param entry - the initial path.
 * @param options - `refuse`: the answer to the first save, if it is refused;
 *   `revisionFields`: the fields of each revision, by path, by default
 *   {@link REVISION_FIELDS}.
 * @returns the memory router and the saves received so far, each as its
 *   method and path and its body, parsed.
 */
function mount(
  entry: string,
  {
    refuse,
    revisionFields = REVISION_FIELDS,
  }: {
    refuse?: () => Response
    revisionFields?: Readonly<Record<string, RevisionFieldsResponse>>
  } = {}
) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(COLLEAGUE, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(ME)
      // The list that „Mentés és vissza” goes back to.
      case "/colleagues":
        return Response.json({ data: [COLLEAGUE], total: 1 })
      case "/colleagues/7":
        return Response.json(COLLEAGUE)
      // The history panel's reads, once it is opened.
      case "/colleagues/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/colleagues/7/revisions/1":
      case "/colleagues/7/revisions/2":
        return Response.json(revisionFields[path])
      case "/colleagues/7/activity":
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
 * A text input or textarea of the form, by its label.
 *
 * @param label - the field's label, which a required marker may follow.
 * @returns the input.
 */
const textbox = (label: string) =>
  screen.getByRole("textbox", { name: new RegExp(`^${label}`) })

/** The name input, once the form is on screen. */
const nameInput = () =>
  screen.findByRole("textbox", { name: new RegExp(`^${fields.name}`) })

/** The category's radio group, the form's only one. */
const categoryGroup = () => screen.getByRole("radiogroup")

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

describe("creating a colleague", () => {
  it("offers the five headings in the public page's order with none chosen, and refuses an empty name and category without a request", async () => {
    const { saves } = mount("/admin/colleagues/create")
    expect(
      await screen.findByRole("heading", { name: "Munkatárs létrehozása" })
    ).toBeInTheDocument()
    expect(await nameInput()).toBeRequired()
    // In the order of the public page's headings, none of them chosen.
    const radios = [
      headings.management,
      headings.teachers,
      headings.lecturers,
      headings.administration,
      headings.maintenance,
    ].map((heading) => screen.getByRole("radio", { name: heading }))
    expect(within(categoryGroup()).getAllByRole("radio")).toEqual(radios)
    for (const radio of radios) {
      expect(radio).not.toBeChecked()
    }
    expect(categoryGroup()).toHaveAttribute("aria-required", "true")
    // COL-04: the help text says one award per line.
    expect(textbox(fields.awards)).toHaveAccessibleDescription(help.awards)
    for (const label of [
      fields.jobs,
      fields.subjects,
      fields.roles,
      fields.awards,
    ]) {
      expect(textbox(label).tagName).toBe("TEXTAREA")
      expect(textbox(label)).not.toBeRequired()
    }
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      2
    )
    expect(categoryGroup()).toHaveAccessibleDescription(
      expect.stringContaining(hu.ra.validation.required)
    )
    expect(saves).toEqual([])
  })

  it("sends the six fields as typed, every line break included, and goes back to the list", async () => {
    const { router, saves } = mount("/admin/colleagues/create")
    await userEvent.type(await nameInput(), " Dr. Csiga Próba ")
    await userEvent.type(textbox(fields.jobs), "Igazgató{Enter}Osztályfőnök")
    await userEvent.click(
      screen.getByRole("radio", { name: headings.lecturers })
    )
    await userEvent.type(textbox(fields.awards), "Első díj{Enter}Második díj")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/colleagues")
    })
    // The untouched free texts are none (SHR-09); the server trims.
    expect(saves).toEqual([
      [
        "POST /colleagues",
        {
          name: " Dr. Csiga Próba ",
          jobs: "Igazgató\nOsztályfőnök",
          subjects: null,
          roles: null,
          category: "lecturers",
          awards: "Első díj\nMásodik díj",
        },
      ],
    ])
  })
})

describe("editing a colleague", () => {
  it("shows the stored fields with their line breaks and the category, and sends the six fields with the version, no image and no id", async () => {
    const { saves } = mount("/admin/colleagues/7")
    expect(await nameInput()).toHaveValue(COLLEAGUE.name)
    expect(
      await screen.findByRole("heading", {
        name: "Munkatárs szerkesztése: Dr. Csiga Próba",
      })
    ).toBeInTheDocument()
    expect(textbox(fields.jobs)).toHaveValue("Igazgató\nOsztályfőnök")
    expect(textbox(fields.awards)).toHaveValue("Első díj\nMásodik díj")
    expect(textbox(fields.roles)).toHaveValue("")
    expect(
      screen.getByRole("radio", { name: headings.management })
    ).toBeChecked()
    // No „Törlés”: the colleagues' trash comes with its own slice.
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
    await userEvent.clear(textbox(fields.subjects))
    await userEvent.click(
      screen.getByRole("radio", { name: headings.administration })
    )
    await userEvent.type(textbox(fields.awards), "{Enter}Harmadik díj")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /colleagues/7",
          {
            name: COLLEAGUE.name,
            jobs: COLLEAGUE.jobs,
            subjects: null,
            roles: null,
            category: "administration",
            awards: "Első díj\nMásodik díj\nHarmadik díj",
            version: COLLEAGUE.version,
          },
        ],
      ])
    })
  })
})

describe("a colleague's history", () => {
  it("names the category in Hungarian and the roles as written, and saves a revert", async () => {
    const { saves } = mount("/admin/colleagues/7")
    expect(await nameInput()).toHaveValue(COLLEAGUE.name)
    await click(hu.history.title)
    const { compare } = hu.history
    await waitFor(() => {
      const rows = within(
        screen.getByRole("table", { name: compare.title })
      ).getAllByRole("row")
      expect(
        rows.map((row) =>
          [...row.querySelectorAll("th, td")].map((cell) => cell.textContent)
        )
      ).toEqual([
        ["Mező", "Előtte: 1. változat", "Utána: 2. változat"],
        [`${fields.name}${compare.changed}`, "Csiga Próba", COLLEAGUE.name],
        [`${fields.jobs}${compare.changed}`, compare.empty, COLLEAGUE.jobs],
        [fields.subjects, "Matematika", "Matematika"],
        // Free text, which no enum names (not an account's roles).
        [
          `${fields.roles}${compare.changed}`,
          "Diákönkormányzat",
          compare.empty,
        ],
        [
          `${fields.category}${compare.changed}`,
          headings.lecturers,
          headings.management,
        ],
        [`${fields.awards}${compare.changed}`, "Első díj", COLLEAGUE.awards],
        [fields.image, "0f1e.png", "0f1e.png"],
      ])
    })
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Csiga Próba")
    })
    expect(
      screen.getByRole("radio", { name: headings.lecturers })
    ).toBeChecked()
    expect(textbox(fields.roles)).toHaveValue("Diákönkormányzat")
    expect(textbox(fields.jobs)).toHaveValue("")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /colleagues/7",
          {
            name: "Csiga Próba",
            jobs: null,
            subjects: "Matematika",
            roles: "Diákönkormányzat",
            category: "lecturers",
            awards: "Első díj",
            revert_of: 1,
            version: COLLEAGUE.version,
          },
        ],
      ])
    })
  })

  it("shows free-text roles as written, also when they spell an account role's identifier", async () => {
    // The panel names an account's `roles` by `enums.role`; a colleague's
    // `roles` has the same name but is free text, so a text that happens to
    // be a role identifier must not become that role's Hungarian name.
    const withRoleIds = (
      path: string,
      roles: string
    ): RevisionFieldsResponse => {
      const revision = REVISION_FIELDS[path]
      return {
        ...revision,
        fields: revision.fields.map((field) =>
          field.name === "roles" ? { ...field, value: roles } : field
        ),
      }
    }
    mount("/admin/colleagues/7", {
      revisionFields: {
        "/colleagues/7/revisions/1": withRoleIds(
          "/colleagues/7/revisions/1",
          "writer"
        ),
        "/colleagues/7/revisions/2": withRoleIds(
          "/colleagues/7/revisions/2",
          "admin"
        ),
      },
    })
    expect(await nameInput()).toHaveValue(COLLEAGUE.name)
    await click(hu.history.title)
    const { compare } = hu.history
    await waitFor(() => {
      const table = screen.getByRole("table", { name: compare.title })
      const roles = within(table)
        .getAllByRole("row")
        .find(
          (row) =>
            row.querySelector("th")?.textContent ===
            `${fields.roles}${compare.changed}`
        )
      expect(
        [...(roles?.querySelectorAll("td") ?? [])].map(
          (cell) => cell.textContent
        )
      ).toEqual(["writer", "admin"])
      expect(
        within(table).queryByText(hu.enums.role.writer)
      ).not.toBeInTheDocument()
      expect(
        within(table).queryByText(hu.enums.role.admin)
      ).not.toBeInTheDocument()
    })
  })
})

describe("a refused colleague", () => {
  it.each([
    [
      "a name that is too long",
      refusal(422, "field_too_long", "name", { max: 255 }),
      fields.name,
      "Legfeljebb 255 karakter lehet.",
    ],
    [
      "jobs that are too long",
      refusal(422, "field_too_long", "jobs", { max: 2048 }),
      fields.jobs,
      "Legfeljebb 2048 karakter lehet.",
    ],
    [
      "subjects that are too long",
      refusal(422, "field_too_long", "subjects", { max: 2048 }),
      fields.subjects,
      "Legfeljebb 2048 karakter lehet.",
    ],
    [
      "roles with a character that cannot be stored",
      refusal(422, "field_invalid_character", "roles"),
      fields.roles,
      hu.errors.field_invalid_character,
    ],
    [
      "awards that are too long",
      refusal(422, "field_too_long", "awards", { max: 2048 }),
      fields.awards,
      "Legfeljebb 2048 karakter lehet.",
    ],
  ])("shows %s at its input", async (_what, refuse, label, message) => {
    const { router, saves } = mount("/admin/colleagues/create", { refuse })
    await userEvent.type(await nameInput(), "Csiga Próba")
    await userEvent.click(
      screen.getByRole("radio", { name: headings.teachers })
    )
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(() => {
      expect(textbox(label)).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/colleagues/create")
    expect(saves).toHaveLength(1)
  })

  it("shows a category that the server requires at the radio buttons", async () => {
    // The form requires one too; the server's word is shown all the same.
    const { saves } = mount("/admin/colleagues/7", {
      refuse: refusal(422, "field_required", "category"),
    })
    expect(await nameInput()).toHaveValue(COLLEAGUE.name)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(() => {
      expect(categoryGroup()).toHaveAccessibleDescription(
        expect.stringContaining(hu.errors.field_required)
      )
    })
    expect(saves).toHaveLength(1)
  })

  it("keeps what was typed when the colleague was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/colleagues/7", {
      refuse: refusal(409, "record_changed"),
    })
    const awards = await screen.findByRole("textbox", {
      name: new RegExp(`^${fields.awards}`),
    })
    await userEvent.type(awards, "{Enter}Harmadik díj")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(textbox(fields.awards)).toHaveValue(
      "Első díj\nMásodik díj\nHarmadik díj"
    )
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /colleagues/7",
      expect.objectContaining({
        awards: "Első díj\nMásodik díj\nHarmadik díj",
        version: COLLEAGUE.version,
        overwrite: true,
      }),
    ])
  })
})
