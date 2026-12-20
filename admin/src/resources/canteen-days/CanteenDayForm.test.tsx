/**
 * The single-day canteen form (parity CAN-02, CAN-03; SHR-07, SHR-18;
 * ADR 0018 §4.5) in the whole admin over one `fetch` stub: the required day
 * and the three slots, what each save sends (the slots in their order, an
 * empty one as `null`), a stored day of two dishes, the history with the
 * day in its Hungarian form and a revert that loads both fields, and the
 * refusals at their inputs: a taken day at the day, the count under the
 * slots and a repeated dish at its slot; and „Törlés” on the edit page
 * (CAN-01). What every resource form shares is
 * tested with the labels (`labels/LabelForm.test.tsx`), the dish picker itself
 * in `dishes/DishPicker.test.tsx`. The rules are the server's
 * (`tests/requests/admin_canteen_days_write.rs`, and
 * `e2e/canteen-day-form.spec.ts` against backend3).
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
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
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

import { canteenDayRepresentation } from "./CanteenDayForm"

/** The version of every invented dish. */
const DISH_VERSION = "2026-12-01T08:00:00Z"

/** Invented dishes: a soup, three main dishes and a dessert. */
const DISHES: readonly DishResponse[] = [
  { id: 3, name: "Gulyásleves", course: "soup", version: DISH_VERSION },
  { id: 8, name: "Rántott sajt", course: "main_dish", version: DISH_VERSION },
  { id: 9, name: "Palacsinta", course: "dessert", version: DISH_VERSION },
  {
    id: 11,
    name: "Rakott krumpli",
    course: "main_dish",
    version: DISH_VERSION,
  },
  {
    id: 12,
    name: "Lencsefőzelék",
    course: "main_dish",
    version: DISH_VERSION,
  },
]

/** The courses in the order of a meal, which the picker's groups keep. */
const MEAL: readonly DishCourse[] = ["soup", "main_dish", "dessert"]

/**
 * What the dish picker's stub answers, as the server would for
 * {@link DISHES}: the dishes whose name contains the term, grouped by
 * course with the slot's course first, each used on as many days as its id.
 *
 * @param query - the picker's query, `q` and `course`.
 * @returns the answer.
 */
function pickerAnswer(query: URLSearchParams): DishPickerResponse {
  const term = (query.get("q") ?? "").trim().toLowerCase()
  const slot = query.get("course")
  const order = [
    ...MEAL.filter((course) => course === slot),
    ...MEAL.filter((course) => course !== slot),
  ]
  return {
    groups: order
      .map((course) => ({
        course,
        dishes: DISHES.filter(
          (dish) =>
            dish.course === course && dish.name.toLowerCase().includes(term)
        ).map(({ id, name }) => ({
          id,
          name,
          days: id,
          last_used: null,
          // The server compares without regard to accents too; these names
          // differ in case at most.
          exact: term !== "" && name.toLowerCase() === term,
        })),
      }))
      .filter(({ dishes }) => dishes.length > 0),
  }
}

/**
 * An invented canteen day: the dessert stands in the first slot, so the
 * slots' order is neither the courses' nor the ids'.
 */
const DAY: CanteenDayResponse = {
  id: 7,
  date: "2026-09-01",
  weekday: "tuesday",
  dishes: [
    { id: 3, name: "Gulyásleves", course: "soup" },
    { id: 8, name: "Rántott sajt", course: "main_dish" },
    { id: 9, name: "Palacsinta", course: "dessert" },
  ],
  dish_ids: [9, 3, 8],
  version: "2026-12-11T08:00:00.000001Z",
}

/** An invented account with `edit canteens`, as the secretary role has it. */
const ME: MeResponse = {
  pid: "3f1c9e2a-7b5d-4a86-9c13-2e4f6a8b0d1c",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit canteens"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    canteen_days: ["list", "show", "create", "edit", "history"],
    dishes: ["list", "show", "create", "edit", "history"],
  },
}

