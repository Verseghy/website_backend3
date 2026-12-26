/**
 * The colleague forms (parity COL-02 to COL-04; SHR-07, SHR-09, SHR-15,
 * SHR-18) in the whole admin over one `fetch` stub: the fields and the five
 * categories in the order of the public page's headings, what each save
 * sends, the line breaks of the free texts kept from the textarea to the
 * request, the image uploaded with a create's or an edit's save, kept or
 * cleared by an edit, the edit page's „Törlés” (COL-05), the history with
 * the category named in Hungarian and the free-text roles as written, a
 * revert with its image, the server's refusals at their inputs, and a save
 * refused for a newer version. What
 * every resource form shares is tested with the labels
 * (`labels/LabelForm.test.tsx`), and what every image field shares with the
 * authors (`authors/AuthorForm.test.tsx`) and the input's own tests
 * (`ImageInput.test.tsx`). The rules are the server's
 * (`tests/requests/admin_colleagues_write.rs`,
 * `tests/requests/admin_colleagues_image.rs`, and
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
import { accessChecksAnswered } from "@/test/access-checks"
import { refusal } from "@/test/labels-admin"

/** An invented colleague with an image. */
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

/**
 * An invented account with `edit colleagues`, the secretary's permission,
 * offered every colleague action but the delete, the restore and the
 * permanent delete, so that the tests of the forms see no „Törlés”.
 */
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

/** The image that colleague 7 had at revision 1. */
const OLD_IMAGE = "/storage/colleagues_images/regi.png"

/**
 * The fields of colleague 7's revisions: created as a lecturer with other
 * roles and {@link OLD_IMAGE}, then saved as {@link COLLEAGUE}. The server
 * sends an image as its address, as the record route does, so that a revert
 * sends it back.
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
      { name: "image", value: OLD_IMAGE, purged_ids: [] },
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
      { name: "image", value: COLLEAGUE.image, purged_ids: [] },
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
 * @param options - `refuse`: the answer to the first save that is no
 *   upload, if it is refused; `upload`: the answer to the first upload, if it
 *   is not the colleague; `revisionFields`: the fields of each revision, by
 *   path, by default {@link REVISION_FIELDS}; `me`: the signed-in account,
 *   {@link ME} by default.
 * @returns the memory router, the query client, the saves received so far,
 *   each as its method and path and its body, parsed (`null` for none), or
 *   the uploaded file, and the `fields` part of each upload, parsed (ADR
 *   0064).
 */
function mount(
  entry: string,
  {
    refuse,
    upload,
    revisionFields = REVISION_FIELDS,
    me = ME,
  }: {
    refuse?: () => Response
    upload?: () => Response
    revisionFields?: Readonly<Record<string, RevisionFieldsResponse>>
    me?: MeResponse
  } = {}
) {
  const saves: [string, unknown][] = []
  const uploads: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    // An upload: the version first (ADR 0064), then the file.
    if (init?.body instanceof FormData) {
      const isFirst = saves.every(([, sent]) => !(sent instanceof File))
      uploads.push(JSON.parse(String(init.body.get("fields"))))
      saves.push([`${method} ${path}`, init.body.get("file")])
      return isFirst && upload !== undefined
        ? upload()
        : Response.json(COLLEAGUE)
    }
    if (method !== "GET") {
      const isFirst = saves.every(([, sent]) => sent instanceof File)
      // A delete sends no body.
      const body = init?.body == null ? null : JSON.parse(String(init.body))
      saves.push([`${method} ${path}`, body])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(COLLEAGUE, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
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
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { router, queryClient, saves, uploads }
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

/** The category's radio group, which its visible label names. */
const categoryGroup = () =>
  screen.getByRole("radiogroup", { name: fields.category })

/** The image's hidden file input. */
const fileInput = () =>
  screen.getByLabelText(fields.image, { selector: "input" })

/** A file that the image input takes. */
const png = () => new File(["x"], "kep.png", { type: "image/png" })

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
    // The kit writes no label over radio buttons on its own.
    expect(screen.getByText(fields.category)).toHaveTextContent(/\*$/)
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

describe("creating a colleague with an image", () => {
  const { saved_without } = hu.app.form.image

  /**
   * Fills the create form with a name, a category and an image.
   *
   * @param upload - the answer to the upload, if it is not the colleague.
   * @returns what {@link mount} does.
   */
  async function fill(upload?: () => Response) {
    const mounted = mount("/admin/colleagues/create", { upload })
    await userEvent.type(await nameInput(), COLLEAGUE.name)
    await userEvent.click(
      screen.getByRole("radio", { name: headings.management })
    )
    await userEvent.upload(fileInput(), png())
    expect(mounted.saves).toEqual([])
    return mounted
  }

  /** The requests of one create with an image: the colleague, then the file. */
  const CREATE = [
    [
      "POST /colleagues",
      {
        name: COLLEAGUE.name,
        jobs: null,
        subjects: null,
        roles: null,
        category: "management",
        awards: null,
      },
    ],
    ["POST /colleagues/7/image", expect.any(File)],
  ]

  it("creates it and then uploads the image with one save", async () => {
    const { router, saves } = await fill()
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/colleagues")
    })
    expect(saves).toEqual(CREATE)
  })

  it("goes on to the new colleague when the upload is refused, and never creates a second one", async () => {
    const { router, saves } = await fill(
      refusal(422, "image_corrupt", "file", { format: "PNG" })
    )
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    const notice = await screen.findByText(
      new RegExp(saved_without.replace("%{reason}", ""))
    )
    expect(notice).toHaveTextContent(/A PNG kép sérült/)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/colleagues/7")
    })
    // The create form holds the name too.
    await screen.findByRole("heading", {
      name: `Munkatárs szerkesztése: ${COLLEAGUE.name}`,
    })
    expect(await nameInput()).toHaveValue(COLLEAGUE.name)
    expect(saves).toEqual(CREATE)
  })
})

