/**
 * „Új étel” of the dish picker while the session ends (parity CAN-03; ADR 0018
 * §4.3; ADR 0006, "Follow-up work"), in the two forms that have slots: the
 * single-day form and the week editor „Heti étlap”, each in the whole admin
 * over one `fetch` stub. It plays the admin API with a session that the test
 * ends and with an inline create that stores its dish, so a name is refused
 * when a dish of the course has it already.
 *
 * What the tests hold on to: a create that meets the ended session waits for
 * the in-place sign-in and then makes the dish; one that is answered late
 * changes only its own slot, also when another slot's is answered at the same
 * moment; of two dishes that were made for one slot, the slot ends with the one
 * that was asked for last; a dish that was asked for twice is made once, and
 * the refusal of the other request leads to it; and a sign-out leaves nothing
 * in the slot.
 *
 * No test waits for time: {@link FakeApi.hold} keeps an answer back until the
 * test lets it go. The picker alone, over a stub data provider, is tested in
 * `DishPicker.test.tsx`; which names are the same is the server's rule
 * (`tests/requests/admin_dish_picker.rs`).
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
import type { CanteenDayRequest } from "@/bindings/CanteenDayRequest"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { refusal } from "@/test/labels-admin"
import { held, settled } from "@/test/saved-form"

const PASSWORD = "helyes jelszó"
const VERSION = "2026-12-11T08:00:00Z"

/** The name that the editor types for the new dish. */
const NEW_DISH = "Lecsó"

/** The same name with a slip, which the editor corrects. */
const MISTYPED = "Lecsóó"

/** The name of another new dish, for another slot. */
const OTHER_DISH = "Tökfőzelék"

const CREATE = "POST /dishes/picker"
const PICKER = "GET /dishes/picker"

const { picker, save_and_edit } = hu.app.form
const own = hu.resources.dishes.picker
const { fields, slots } = hu.resources.canteen_days

/** What „Új étel” says for a name. */
const offer = (name: string) => own.create.replace("%{name}", name)

/** What it says for {@link NEW_DISH}. */
const OFFER = offer(NEW_DISH)

/** An invented account with `edit canteens`. */
const ME: MeResponse = {
  pid: "5d2b8f16-0c7e-4a93-b1d4-6e8a0c2f4b7d",
  name: "Próba Titkár",
  email: "titkar@example.test",
  scope: "admin",
  roles: ["secretary"],
  permissions: ["edit canteens"],
  is_admin: false,
  totp_enabled: false,
  version: VERSION,
  access: {
    canteen_weeks: ["list", "edit"],
    canteen_days: ["list", "show", "create", "edit"],
    dishes: ["list", "show", "create", "edit"],
  },
}

/** The dishes that are stored when a test starts. */
const STORED: readonly DishResponse[] = [
  { id: 3, name: "Gulyásleves", course: "soup", version: VERSION },
  { id: 9, name: "Palacsinta", course: "dessert", version: VERSION },
]

/** The id that the first new dish gets. */
const NEW_ID = 10

/** The stored day: a soup in its first slot, and two empty slots. */
const DAY: CanteenDayResponse = {
  id: 7,
  date: "2026-12-28",
  weekday: "monday",
  dishes: [{ id: 3, name: "Gulyásleves", course: "soup" }],
  dish_ids: [3],
  version: VERSION,
}

/** Its week, in which no other day has a menu. */
const WEEK: CanteenWeekResponse = {
  iso_year: 2026,
  iso_week: 53,
  weekdays: [
    { date: "2026-12-28", weekday: "monday", day: DAY },
    { date: "2026-12-29", weekday: "tuesday", day: null },
    { date: "2026-12-30", weekday: "wednesday", day: null },
    { date: "2026-12-31", weekday: "thursday", day: null },
    { date: "2027-01-01", weekday: "friday", day: null },
  ],
  weekend: [],
  previous: null,
  next: null,
}

/** The admin API with one session, one canteen day and its dishes. */
class FakeApi {
  /** Whether the browser's cookie holds a valid session. */
  signedIn = true
  /** The stored dishes, which an inline create adds to. */
  readonly dishes: DishResponse[] = [...STORED]
  /** Every request so far, as its method and its path below the API. */
  readonly log: string[] = []
  /** The parsed bodies of the saves of the day or of the week. */
  readonly saves: unknown[] = []
  private readonly held = new Map<string, Promise<Response | undefined>>()