/** The two revisions of day 7, newest first. */
const REVISIONS: readonly RevisionResponse[] = [2, 1].map((revision_no) => ({
  revision_no,
  created_at: "2026-12-11T08:00:00Z",
  reason: revision_no === 1 ? "create" : "update",
  revert_of: null,
  actor: { kind: "user", name: ME.name, active: true },
}))

/**
 * The fields of day 7's revisions: it was created a day earlier with two
 * dishes, the second of which has been purged since, and then became
 * {@link DAY}.
 */
const REVISION_FIELDS: Readonly<Record<string, RevisionFieldsResponse>> = {
  "/canteen-days/7/revisions/1": {
    revision_no: 1,
    fields: [
      { name: "date", value: "2026-08-31", purged_ids: [] },
      { name: "dish_ids", value: [11, 12, 3], purged_ids: [12] },
    ],
  },
  "/canteen-days/7/revisions/2": {
    revision_no: 2,
    fields: [
      { name: "date", value: DAY.date, purged_ids: [] },
      { name: "dish_ids", value: DAY.dish_ids, purged_ids: [] },
    ],
  },
}

const { save_and_back, save_and_edit } = hu.app.form
const { picker } = hu.app.form
const { fields, help, slots } = hu.resources.canteen_days

/**
 * Mounts the admin at `entry` over a stub that answers {@link DAY} to every
 * read and save of a day, and {@link DISHES} to the slots' reads.
 *
 * @param entry - the initial path.
 * @param options - `day`: the stored day; `refuse`: the answer to the first
 *   save, if it is refused; `me`: the signed-in account, {@link ME} by
 *   default.
 * @returns the memory router, the saves received so far, each as its method
 *   and path and its body, parsed (`null` for none, as a delete's), and the
 *   query client that ra-core caches its answers in.
 */
