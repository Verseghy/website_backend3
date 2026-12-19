/**
 * The dish forms (parity DSH-01, DSH-02; SHR-07, SHR-09, SHR-18; ADR 0018
 * §4.1) in the whole admin over one `fetch` stub: a new dish is a soup until
 * another course is chosen, what each save sends, the history with its
 * courses named in Hungarian and a revert, the refusals at their inputs, a
 * save refused for a newer version, and „Törlés”. What every resource form
 * shares is tested with the labels (`labels/LabelForm.test.tsx`). The rules
 * are the server's (`tests/requests/admin_dishes_write.rs`, and
 * `e2e/dishes.spec.ts` against backend3).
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
import type { DishResponse } from "@/bindings/DishResponse"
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

/** An invented main dish. */
const DISH: DishResponse = {
  id: 7,
  name: "Rántott sajt",
  course: "main_dish",
  version: "2026-12-11T08:00:00.000001Z",
}

/** An invented account with `edit canteens`, as the secretary role has it. */
const ME: MeResponse = {
  pid: "0c6f1e2a-5b7d-4c93-8e21-3a4b5c6d7e8f",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit canteens"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { dishes: ["list", "show", "create", "edit", "history"] },
}

/** The two revisions of dish 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-11T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  revert_of: null,
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of dish 7's revisions: it was created as a soup, then renamed
 * and turned into {@link DISH}, a main dish.
 */
const REVISION_FIELDS: Readonly<Record<string, RevisionFieldsResponse>> = {
  "/dishes/7/revisions/1": {
    revision_no: 1,
    fields: [
      { name: "name", value: "Sajtleves", purged_ids: [] },
      { name: "course", value: "soup", purged_ids: [] },
    ],
  },
  "/dishes/7/revisions/2": {
    revision_no: 2,
    fields: [
      { name: "name", value: DISH.name, purged_ids: [] },
      { name: "course", value: DISH.course, purged_ids: [] },
    ],
  },
}

const { save_and_back, save_and_edit } = hu.app.form
const { fields } = hu.resources.dishes
const { dish_course } = hu.enums

/**
 * Mounts the admin at `entry` over a stub that answers {@link DISH} to every
 * read and save of a dish.
 *
 * @param entry - the initial path.
 * @param options - `refuse`: the answer to the first save, if it is refused;
 *   `me`: the signed-in account, {@link ME} by default.
 * @returns the memory router, the saves received so far, each as its method
 *   and path and its body, parsed (`null` for none, as a delete's), and the
 *   query client that ra-core caches its answers in.
 */
function mount(
  entry: string,
  { refuse, me = ME }: { refuse?: () => Response; me?: MeResponse } = {}
) {
  const saves: [string, unknown][] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (method !== "GET") {
      const isFirst = saves.length === 0
      const body = init?.body
      saves.push([
        `${method} ${path}`,
        body === undefined || body === null ? null : JSON.parse(String(body)),
      ])
      return isFirst && refuse !== undefined
        ? refuse()
        : Response.json(DISH, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/dishes/7":
        return Response.json(DISH)
      case "/dishes":
        return Response.json({ data: [DISH], total: 1 })
      // The history panel's reads, once it is opened.
      case "/dishes/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/dishes/7/revisions/1":
      case "/dishes/7/revisions/2":
        return Response.json(REVISION_FIELDS[path])
      case "/dishes/7/activity":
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
  return { router, saves, queryClient }
}

/** The name input, once the form is on screen. */
const nameInput = () => screen.findByRole("textbox", { name: /^Név/ })

/** The group of the course's radio buttons, once the form is on screen. */
const courseGroup = () =>
  screen.findByRole("radiogroup", { name: fields.course })

/**
 * The radio button of a course.
 *
 * @param name - its label.
 * @returns the button.
 */
const courseButton = (name: string) => screen.getByRole("radio", { name })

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

describe("creating a dish", () => {
  it("offers the three courses in the order of a meal, the soup chosen, and refuses an empty name without a request", async () => {
    const { saves } = mount("/admin/dishes/create")
    expect(
      await screen.findByRole("heading", { name: "Étel létrehozása" })
    ).toBeInTheDocument()
    expect(await nameInput()).toBeRequired()
    const group = await courseGroup()
    expect(group).toHaveAttribute("aria-required", "true")
    const radios = within(group).getAllByRole("radio")
    expect(
      [dish_course.soup, dish_course.main_dish, dish_course.dessert].map(
        (name) => radios.indexOf(courseButton(name))
      )
    ).toEqual([0, 1, 2])
    // backend1's form had the soup chosen on a new dish (DSH-02, SHR-08).
    expect(courseButton(dish_course.soup)).toBeChecked()
    expect(courseButton(dish_course.main_dish)).not.toBeChecked()
    expect(courseButton(dish_course.dessert)).not.toBeChecked()
    await click(save_and_back)
    // Only the name: the course has its default.
    await waitFor(async () => {
      expect(await nameInput()).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    expect(screen.getAllByText(hu.ra.validation.required)).toHaveLength(1)
    expect(saves).toEqual([])
  })

  it("saves a new dish as a soup when no other course is chosen", async () => {
    const { router, saves } = mount("/admin/dishes/create")
    await userEvent.type(await nameInput(), "Gulyásleves")
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/dishes")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      ["POST /dishes", { name: "Gulyásleves", course: "soup" }],
    ])
  })

  it("sends the name as typed and the chosen course, and goes back to the list", async () => {
    const { router, saves } = mount("/admin/dishes/create")
    await userEvent.type(await nameInput(), " Rántott sajt ")
    await userEvent.click(courseButton(dish_course.main_dish))
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/dishes")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      ["POST /dishes", { name: " Rántott sajt ", course: "main_dish" }],
    ])
  })
})

