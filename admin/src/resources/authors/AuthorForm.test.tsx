/**
 * The author forms (parity AUT-02, AUT-03; SHR-07, SHR-09, SHR-18, NEW-06)
 * in the whole admin over one `fetch` stub: the fields, what each save sends,
 * the refusals at their inputs, a new author whose image could not be
 * uploaded, and the history with a revert. The image input has its own tests
 * (`../ImageInput.test.tsx`). What every resource form shares, such as the
 * rest of the save toolbar, is tested with the labels
 * (`labels/LabelForm.test.tsx`, `history/`). The rules are the server's
 * (`tests/requests/admin_authors_write.rs` and
 * `tests/requests/admin_authors_image.rs`, and `e2e/author-forms.spec.ts`
 * against backend3).
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen, waitFor, within } from "@testing-library/react"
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
import { AFTER_NAVIGATION, refusal } from "@/test/labels-admin"

/** An invented author with every field. */
const AUTHOR: AuthorResponse = {
  id: 7,
  version: "2026-11-30T08:00:00.000001Z",
  name: "Alma szakkör",
  description: "Első sor\nMásodik sor",
  image: "/storage/authors_images/0f1e.png",
}

/** An invented account with every author action but the permanent delete. */
const ME: MeResponse = {
  pid: "3c1e7a90-52d4-4b68-8f0a-9e7d6c5b4a32",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit authors"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    authors: ["list", "show", "create", "edit", "delete", "restore", "history"],
  },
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

const { save_and_back, save_and_edit, save_and_new } = hu.app.form

/**
 * Mounts the admin at `entry` over a stub that answers {@link AUTHOR} to
 * every read and save of an author.
 *
 * @param entry - the initial path.
 * @param refuse - the answer to the first save that is no upload, if it is
 *   refused.
 * @param upload - the answer to the first upload, if it is not the author.
 * @returns the memory router, the saves received so far, each as its
 *   method and path and its body, parsed, or the uploaded file, and the
 *   `fields` part of each upload, parsed (ADR 0064).
 */