function mount(
  entry: string,
  {
    day = DAY,
    refuse,
    me = ME,
  }: { day?: CanteenDayResponse; refuse?: () => Response; me?: MeResponse } = {}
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
        : Response.json(day, { status: method === "POST" ? 201 : 200 })
    }
    switch (path) {
      case "/auth/me":
        return Response.json(me)
      case "/canteen-days/7":
        return Response.json(day)
      case "/canteen-days":
        return Response.json({ data: [day], total: 1 })
      case "/dishes/picker":
        return Response.json(pickerAnswer(url.searchParams))
      case "/dishes": {
        // The slots' names (`getMany`, by id).
        const ids = url.searchParams.getAll("id").map(Number)
        const data =
          ids.length === 0
            ? DISHES
            : DISHES.filter(({ id }) => ids.includes(id))
        return Response.json({ data, total: data.length })
      }
      // The history panel's reads, once it is opened.
      case "/canteen-days/7/revisions":
        return Response.json({ data: REVISIONS, total: REVISIONS.length })
      case "/canteen-days/7/revisions/1":
      case "/canteen-days/7/revisions/2":
        return Response.json(REVISION_FIELDS[path])
      case "/canteen-days/7/activity":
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

/** The day's input, once the form is on screen. */
const dateInput = () => screen.findByRole("textbox", { name: /^Dátum/ })

/** The group of the three slots, once the form is on screen. */
const slotGroup = () =>
  screen.findByRole("group", { name: new RegExp(`^${fields.dish_ids}`) })

/** The labels of the slots, in their order. */
const SLOT_LABELS = [slots.first, slots.second, slots.third] as const

/**
 * The button of a slot.
 *
 * @param slot - the slot's index, 0 to 2.
 * @returns the button, which says „Kiválasztás” on an empty slot and
 *   „Csere” on a filled one.
 */
const slotButton = (slot: 0 | 1 | 2) =>
  screen.getByRole("button", {
    name: new RegExp(
      `^${SLOT_LABELS[slot]} (${picker.choose}|${picker.replace})$`
    ),
  })

/**
 * The dish that a slot shows.
 *
 * @param slot - the slot's index, 0 to 2.
 * @returns its name, or `undefined` for an empty slot.
 */
const slotDish = (slot: 0 | 1 | 2) => {
  const field = slotButton(slot).closest('[role="group"]')
  return field?.querySelector("li")?.textContent ?? undefined
}

/**
 * Fills a slot with a dish through its picker.
 *
 * @param slot - the slot's index, 0 to 2.
 * @param name - the dish's name.
 */
async function choose(slot: 0 | 1 | 2, name: string): Promise<void> {
  await userEvent.click(slotButton(slot))
  // The option names the dish and how often it is used.
  await userEvent.click(
    await screen.findByRole("option", { name: new RegExp(`^${name} `) })
  )
  await waitFor(() => {
    expect(slotDish(slot)).toBe(name)
  })
}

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

describe("canteenDayRepresentation", () => {
  it("names a day by its day in the Hungarian form", () => {
    expect(canteenDayRepresentation(DAY)).toBe("2026. 09. 01.")
    expect(canteenDayRepresentation({ id: 7 })).toBe("")
  })
})

describe("creating a canteen day", () => {
  it("marks the day and the dishes as required, offers three empty slots, and refuses an empty day without a request", async () => {
    const { saves } = mount("/admin/canteen_days/create")
    expect(
      await screen.findByRole("heading", { name: "Menzanap létrehozása" })
    ).toBeInTheDocument()
    expect(await dateInput()).toBeRequired()
    expect(await dateInput()).toHaveAccessibleDescription(help.date)
    const group = await slotGroup()
    // The buttons take no aria-required, so the heading's marker and the
    // help text say it.
    expect(group).toHaveAccessibleName(fields.dish_ids)
    expect(within(group).getAllByText("*")).toHaveLength(1)
    expect(group).toHaveAccessibleDescription(help.dish_ids)
    for (const slot of [0, 1, 2] as const) {
      expect(slotButton(slot)).toHaveAccessibleName(
        `${SLOT_LABELS[slot]} ${picker.choose}`
      )
      expect(slotDish(slot)).toBeUndefined()
    }
    await click(save_and_back)
    await waitFor(async () => {
      expect(await dateInput()).toHaveAccessibleDescription(
        expect.stringContaining(hu.ra.validation.required)
      )
    })
    // The number of dishes is the server's rule alone.
    expect(screen.getAllByText(hu.ra.validation.required)).toHaveLength(1)
    expect(saves).toEqual([])
  })

  it("sends the day and the slots in their order, an empty slot as null, and goes back to the list", async () => {
    const { router, saves } = mount("/admin/canteen_days/create")
    await userEvent.type(await dateInput(), "2026. 9. 1.")
    await slotGroup()
    await choose(0, "Palacsinta")
    await choose(2, "Gulyásleves")
    expect(slotButton(0)).toHaveAccessibleName(
      `${slots.first} ${picker.replace}`
    )
    await click(save_and_back)
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/canteen_days")
    }, AFTER_NAVIGATION)
    expect(saves).toEqual([
      ["POST /canteen-days", { date: "2026-09-01", dish_ids: [9, null, 3] }],
    ])
  })
  it("opens each empty slot's dish picker on its own course, in the order of a meal", async () => {
    mount("/admin/canteen_days/create")
    await slotGroup()
    const own: readonly [0 | 1 | 2, DishCourse][] = [
      [0, "soup"],
      [1, "main_dish"],
      [2, "dessert"],
    ]
    for (const [slot, course] of own) {
      await userEvent.click(slotButton(slot))
      const name = hu.enums.dish_course[course]
      expect(await screen.findByRole("radio", { name })).toBeChecked()
      // The slot's course heads the list.
      await waitFor(() => {
        expect(
          within(screen.getByRole("listbox")).getAllByRole("group")[0]
        ).toHaveAccessibleName(name)
      })
      await userEvent.keyboard("{Escape}")
      await waitFor(() => {
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument()
      })
    }
  })
})