describe("editing a dish", () => {
  it("shows the stored name and course, and saves a new course with the version", async () => {
    const { saves } = mount("/admin/dishes/7")
    expect(await nameInput()).toHaveValue(DISH.name)
    expect(courseButton(dish_course.main_dish)).toBeChecked()
    await userEvent.click(courseButton(dish_course.dessert))
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /dishes/7",
          { name: DISH.name, course: "dessert", version: DISH.version },
        ],
      ])
    })
  })

  it("offers „Törlés”, which asks first and then moves the dish to the trash and opens the list (DSH-01)", async () => {
    const me: MeResponse = {
      ...ME,
      access: { dishes: [...(ME.access.dishes ?? []), "delete", "restore"] },
    }
    const { router, saves } = mount("/admin/dishes/7", { me })
    await nameInput()
    await click(hu.ra.action.delete)
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(hu.trash.delete.question.replace("%{name}", DISH.name))
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/dishes")
    })
    expect(saves).toEqual([["DELETE /dishes/7", null]])
    expect(
      await screen.findByText(
        hu.trash.delete.done.replace("%{name}", DISH.name)
      )
    ).toBeInTheDocument()
  })

  it("offers no „Törlés” to an account that may not delete dishes", async () => {
    const { queryClient } = mount("/admin/dishes/7")
    await nameInput()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })
})

describe("a dish's history", () => {
  it("names the courses in Hungarian, and fills the form from a revision for a revert", async () => {
    const { saves } = mount("/admin/dishes/7")
    expect(await nameInput()).toHaveValue(DISH.name)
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
        [`${fields.name}${compare.changed}`, "Sajtleves", DISH.name],
        [
          `${fields.course}${compare.changed}`,
          dish_course.soup,
          dish_course.main_dish,
        ],
      ])
    })
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await nameInput()).toHaveValue("Sajtleves")
    })
    expect(courseButton(dish_course.soup)).toBeChecked()
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /dishes/7",
          {
            name: "Sajtleves",
            course: "soup",
            revert_of: 1,
            version: DISH.version,
          },
        ],
      ])
    })
  })
})

describe("a refused dish", () => {
  it.each([
    [
      "a name that is too long",
      refusal(422, "field_too_long", "name", { max: 64 }),
      "Legfeljebb 64 karakter lehet.",
    ],
    [
      "a name of white space only",
      refusal(422, "field_required", "name"),
      hu.errors.field_required,
    ],
  ])("shows %s at the name", async (_what, refuse, message) => {
    const { router, saves } = mount("/admin/dishes/create", { refuse })
    await userEvent.type(await nameInput(), "Gulyásleves")
    await userEvent.click(courseButton(dish_course.soup))
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await nameInput()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    expect(router.state.location.pathname).toBe("/admin/dishes/create")
    expect(saves).toHaveLength(1)
  })

  it("shows a course that the server refuses at the course", async () => {
    const { saves } = mount("/admin/dishes/create", {
      refuse: refusal(422, "field_required", "course"),
    })
    await userEvent.type(await nameInput(), "Gulyásleves")
    await userEvent.click(courseButton(dish_course.soup))
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await courseGroup()).toHaveAccessibleDescription(
        expect.stringContaining(hu.errors.field_required)
      )
    })
    expect(saves).toHaveLength(1)
  })

  it("keeps what was typed when the dish was saved elsewhere meanwhile, and saves it on purpose (ADR 0064)", async () => {
    const { saves } = mount("/admin/dishes/7", {
      refuse: refusal(409, "record_changed"),
    })
    const name = await nameInput()
    await userEvent.clear(name)
    await userEvent.type(name, "Rántott karfiol")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const notice = await screen.findByTestId("stale-save")
    expect(notice).toHaveTextContent(hu.errors.record_changed)
    expect(await nameInput()).toHaveValue("Rántott karfiol")
    await userEvent.click(
      within(notice).getByRole("button", {
        name: hu.app.form.stale_save.overwrite,
      })
    )
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "PUT /dishes/7",
      expect.objectContaining({
        name: "Rántott karfiol",
        course: "main_dish",
        version: DISH.version,
        overwrite: true,
      }),
    ])
  })
})