  /** The `fetch` stub that both providers call. */
  readonly fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const request = `${init?.method ?? "GET"} ${path}`
    this.log.push(request)
    const answer = this.held.get(request)
    this.held.delete(request)
    return (
      (await answer) ??
      this.respond(request, url.searchParams, String(init?.body))
    )
  })

  /**
   * Holds the next request of its kind before the server reads it.
   *
   * @param request - its method and path.
   * @returns what lets it go on, or answers it in the server's place.
   */
  hold(request: string): (answer?: Response) => Promise<void> {
    const { promise, letGo } = held<Response | undefined>()
    this.held.set(request, promise)
    return (answer) =>
      act(async () => {
        letGo(answer)
        await promise
      })
  }

  /**
   * How many requests of one kind were sent.
   *
   * @param request - its method and path.
   * @returns the count.
   */
  count(request: string): number {
    return this.log.filter((entry) => entry === request).length
  }

  /** The ids of the dishes that were made since the start. */
  newDishes(): readonly number[] {
    return this.dishes.slice(STORED.length).map(({ id }) => id)
  }

  /**
   * Lets a held request reach the server, whose answer the test lets go later.
   *
   * @param request - its method and path.
   * @param body - its body.
   * @returns the answer.
   */
  answerNow(request: string, body: string): Response {
    return this.respond(request, new URLSearchParams(), body)
  }

  /**
   * The answer of the server as it is now.
   *
   * @param request - the method and path.
   * @param query - the query.
   * @param body - the body as sent.
   * @returns the response.
   */
  private respond(
    request: string,
    query: URLSearchParams,
    body: string
  ): Response {
    if (request === "POST /auth/login") {
      this.signedIn = true
      return Response.json({ step: "done" })
    }
    if (!this.signedIn) {
      return refusal(401, "unauthorized")()
    }
    switch (request) {
      case "GET /auth/me":
        return Response.json(ME)
      case "GET /canteen-days/7":
        return Response.json(DAY)
      case "GET /canteen-weeks/2026/53":
        return Response.json(WEEK)
      case "PUT /canteen-days/7": {
        const saved = JSON.parse(body) as CanteenDayRequest
        this.saves.push(saved.dish_ids)
        return Response.json(this.day(saved.dish_ids))
      }
      case "PUT /canteen-weeks/2026/53": {
        const saved = JSON.parse(body) as CanteenWeekRequest
        const ids = saved.days[0]?.dish_ids ?? []
        this.saves.push(ids)
        return Response.json({
          ...WEEK,
          weekdays: WEEK.weekdays.map((row, index) =>
            index === 0 ? { ...row, day: this.day(ids) } : row
          ),
        })
      }
      case "GET /dishes": {
        // The slots' names (`getMany`, by id).
        const ids = query.getAll("id").map(Number)
        const data = this.dishes.filter(({ id }) => ids.includes(id))
        return Response.json({ data, total: data.length })
      }
      case PICKER:
        return Response.json(this.offered(query.get("q") ?? ""))
      case CREATE:
        return this.create(
          JSON.parse(body) as { name: string; course: DishCourse }
        )
      default:
        throw new Error(`unexpected request: ${request}`)
    }
  }

  /** The stored day with other dishes. */
  private day(ids: readonly (number | null)[]): CanteenDayResponse {
    const dishes = ids.flatMap((id) =>
      this.dishes.filter((dish) => dish.id === id)
    )
    return {
      ...DAY,
      dishes: dishes.map(({ id, name, course }) => ({ id, name, course })),
      dish_ids: dishes.map(({ id }) => id),
    }
  }

  /** What the picker offers for a term. */
  private offered(term: string): DishPickerResponse {
    const found = this.dishes.filter(({ name }) => name.includes(term))
    return {
      groups: [...new Set(found.map(({ course }) => course))].map((course) => ({
        course,
        dishes: found
          .filter((dish) => dish.course === course)
          .map(({ id, name }) => ({
            id,
            name,
            days: 1,
            last_used: null,
            exact: name === term,
          })),
      })),
    }
  }

  /** The inline create, which refuses a name that the course has. */
  private create({ name, course }: { name: string; course: DishCourse }) {
    const taken = this.dishes.find(
      (dish) => dish.name === name && dish.course === course
    )
    if (taken !== undefined) {
      return refusal(409, "dish.name_taken", "name", {
        id: taken.id,
        name: taken.name,
      })()
    }
    const dish = {
      id: NEW_ID + this.dishes.length - STORED.length,
      name,
      course,
      version: VERSION,
    }
    this.dishes.push(dish)
    return Response.json(dish, { status: 201 })
  }
}