describe("editing a canteen day", () => {
  it("shows the stored day and its dishes in their slots, and saves a new order with the version", async () => {
    const { saves } = mount("/admin/canteen_days/7")
    expect(
      await screen.findByRole("heading", {
        name: "Menzanap szerkesztése: 2026. 09. 01.",
      })
    ).toBeInTheDocument()
    expect(await dateInput()).toHaveValue("2026. 09. 01.")
    await waitFor(() => {
      expect([slotDish(0), slotDish(1), slotDish(2)]).toEqual([
        "Palacsinta",
        "Gulyásleves",
        "Rántott sajt",
      ])
    })
    await choose(0, "Gulyásleves")
    await choose(1, "Palacsinta")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /canteen-days/7",
          { date: DAY.date, dish_ids: [3, 9, 8], version: DAY.version },
        ],
      ])
    })
  })

  it("shows a day of two dishes with an empty third slot, which a taken-off dish joins", async () => {
    const { saves } = mount("/admin/canteen_days/7", {
      day: {
        ...DAY,
        dishes: DAY.dishes.slice(0, 2),
        dish_ids: [8, 3],
      },
    })
    await waitFor(() => {
      expect([slotDish(0), slotDish(1), slotDish(2)]).toEqual([
        "Rántott sajt",
        "Gulyásleves",
        undefined,
      ])
    })
    await userEvent.click(
      screen.getByRole("button", {
        name: hu.app.form.picker.remove.replace("%{name}", "Rántott sajt"),
      })
    )
    expect(slotDish(0)).toBeUndefined()
    await click(save_and_edit)
    // The emptied slot stays where it is; the server closes the gap.
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /canteen-days/7",
          { date: DAY.date, dish_ids: [null, 3, null], version: DAY.version },
        ],
      ])
    })
  })

  it("offers „Törlés”, which asks with the day and then moves it to the trash and opens the list (CAN-01)", async () => {
    const me: MeResponse = {
      ...ME,
      access: {
        ...ME.access,
        canteen_days: [...(ME.access.canteen_days ?? []), "delete", "restore"],
      },
    }
    const { router, saves } = mount("/admin/canteen_days/7", { me })
    await dateInput()
    await click(hu.ra.action.delete)
    const dialog = within(await screen.findByRole("dialog"))
    expect(
      dialog.getByText(
        hu.trash.delete.question.replace("%{name}", "2026. 09. 01.")
      )
    ).toBeInTheDocument()
    expect(saves).toEqual([])
    await userEvent.click(
      dialog.getByRole("button", { name: hu.ra.action.delete })
    )
    await waitFor(() => {
      expect(router.state.location.pathname).toBe("/admin/canteen_days")
    })
    expect(saves).toEqual([["DELETE /canteen-days/7", null]])
    expect(
      await screen.findByText(
        hu.trash.delete.done.replace("%{name}", "2026. 09. 01.")
      )
    ).toBeInTheDocument()
  })

  it("offers no „Törlés” to an account that may not delete canteen days", async () => {
    const { queryClient } = mount("/admin/canteen_days/7")
    await dateInput()
    // A missing button proves nothing until the questions have their answers.
    await accessChecksAnswered(queryClient)
    expect(
      screen.queryByRole("button", { name: hu.ra.action.delete })
    ).toBeNull()
  })
})

