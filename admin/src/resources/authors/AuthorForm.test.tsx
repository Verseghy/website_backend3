/**
 * The author forms (parity AUT-02, AUT-03; SHR-07, SHR-09, SHR-18, NEW-06)
 * in the whole admin over one `fetch` stub: the fields, what each save sends,
 * the refusals at their inputs, and the history with a revert. The image
 * input has its own tests (`../ImageInput.test.tsx`). What every
 * resource form shares, such as the rest of the save toolbar, is tested with
 * the labels (`labels/LabelForm.test.tsx`, `history/`). The rules are the
 * server's (`tests/requests/admin_authors_write.rs` and
 * `tests/requests/admin_authors_image.rs`, and `e2e/author-forms.spec.ts`
 * against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { AuthorResponse } from "@/bindings/AuthorResponse"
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

/** An invented author with every field. */
const AUTHOR: AuthorResponse = {
  id: 7,
  name: "Alma szakkör",
  description: "Első sor\nMásodik sor",
  image: "/storage/authors_images/0f1e.png",
}

/** An invented account with every author action that has a route. */
const ME: MeResponse = {
  pid: "3c1e7a90-52d4-4b68-8f0a-9e7d6c5b4a32",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit authors"],
  is_admin: false,
  access: { authors: ["list", "show", "create", "edit", "history"] },
}

/** The image that the author had at revision 1. */
const OLD_IMAGE = "/storage/authors_images/regi.png"

/** The author's two revisions, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-11-30T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  actor: { kind: "user", name: ME.name, active: true },
}))

/** The fields of revision 1, the image as its address. */
const REVISION_FIELDS: RevisionFieldsResponse = {
  revision_no: 1,
  fields: [
    { name: "name", value: "Régi szakkör", purged_ids: [] },
    { name: "description", value: null, purged_ids: [] },
    { name: "image", value: OLD_IMAGE, purged_ids: [] },
  ],
}

const { save_and_back, save_and_edit } = hu.app.form

/**
 * Mounts the admin at `entry` over a stub that answers {@link AUTHOR} to
 * every read and save of an author.
 *
 * @param entry - the initial path.
 * @param refuse - the answer to the first save that is no upload, if it is
 *   refused.
 * @returns the memory router, the query client and the saves received so far,
 *   each as its method and path and its body, parsed, or the uploaded file.
 */
function mount(entry: string, refuse?: () => Response) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (init?.body instanceof FormData) {
      saves.push([`${method} ${path}`, init.body.get("file")])
      return Response.json(AUTHOR)
    }
    if (method !== "GET") {
      const isFirst = saves.every(([, sent]) => sent instanceof File)
      saves.push([`${method} ${path}`, JSON.parse(String(init?.body))])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(AUTHOR, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(ME)
      case "/authors":
        return Response.json({ data: [AUTHOR], total: 1 })
      case "/authors/7":
        return Response.json(AUTHOR)
      case "/authors/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/authors/7/revisions/1":
      case "/authors/7/revisions/2":
        // The same fields for both: the comparison is the panel's own test's.
        return Response.json({
          ...REVISION_FIELDS,
          revision_no: Number(path.at(-1)),
        })
      case "/authors/7/activity":
        return Response.json({ data: [], total: 0 })
      default:
        throw new Error(`unexpected request: ${method} ${path}`)
    }
  })
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const queryClient = new QueryClient()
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
  return { router, queryClient, saves }
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The description's textarea. */
const descriptionInput = () =>
  screen.getByRole("textbox", { name: /^Rövid leírás/ })

/** The image's hidden file input. */
const fileInput = () => screen.getByLabelText("Kép", { selector: "input" })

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

describe("creating an author", () => {
  it("requires the name only, and refuses an empty one without a request", async () => {
    const { saves } = mount("/admin/authors/create")
    expect(
      await screen.findByRole("heading", { name: "Szerző létrehozása" })
    ).toBeInTheDocument()
    expect(await nameInput()).toBeRequired()
    expect(descriptionInput()).not.toBeRequired()
    // A textarea keeps the line breaks of a stored description.
    expect(descriptionInput().tagName).toBe("TEXTAREA")
    await click(save_and_back)
    expect(await screen.findAllByText(hu.ra.validation.required)).toHaveLength(
      1
    )
    expect(saves).toEqual([])
  })

  it("saves the fields and goes back to the list", async () => {
    const { router, saves } = mount("/admin/authors/create")
    await userEvent.type(await nameInput(), "Alma szakkör")
    await userEvent.type(descriptionInput(), "Első sor{Enter}Második sor")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/authors")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      [
        "POST /authors",
        { name: "Alma szakkör", description: "Első sor\nMásodik sor" },
      ],
    ])
  })

  it("sends an untouched description as none (SHR-09)", async () => {
    const { saves } = mount("/admin/authors/create")
    await userEvent.type(await nameInput(), "Alma szakkör")
    await click(save_and_back)
    await waitFor(() => {
      expect(saves.map(([, body]) => body)).toEqual([
        { name: "Alma szakkör", description: null },
      ])
    })
  })
})