function mount(
  entry: string,
  refuse?: () => Response,
  upload?: () => Response | Promise<Response>
) {
  const saves: [string, unknown][] = []
  const uploads: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (init?.body instanceof FormData) {
      const isFirst = saves.every(([, sent]) => !(sent instanceof File))
      saves.push([`${method} ${path}`, init.body.get("file")])
      uploads.push(JSON.parse(String(init.body.get("fields"))))
      return isFirst && upload !== undefined
        ? await upload()
        : Response.json(AUTHOR)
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
  return { router, saves, uploads }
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

/** A page that no save of an author leads to. */
const ELSEWHERE = "/admin/account"

/**
 * Leaves the form for {@link ELSEWHERE}.
 *
 * @param router - the admin's router.
 */
async function leave(
  router: ReturnType<typeof createMemoryRouter>
): Promise<void> {
  await act(() => router.navigate(ELSEWHERE))
  await waitFor(() => {
    expect(screen.queryByRole("textbox", { name: /^Rövid leírás/ })).toBeNull()
  }, AFTER_NAVIGATION)
}

/** An upload that waits for its answer. */
function heldUpload() {
  let answer: (response: Response) => void = () => undefined
  const held = new Promise<Response>((resolve) => {
    answer = resolve
  })
  return { upload: () => held, answer }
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

describe("creating an author with an image", () => {
  const { choose, saved_without } = hu.app.form.image

  /** The requests of one create with an image. */
  const CREATE = [
    ["POST /authors", { name: AUTHOR.name, description: null }],
    ["POST /authors/7/image", expect.any(File)],
  ]

  /** The notice of a failed upload, up to its reason. */
  const NOTICE = saved_without.replace("%{reason}", "")

  /** The server's refusal of the file's content. */
  const corrupt = refusal(422, "image_corrupt", "file", { format: "PNG" })

  /**
   * Fills the create form with a name and an image.
   *
   * @param upload - the answer to the upload, if it is not the author.
   * @returns what {@link mount} does.
   */
  async function fill(upload?: () => Response | Promise<Response>) {
    const mounted = mount("/admin/authors/create", undefined, upload)
    await userEvent.type(await nameInput(), AUTHOR.name)
    await userEvent.upload(
      fileInput(),
      new File(["x"], "kep.png", { type: "image/png" })
    )
    expect(mounted.saves).toEqual([])
    return mounted
  }

  it("creates it and uploads the image with one save", async () => {
    const { router, saves } = await fill()
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/authors")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual(CREATE)
  })

  it("empties the image too for „Mentés és új”", async () => {
    const { saves } = await fill()
    await click(save_and_new)
    expect(await screen.findByRole("button", { name: choose })).toBeEnabled()
    expect(await nameInput()).toHaveValue("")
    expect(saves).toEqual(CREATE)
  })

  it.each([
    [save_and_back, "refused", corrupt, /A PNG kép sérült/],
    [save_and_new, "refused", corrupt, /A PNG kép sérült/],
    [
      save_and_edit,
      "failed",
      () => {
        throw new TypeError("Failed to fetch")
      },
      new RegExp(hu.ra.notification.http_error),
    ],
  ])(
    "goes on to the new author after „%s” with a %s upload, and never creates a second one",
    async (button, _what, upload, reason) => {
      const { router, saves } = await fill(upload)
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(button)
      const notice = await screen.findByText(new RegExp(NOTICE))
      expect(notice).toHaveTextContent(reason)
      await waitFor(() => {
        expect(router.state.location.pathname).toBe("/admin/authors/7")
      }, AFTER_NAVIGATION)
      // The create form holds the name too, and takes nothing any more.
      await screen.findByRole(
        "heading",
        { name: `Szerző szerkesztése: ${AUTHOR.name}` },
        AFTER_NAVIGATION
      )
      expect(await nameInput()).toHaveValue(AUTHOR.name)
      await userEvent.upload(
        fileInput(),
        new File(["x"], "jo.png", { type: "image/png" })
      )
      await click(save_and_edit)
      await waitFor(() => {
        expect(saves).toEqual([
          ...CREATE,
          ["POST /authors/7/image", expect.any(File)],
        ])
      })
    }
  )

  it("saves once for two clicks", async () => {
    const { upload, answer } = heldUpload()
    const { router, saves } = await fill(upload)
    const save = await screen.findByRole("button", { name: save_and_back })
    await userEvent.dblClick(save)
    await waitFor(() => {
      expect(saves).toEqual(CREATE)
    })
    // The form stays locked during the upload.
    expect(save).toBeDisabled()
    await userEvent.click(save)
    answer(Response.json(AUTHOR))
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/authors")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual(CREATE)
  })

  it.each([
    ["saved", () => Response.json(AUTHOR), hu.ra.notification.created],
    ["refused", corrupt, NOTICE],
  ])(
    "does not call back an editor who left before the image was %s",
    async (_what, response, notice) => {
      const { upload, answer } = heldUpload()
      const { router, saves } = await fill(upload)
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(save_and_back)
      await waitFor(() => {
        expect(saves).toEqual(CREATE)
      })
      await leave(router)
      answer(response())
      expect(await screen.findByText(new RegExp(notice))).toBeInTheDocument()
      expect(router.state.location.pathname).toBe(ELSEWHERE)
    }
  )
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
          {
            name: AUTHOR.name,
            description: null,
            image: AUTHOR.image,
            version: AUTHOR.version,
          },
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
          {
            name: AUTHOR.name,
            description: AUTHOR.description,
            image: null,
            version: AUTHOR.version,
          },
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

  it("does not call back an editor who left during the save", async () => {
    const { upload, answer } = heldUpload()
    const { router, saves } = mount("/admin/authors/7", undefined, upload)
    await nameInput()
    const file = new File(["x"], "kep.png", { type: "image/png" })
    await userEvent.upload(fileInput(), file)
    await click(save_and_back)
    await waitFor(() => {
      expect(saves).toHaveLength(1)
    })
    await leave(router)
    answer(Response.json(AUTHOR))
    expect(await screen.findByText("Módosítva")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe(ELSEWHERE)
  })

  it("offers „Törlés”, which the trash's own tests click", async () => {
    mount("/admin/authors/7")
    expect(
      await screen.findByRole("button", { name: hu.ra.action.delete })
    ).toBeInTheDocument()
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
            version: AUTHOR.version,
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
    const { description, image, version } = AUTHOR
    // Both based on the version that the upload answered (ADR 0064).
    const sent = { name: `${AUTHOR.name}!`, description, image, version }
    await waitFor(() => {
      expect(saves).toEqual([
        ["POST /authors/7/image", expect.any(File)],
        ["PUT /authors/7", sent],
        ["PUT /authors/7", sent],
      ])
    })
  })
})

describe("an author saved elsewhere meanwhile (ADR 0064)", () => {
  it("refuses the upload, keeps what was typed and chosen, and uploads it on purpose", async () => {
    const { saves, uploads } = mount(
      "/admin/authors/7",
      undefined,
      refusal(409, "record_changed")
    )
    await userEvent.type(await nameInput(), "!")
    const file = new File(["x"], "kep.png", { type: "image/png" })
    await userEvent.upload(fileInput(), file)
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await nameInput()).toHaveValue(`${AUTHOR.name}!`)
    expect(
      screen.getByRole("img", { name: hu.app.form.image.chosen })
    ).toBeInTheDocument()
    // Nothing is sent after the refused upload.
    expect(saves).toEqual([["POST /authors/7/image", expect.any(File)]])

    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(3)
    })
    // On purpose the upload only; the texts are based on what it stored.
    expect(saves.slice(1)).toEqual([
      ["POST /authors/7/image", expect.any(File)],
      [
        "PUT /authors/7",
        {
          name: `${AUTHOR.name}!`,
          description: AUTHOR.description,
          image: AUTHOR.image,
          version: AUTHOR.version,
        },
      ],
    ])
    expect(uploads).toEqual([
      { version: AUTHOR.version },
      { version: AUTHOR.version, overwrite: true },
    ])
    await waitFor(() => {
      expect(screen.queryByTestId("stale-save")).toBeNull()
    })
  })
})