/** The two forms with dish slots, on the stored day. */
const FORMS = [
  {
    where: "the single-day form",
    at: "/admin/canteen_days/7",
    group: new RegExp(`^${fields.dish_ids}`),
    save: save_and_edit,
  },
  {
    where: "the week editor",
    at: "/admin/canteen_weeks/2026/53",
    group: /2026\. 12\. 28\./,
    save: hu.ra.action.save,
  },
] as const

/** The day's group of slots in either form. */
let day: HTMLElement

/**
 * Mounts the admin at a form of the stored day, and waits for its slots.
 *
 * @param form - the form.
 * @returns the fake API and the memory router.
 */
async function mount({ at, group }: (typeof FORMS)[number]) {
  const api = new FakeApi()
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = {
    apiBaseUrl: "/api/admin",
    fetch: api.fetch,
    sessionExpiry,
  }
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
    // The sign-in page is a step back, as after a sign-in on it.
    { initialEntries: ["/admin/login", at] }
  )
  render(<RouterProvider router={router} />)
  day = await screen.findByRole("group", { name: group })
  await within(day).findByText("Gulyásleves")
  return { api, router }
}

/** A slot's index: the second and the third are empty at the start. */
type Slot = 0 | 1 | 2

/** The button of a slot, also behind the in-place sign-in. */
const slotButton = (slot: Slot) =>
  within(day).getByRole("button", {
    hidden: true,
    name: new RegExp(
      `^${[slots.first, slots.second, slots.third][slot]} (${picker.choose}|${picker.replace})$`
    ),
  })

/** What each slot shows, `undefined` for an empty one. */
const shownDishes = () =>
  ([0, 1, 2] as const).map(
    (slot) =>
      slotButton(slot).closest('[data-slot="form-item"]')?.querySelector("li")
        ?.textContent
  )

/** The search box of the open popup. */
const searchBox = () => screen.findByRole("combobox", { name: picker.search })

/** Types a new dish's name into the popup of a slot, until it is offered. */
async function typeNewDish(slot: Slot, name = NEW_DISH): Promise<void> {
  await userEvent.click(slotButton(slot))
  await userEvent.type(await searchBox(), name)
  await screen.findByRole("option", { name: offer(name) })
}

/** Closes the open search with Escape, and waits until it is gone. */
async function closeSearch(): Promise<void> {
  await userEvent.keyboard("{Escape}")
  await waitFor(() => {
    expect(screen.queryByRole("combobox")).toBeNull()
  })
}

/** Picks the stored dessert into a slot. */
async function pickDessert(slot: Slot): Promise<void> {
  await userEvent.click(slotButton(slot))
  await userEvent.click(
    await screen.findByRole("option", { name: /^Palacsinta/ })
  )
}

/** The in-place sign-in, once it is open. */
const signInDialog = () =>
  screen.findByRole("dialog", { name: hu.auth.session_expired.title })

/** Signs in again in the open in-place sign-in. */
async function signInAgain(): Promise<void> {
  const dialog = await signInDialog()
  await userEvent.type(within(dialog).getByLabelText("Jelszó"), PASSWORD)
  await userEvent.click(
    within(dialog).getByRole("button", { name: "Bejelentkezés" })
  )
  await waitFor(() => {
    expect(dialog).not.toBeInTheDocument()
  })
}

/** Waits until a request of one kind has been sent this many times. */
const sent = (api: FakeApi, request: string, times: number) =>
  waitFor(() => {
    expect(api.count(request)).toBe(times)
  })

beforeEach(() => {
  localStorage.clear()
  toast.dismiss()
})