describe("editing an author", () => {
  it("sends an emptied description as none, the image's address, and not the id", async () => {
    const { saves } = mount("/admin/authors/7")
    expect(await nameInput()).toHaveValue(AUTHOR.name)
    expect(descriptionInput()).toHaveValue(AUTHOR.description)
    await userEvent.clear(descriptionInput())
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /authors/7",
          { name: AUTHOR.name, description: null, image: AUTHOR.image },
        ],
      ])
    })
  })

  it("clears the image with the save", async () => {
    const { saves } = mount("/admin/authors/7")
    await nameInput()
    await click(hu.app.form.image.remove)
    expect(saves).toEqual([])
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /authors/7",
          { name: AUTHOR.name, description: AUTHOR.description, image: null },
        ],
      ])
    })
  })

  it("uploads a chosen image with the save, then shows the saved one", async () => {
    const { saves } = mount("/admin/authors/7")
    await nameInput()
    const file = new File(["x"], "kep.png", { type: "image/png" })
    await userEvent.upload(fileInput(), file)
    expect(
      await screen.findByRole("img", { name: hu.app.form.image.chosen })
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await click(save_and_edit)
    expect(
      await screen.findByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", AUTHOR.image)
    expect(saves).toEqual([["POST /authors/7/image", expect.any(File)]])
  })

  it("offers no „Törlés” before authors have a trash", async () => {
    const { queryClient } = mount("/admin/authors/7")
    await nameInput()
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })

  it("loads a revision from the history, with its image, and saves it as a revert", async () => {
    const { saves } = mount("/admin/authors/7")
    await nameInput()
    await userEvent.upload(fileInput(), new File(["x"], "a.pdf"), {
      applyAccept: false,
    })
    expect(screen.getByText(hu.errors.image_not_allowed)).toBeInTheDocument()
    await click(hu.history.title)
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Régi szakkör")
    })
    expect(descriptionInput()).toHaveValue("")
    expect(
      screen.getByRole("img", { name: hu.app.form.image.current })
    ).toHaveAttribute("src", OLD_IMAGE)
    // The refusal was of a file that the loaded image has nothing to do with.
    expect(screen.queryByText(hu.errors.image_not_allowed)).toBeNull()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /authors/7",
          {
            name: "Régi szakkör",
            description: null,
            image: OLD_IMAGE,
            revert_of: 1,
          },
        ],
      ])
    })
  })
})

describe("a refused author", () => {
  it.each([
    ["name", 255, nameInput],
    ["description", 1024, descriptionInput],
  ])(
    "shows a %s over %i characters at its input",
    async (field, max, input) => {
      const { router, saves } = mount(
        "/admin/authors/create",
        refusal(422, "field_too_long", field, { max })
      )
      await userEvent.type(await nameInput(), "Alma szakkör")
      // ra-core logs the rejected save, which the test setup would fail for.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(save_and_back)
      await waitFor(async () => {
        expect(await input()).toHaveAccessibleDescription(
          `Legfeljebb ${max} karakter lehet.`
        )
      })
      expect(router.state.location.pathname).toBe("/admin/authors/create")
      expect(saves).toHaveLength(1)
    }
  )

  it("has its new image already, which the next save does not upload again", async () => {
    const { saves } = mount(
      "/admin/authors/7",
      refusal(422, "field_too_long", "name", { max: 255 })
    )
    await userEvent.type(await nameInput(), "!")
    const file = new File(["x"], "kep.png", { type: "image/png" })
    await userEvent.upload(fileInput(), file)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    await waitFor(async () => {
      expect(await nameInput()).toHaveAccessibleDescription(
        "Legfeljebb 255 karakter lehet."
      )
    })
    await click(save_and_edit)
    const { description, image } = AUTHOR
    const sent = { name: `${AUTHOR.name}!`, description, image }
    await waitFor(() => {
      expect(saves).toEqual([
        ["POST /authors/7/image", expect.any(File)],
        ["PUT /authors/7", sent],
        ["PUT /authors/7", sent],
      ])
    })
  })
})