describe("a canteen day's history", () => {
  it("shows the day in its Hungarian form, and fills both fields from a revision for a revert", async () => {
    const { saves } = mount("/admin/canteen_days/7")
    expect(await dateInput()).toHaveValue("2026. 09. 01.")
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
        [`${fields.date}${compare.changed}`, "2026. 08. 31.", "2026. 09. 01."],
        [`${fields.dish_ids}${compare.changed}`, "11, 12, 3", "9, 3, 8"],
      ])
    })
    await click("Visszaállítás erre a változatra: 1. változat")
    await waitFor(async () => {
      expect(await dateInput()).toHaveValue("2026. 08. 31.")
    })
    // The purged dish is gone from its slot, and the others close up.
    await waitFor(() => {
      expect([slotDish(0), slotDish(1), slotDish(2)]).toEqual([
        "Rakott krumpli",
        "Gulyásleves",
        undefined,
      ])
    })
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toEqual([
        [
          "PUT /canteen-days/7",
          {
            date: "2026-08-31",
            dish_ids: [11, 3, null],
            revert_of: 1,
            version: DAY.version,
          },
        ],
      ])
    })
  })
})

describe("a refused canteen day", () => {
  it("shows a day that another day has at the day", async () => {
    const { router, saves } = mount("/admin/canteen_days/create", {
      refuse: refusal(409, "canteen.date_taken", "date"),
    })
    await userEvent.type(await dateInput(), "2026. 9. 1.")
    await slotGroup()
    await choose(0, "Gulyásleves")
    await choose(1, "Rántott sajt")
    // ra-core logs the rejected save, which the test setup would fail for.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_back)
    await waitFor(async () => {
      expect(await dateInput()).toHaveAccessibleDescription(
        expect.stringContaining(hu.errors["canteen.date_taken"])
      )
    })
    expect(router.state.location.pathname).toBe("/admin/canteen_days/create")
    expect(saves).toHaveLength(1)
  })

  it("shows the count under the slots, and a later save clears it", async () => {
    const { saves } = mount("/admin/canteen_days/create", {
      refuse: refusal(422, "canteen.dish_count", "dish_ids"),
    })
    await userEvent.type(await dateInput(), "2026. 9. 1.")
    await slotGroup()
    await choose(0, "Gulyásleves")
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    await click(save_and_edit)
    const message = hu.errors["canteen.dish_count"]
    await waitFor(async () => {
      expect(await slotGroup()).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    })
    // The group's refusal is not a slot's.
    for (const slot of [0, 1, 2] as const) {
      expect(slotButton(slot)).not.toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
    }
    await choose(1, "Rántott sajt")
    await click(save_and_edit)
    await waitFor(() => {
      expect(saves).toHaveLength(2)
    })
    expect(saves[1]).toEqual([
      "POST /canteen-days",
      { date: "2026-09-01", dish_ids: [3, 8, null] },
    ])
  })

  it.each([
    [
      "a dish repeated in a later slot",
      refusal(422, "canteen.dish_repeated", "dish_ids.1"),
      hu.errors["canteen.dish_repeated"],
    ],
    [
      "a dish that went to the trash",
      refusal(422, "field_unavailable_record", "dish_ids.1"),
      hu.errors.field_unavailable_record,
    ],
  ])(
    "shows %s at its slot, and a later save clears it",
    async (_what, refuse, message) => {
      const { saves } = mount("/admin/canteen_days/create", { refuse })
      await userEvent.type(await dateInput(), "2026. 9. 1.")
      await slotGroup()
      await choose(0, "Gulyásleves")
      await choose(1, "Rántott sajt")
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      await click(save_and_edit)
      await waitFor(() => {
        expect(slotButton(1)).toHaveAccessibleDescription(
          expect.stringContaining(message)
        )
      })
      expect(slotButton(0)).not.toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
      expect(await slotGroup()).not.toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
      await choose(1, "Palacsinta")
      await click(save_and_edit)
      await waitFor(() => {
        expect(saves).toHaveLength(2)
      })
      expect(saves[1]).toEqual([
        "POST /canteen-days",
        { date: "2026-09-01", dish_ids: [3, 9, null] },
      ])
    }
  )
})