describe.each(FORMS)("„Új étel” in $where", (form) => {
  const { save } = form

  it("waits for the in-place sign-in with the typed name, and then makes the dish, which the form saves", async () => {
    const { api } = await mount(form)
    await typeNewDish(1)
    api.signedIn = false
    await userEvent.keyboard("{Enter}")
    await signInDialog()
    expect(shownDishes()).toEqual(["Gulyásleves", undefined, undefined])
    expect(
      screen.getByRole("combobox", { name: picker.search, hidden: true })
    ).toHaveValue(NEW_DISH)
    expect(api.newDishes()).toEqual([])

    await signInAgain()
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    })
    expect(api.count(CREATE)).toBe(2)
    expect(api.newDishes()).toEqual([NEW_ID])
    await waitFor(() => {
      expect(screen.queryByRole("combobox")).toBeNull()
    })
    await userEvent.click(screen.getByRole("button", { name: save }))
    await waitFor(() => {
      expect(api.saves).toEqual([[3, NEW_ID, null]])
    })
  })

  it("answered after the editor went on, puts the dish into its slot and keeps the dish of another", async () => {
    const { api } = await mount(form)
    await typeNewDish(1)
    api.signedIn = false
    await userEvent.keyboard("{Enter}")
    await signInDialog()
    const letCreateGo = api.hold(CREATE)
    await signInAgain()
    await sent(api, CREATE, 2)

    await closeSearch()
    await pickDessert(2)
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", undefined, "Palacsinta"])
    })
    await letCreateGo()
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, "Palacsinta"])
    })
    await userEvent.click(screen.getByRole("button", { name: save }))
    await waitFor(() => {
      expect(api.saves).toEqual([[3, NEW_ID, 9]])
    })
  })

  it("fills both slots when their creates wait for one in-place sign-in", async () => {
    // ra-core logs the search's read that the closing popup ends.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = await mount(form)
    await typeNewDish(1)
    const letFirstGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 1)
    await closeSearch()
    await typeNewDish(2, OTHER_DISH)
    const letSecondGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 2)

    // Both are sent again together, and answered before the form renders.
    api.signedIn = false
    await letFirstGo(refusal(401, "unauthorized")())
    await letSecondGo(refusal(401, "unauthorized")())
    await signInAgain()
    await sent(api, CREATE, 4)
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, OTHER_DISH])
    })
    await userEvent.click(screen.getByRole("button", { name: save }))
    await waitFor(() => {
      expect(api.saves).toEqual([[3, NEW_ID, NEW_ID + 1]])
    })
  })

  it.each([
    { popup: "still open", isClosed: false },
    { popup: "closed meanwhile", isClosed: true },
  ])(
    "ends with the corrected dish when the mistyped one is answered before it, with the popup $popup",
    async ({ isClosed }) => {
      // ra-core logs the search's read that the closing popup ends.
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const { api } = await mount(form)
      await typeNewDish(1, MISTYPED)
      const letFirstGo = api.hold(CREATE)
      await userEvent.keyboard("{Enter}")
      await sent(api, CREATE, 1)
      await closeSearch()
      await typeNewDish(1)
      const letSecondGo = api.hold(CREATE)
      await userEvent.keyboard("{Enter}")
      await sent(api, CREATE, 2)
      if (isClosed) {
        await closeSearch()
      }

      await letFirstGo()
      await waitFor(() => {
        expect(shownDishes()).toEqual(["Gulyásleves", MISTYPED, undefined])
      })
      await letSecondGo()
      await waitFor(() => {
        expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
      })
      await waitFor(() => {
        expect(screen.queryByRole("combobox")).toBeNull()
      })
      await userEvent.click(screen.getByRole("button", { name: save }))
      await waitFor(() => {
        expect(api.saves).toEqual([[3, NEW_ID + 1, null]])
      })
    }
  )

  it("leaves the dish that a save moved into its slot meanwhile", async () => {
    const { api } = await mount(form)
    await pickDessert(2)
    await typeNewDish(1)
    const letCreateGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 1)
    await closeSearch()
    // The server closes the gap, and the form shows the day as it is stored.
    await userEvent.click(screen.getByRole("button", { name: save }))
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", "Palacsinta", undefined])
    })
    expect(api.saves).toEqual([[3, null, 9]])

    await letCreateGo()
    await waitFor(() => {
      expect(api.newDishes()).toEqual([NEW_ID])
    })
    await settled()
    expect(shownDishes()).toEqual(["Gulyásleves", "Palacsinta", undefined])
  })

  it("makes one dish when it is pressed again after the sign-in, while the first request is still under way", async () => {
    const { api } = await mount(form)
    await typeNewDish(1)
    const letCreateGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 1)
    // The session ends, which the search's next read finds.
    api.signedIn = false
    await userEvent.type(await searchBox(), "!")
    await signInAgain()
    await userEvent.type(await searchBox(), "{Backspace}")
    await userEvent.click(await screen.findByRole("option", { name: OFFER }))
    await userEvent.keyboard("{Enter}")
    expect(api.count(CREATE)).toBe(1)

    // The first request carried the cookie of the ended session.
    await letCreateGo(refusal(401, "unauthorized")())
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    })
    expect(api.count(CREATE)).toBe(2)
    expect(api.newDishes()).toEqual([NEW_ID])
  })

  it("leads to the dish that the first request made, when it is sent again from a search that was opened again", async () => {
    // ra-core logs the refused create.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = await mount(form)
    await typeNewDish(1)
    const letCreateGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 1)
    await closeSearch()
    api.signedIn = false
    await userEvent.click(slotButton(1))
    await signInAgain()
    await userEvent.type(await searchBox(), NEW_DISH)
    await screen.findByRole("option", { name: OFFER })

    // The first request reaches the server, and its answer is still away.
    const answer = api.answerNow(
      CREATE,
      JSON.stringify({ name: NEW_DISH, course: "main_dish" })
    )
    await userEvent.keyboard("{Enter}")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      hu.errors["dish.name_taken"].replace("%{name}", NEW_DISH)
    )
    expect(shownDishes()).toEqual(["Gulyásleves", undefined, undefined])
    await screen.findByRole("option", {
      name: own.existing.replace("%{name}", NEW_DISH),
    })
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    })

    await letCreateGo(answer)
    await settled()
    expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    expect(api.newDishes()).toEqual([NEW_ID])
    await userEvent.click(screen.getByRole("button", { name: save }))
    await waitFor(() => {
      expect(api.saves).toEqual([[3, NEW_ID, null]])
    })
  })

  it("keeps the dish of the second request when the first one is sent again after it and refused", async () => {
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const { api } = await mount(form)
    await typeNewDish(1)
    const letCreateGo = api.hold(CREATE)
    await userEvent.keyboard("{Enter}")
    await sent(api, CREATE, 1)
    await closeSearch()
    api.signedIn = false
    await userEvent.click(slotButton(1))
    await signInAgain()
    await userEvent.type(await searchBox(), NEW_DISH)
    await screen.findByRole("option", { name: OFFER })
    await userEvent.keyboard("{Enter}")
    await waitFor(() => {
      expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    })

    await letCreateGo(refusal(401, "unauthorized")())
    await sent(api, CREATE, 3)
    await settled()
    expect(shownDishes()).toEqual(["Gulyásleves", NEW_DISH, undefined])
    expect(api.newDishes()).toEqual([NEW_ID])
    expect(screen.queryByRole("alert")).toBeNull()
  })

  it.each([
    {
      way: "Back in place of the password",
      refuse: async (
        { api, router }: Awaited<ReturnType<typeof mount>>,
        letCreateGo: (answer: Response) => Promise<void>
      ) => {
        api.signedIn = false
        await letCreateGo(refusal(401, "unauthorized")())
        await signInDialog()
        await act(() => router.navigate(-1))
      },
    },
    {
      // Such as a proxy's, which waits for no sign-in in place.
      way: "a 401 that is not the admin API's",
      refuse: (
        _admin: Awaited<ReturnType<typeof mount>>,
        letCreateGo: (answer: Response) => Promise<void>
      ) => letCreateGo(new Response("", { status: 401 })),
    },
  ])(
    "changes nothing and asks the server nothing more on the way to the sign-in page, after $way",
    async ({ refuse }) => {
      vi.spyOn(console, "error").mockImplementation(() => undefined)
      const admin = await mount(form)
      const { api } = admin
      const button = slotButton(1)
      await typeNewDish(1)
      const letCreateGo = api.hold(CREATE)
      await userEvent.keyboard("{Enter}")
      await sent(api, CREATE, 1)
      // What the slot's popup was while the form was still on the screen.
      const opened = new Set<string | null>()
      const observer = new MutationObserver(() => {
        if (button.isConnected) {
          opened.add(button.getAttribute("aria-expanded"))
        }
      })
      observer.observe(document.body, {
        attributes: true,
        childList: true,
        subtree: true,
      })
      const before = api.log.length
      await refuse(admin, letCreateGo)
      await screen.findByTestId("sign-in-page")
      await settled()
      observer.disconnect()
      expect([...opened].filter((value) => value !== "true")).toEqual([])
      // ra-core's own question before it signs out.
      expect(new Set(api.log.slice(before))).toEqual(new Set(["GET /auth/me"]))
      expect(toast.getToasts()).toEqual([])
    }
  )
})