describe("editing a colleague", () => {
  it("shows the stored fields with their line breaks, the category and the image, and sends the six fields with the image's address and the version, and no id", async () => {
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
    expect(
      screen.getByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", COLLEAGUE.image)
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
            image: COLLEAGUE.image,
            version: COLLEAGUE.version,
          },
        ],
      ])
    })
  })

  it("offers „Törlés”, which asks first and then moves the colleague to the trash and opens the list (COL-05)", async () => {
    const me: MeResponse = {
      ...ME,
      access: {
        colleagues: [...(ME.access.colleagues ?? []), "delete", "restore"],
      },
    }
    const { router, saves } = mount("/admin/colleagues/7", { me })
    await nameInput()
    await click(hu.ra.action.delete)
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(
        hu.trash.delete.question.replace("%{name}", COLLEAGUE.name)
      )
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/colleagues")
    })
    expect(saves).toEqual([["DELETE /colleagues/7", null]])
    expect(
      await screen.findByText(
        hu.trash.delete.done.replace("%{name}", COLLEAGUE.name)
      )
    ).toBeInTheDocument()
  })

  it("offers no „Törlés” to an account that may not delete colleagues", async () => {
    const { queryClient } = mount("/admin/colleagues/7")
    await nameInput()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("clears the image with the save, which removes no file", async () => {
    const { saves } = mount("/admin/colleagues/7")
    await nameInput()
    await click(hu.app.form.image.remove)
    expect(saves).toEqual([])
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /colleagues/7",
          expect.objectContaining({ image: null, version: COLLEAGUE.version }),
        ],
      ])
    })
  })

  it("uploads a chosen image with the version it was based on, then shows the saved one", async () => {
    const { saves, uploads } = mount("/admin/colleagues/7")
    await nameInput()
    await userEvent.upload(fileInput(), png())
    expect(
      await screen.findByRole("img", { name: hu.app.form.image.chosen })
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await click(save_and_edit)
    expect(
      await screen.findByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", COLLEAGUE.image)
    // The server answers the saved colleague, so nothing else is sent.
    expect(saves).toEqual([["POST /colleagues/7/image", expect.any(File)]])
    expect(uploads).toEqual([{ version: COLLEAGUE.version }])
  })

  it("refuses a file of another type at once, without a request", async () => {
    const { saves } = mount("/admin/colleagues/7")
    await nameInput()
    await userEvent.upload(fileInput(), new File(["x"], "a.svg"), {
      applyAccept: false,
    })
    expect(screen.getByText(hu.errors.image_not_allowed)).toBeInTheDocument()
    expect(saves).toEqual([])
  })
})

describe("a colleague's history", () => {
  it("names the category in Hungarian and the roles as written, and saves a revert with its image", async () => {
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
        [`${fields.image}${compare.changed}`, OLD_IMAGE, COLLEAGUE.image],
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
    expect(
      screen.getByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", OLD_IMAGE)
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
            image: OLD_IMAGE,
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
