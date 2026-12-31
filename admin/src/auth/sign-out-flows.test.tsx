/**
 * Every way out of the signed-in pages, through the whole admin: one
 * sign-out is one navigation to the sign-in page, the page being left asks
 * `/auth/me` nothing more and notifies nothing, and nothing of the old
 * account stays behind the sign-in page (ADR 0006 §2;
 * `sign-in-navigation.ts`, `session-expiry.ts`). And the way in: a sign-in
 * on that page starts without the previous account's data, also when nobody
 * signed out, and at the dashboard unless a link was opened while signed out
 * (`SignInPage.tsx`).
 *
 * The admin is mounted as `main.tsx` mounts it, on a memory router built
 * from the same route table, with both real providers over one `fetch` stub
 * that plays the admin API with a session that can end. An edit form of an
 * invented resource (`probes`) comes in as a development route; the label
 * form stands for the forms of backend3's own screens (`ResourceForms`).
 *
 * The tests count navigations, requests and notifications; none measures
 * time. What fails first when ra-core clears its caches under the old page
 * is {@link ExitWatch.clearedOver}: ra-core navigates and clears in one
 * task, so whether the sign-in page is on screen at the clear does not
 * depend on the machine's speed.
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { EditBase } from "ra-core"
import {
  Route,
  RouterProvider,
  createMemoryRouter,
  type Location,
} from "react-router-dom"
import { toast } from "sonner"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import { AdminApp } from "@/App"
import type { MeResponse } from "@/bindings/MeResponse"
import { SimpleForm } from "@/components/admin/simple-form"
import { TextInput } from "@/components/admin/text-input"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import {
  createDataProvider,
  type ResourceHandlers,
} from "@/data-provider/data-provider"
import { hu } from "@/i18n/hu"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"
import { held } from "@/test/saved-form"

import { createAuthProvider } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"

const ME: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit labels"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {
    labels: ["list", "show", "create", "edit", "delete", "restore"],
    probes: ["list", "show", "edit"],
  },
}

/** The same account in a session that can only change the password. */
const DUE: MeResponse = {
  ...ME,
  scope: "password_change",
  permissions: [],
  access: {},
}

/** Another account, whose session a sign-in in another tab left behind. */
const OTHER: MeResponse = {
  ...ME,
  pid: "1c8d5b63-8f4e-4d66-8b80-5c4d3e2f1a0b",
  name: "Másik Fiók",
  email: "masik@example.test",
}

const PASSWORD = "helyes jelszó"
const ME_REQUEST = "GET /api/admin/auth/me"
const LOGOUT_REQUEST = "POST /api/admin/auth/logout"
const CHANGE_REQUEST = "POST /api/admin/auth/change-password"
const SAVE_REQUEST = "PUT /api/admin/probes/1"
const LABEL_SAVE_REQUEST = "PUT /api/admin/labels/1"

/**
 * A JSON answer.
 *
 * @param status - the HTTP status.
 * @param body - the body.
 * @returns a `Response`.
 */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  })
}

/**
 * The admin API's `401` for a request without a valid session.
 *
 * @returns a new `401 unauthorized`.
 */
function unauthorized(): Response {
  return json(401, {
    error: "unauthorized",
    description: "d",
    field: null,
    params: {},
  })
}

/**
 * The admin API's answer while it is too busy to do anything.
 *
 * @returns a new `503 server_busy`.
 */
function serverBusy(): Response {
  return json(503, {
    error: "server_busy",
    description: "d",
    field: null,
    params: {},
  })
}

/** A request whose answer the test sends by hand. */
interface HeldRequest {
  /** Settles when the request has reached the server. */
  readonly arrived: Promise<void>
  /**
   * Answers the request.
   *
   * @param response - the answer; what the server would say now when left
   *   out.
   */
  answer(response?: Response): Promise<void>
}

/** The admin API with one session, one probe record and one label. */
class FakeApi {
  /**
   * The stored label, which a save changes. Its version is the one that every
   * save of these tests is based on (ADR 0064): no one else saves it.
   */
  label = {
    id: 1,
    name: "Próbacímke",
    color: "#1E88E5",
    version: "2026-11-30T08:00:00.000001Z",
  }
  /** Whether the browser's cookie holds a valid session. */
  signedIn: boolean
  /** The account whose session the cookie holds. */
  account: MeResponse = ME
  /** The account that the next sign-in yields. */
  loginAs: MeResponse = ME
  /**
   * What answers every sign-out after the first, in the place of the `401` of
   * the session that the first one ended.
   */
  laterSignOut?: () => Promise<Response>
  /** How many sign-outs were answered. */
  private signOuts = 0
  /**
   * What happened, in order: every request as `METHOD path` when it was
   * sent, and `signed out` when a sign-out was answered.
   */
  readonly log: string[] = []
  private readonly held = new Map<
    string,
    { arrive: () => void; answered: Promise<Response | undefined> }
  >()

  /** The `fetch` stub both providers call. */
  readonly fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const request = `${init?.method ?? "GET"} ${pathname}`
    this.log.push(request)
    const held = this.held.get(request)
    this.held.delete(request)
    held?.arrive()
    const response =
      (await held?.answered) ?? (await this.respond(request, init))
    if (request === LOGOUT_REQUEST) {
      this.log.push("signed out")
    }
    return response
  })

  /**
   * @param signedIn - whether the browser starts with a session.
   */
  constructor(signedIn = true) {
    this.signedIn = signedIn
  }

  /**
   * Holds the next request of its kind until the test answers it.
   *
   * @param request - `METHOD path`.
   * @returns the held request.
   */
  hold(request: string): HeldRequest {
    let arrive: () => void = () => undefined
    const arrived = new Promise<void>((resolve) => {
      arrive = resolve
    })
    let send: (response: Response | undefined) => void = () => undefined
    const answered = new Promise<Response | undefined>((resolve) => {
      send = resolve
    })
    this.held.set(request, { arrive, answered })
    return {
      arrived,
      answer: (response) =>
        act(async () => {
          send(response)
        }),
    }
  }

  /**
   * How many requests of one kind were sent.
   *
   * @param request - `METHOD path`.
   * @returns the count.
   */
  count(request: string): number {
    return this.log.filter((entry) => entry === request).length
  }

  /**
   * The server's answer.
   *
   * @param request - `METHOD path`.
   * @param init - the request's options.
   * @returns the response.
   */
  private respond(
    request: string,
    init?: RequestInit
  ): Response | Promise<Response> {
    if (request === "POST /api/admin/auth/login") {
      const { password } = JSON.parse(String(init?.body)) as {
        password: string
      }
      if (password !== PASSWORD) {
        return json(401, {
          error: "invalid_credentials",
          description: "d",
          field: null,
          params: {},
        })
      }
      this.signedIn = true
      this.account = this.loginAs
      return json(200, {
        step: this.account.scope === "admin" ? "done" : "change_password",
      })
    }
    if (request === LOGOUT_REQUEST) {
      this.signOuts += 1
      if (this.signOuts > 1 && this.laterSignOut !== undefined) {
        return this.laterSignOut()
      }
    }
    if (!this.signedIn) {
      return unauthorized()
    }
    switch (request) {
      case LOGOUT_REQUEST:
        this.signedIn = false
        return new Response(null, { status: 204 })
      case ME_REQUEST:
        return json(200, this.account)
      // The landing page, for an account without a section to see.
      case "GET /api/admin/dashboard":
        return json(200, {})
      case "GET /api/admin/labels":
        return json(200, { data: [this.label], total: 1 })
      case "GET /api/admin/labels/1":
      case "DELETE /api/admin/labels/1":
        return json(200, this.label)
      // What the question of the label's delete reads (parity LBL-04).
      case "GET /api/admin/labels/1/usage":
        return json(200, { live_posts: 0 })
      case LABEL_SAVE_REQUEST: {
        const { name, color } = JSON.parse(String(init?.body)) as {
          name: string
          color: string
        }
        this.label = {
          ...this.label,
          name,
          color,
          version: "2026-11-30T08:00:00.000002Z",
        }
        return json(200, this.label)
      }
      case "GET /api/admin/probes/1":
        return json(200, { id: 1, title: "Régi cím" })
      case SAVE_REQUEST:
        return json(200, { id: 1, title: "Új cím" })
      default:
        throw new Error(`The fake API has no answer for ${request}.`)
    }
  }
}

/** The probe resource's handlers, written as a slice writes its own. */
const PROBE_HANDLERS: ResourceHandlers = {
  async getOne(params, context) {
    const response = await context.request(`/probes/${String(params.id)}`, {
      method: "GET",
      signal: params.signal,
    })
    const body: unknown = await response.json()
    if (!response.ok) {
      throw refusalError(response.status, body)
    }
    return { data: body as never }
  },
  async update(params, context) {
    const response = await context.request(`/probes/${String(params.id)}`, {
      method: "PUT",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify(params.data),
    })
    const body: unknown = await response.json()
    if (!response.ok) {
      throw refusalError(response.status, body)
    }
    return { data: body as never }
  },
}

/**
 * Mounts the admin.
 *
 * @param entry - the initial path or location.
 * @param api - the fake admin API.
 * @returns the API, the router, ra-core's query client, the retry queue and
 *   the function that unmounts the admin.
 */
function mountAdmin(entry: string | Location, api = new FakeApi()) {
  const queryClient = createAdminQueryClient()
  const sessionExpiry = createSessionExpiry()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: { ...createResourceHandlers(), probes: PROBE_HANDLERS },
          fetch: api.fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch: api.fetch,
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({
          reportMissingKeys: true,
          // No screen registers the probe resource, so `hu.ts` has no
          // messages for it.
          onMissingKey: (key) => {
            if (!key.startsWith("resources.probes.")) {
              console.error(`Missing Hungarian message: ${key}`)
            }
          },
        })}
        queryClient={queryClient}
        sourceCommit={undefined}
        developmentRoutes={
          <Route
            path="/probe"
            element={
              <EditBase
                resource="probes"
                id={1}
                mutationMode="pessimistic"
                redirect={false}
              >
                <SimpleForm warnWhenUnsavedChanges>
                  <TextInput source="title" />
                </SimpleForm>
              </EditBase>
            }
          />
        }
        // A target that no test dispatches on: the activity tracker stays
        // quiet.
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  const { unmount } = render(<RouterProvider router={router} />)
  return { api, router, queryClient, sessionExpiry, unmount }
}

/** The mounted admin, as {@link mountAdmin} returns it. */
type MountedAdmin = ReturnType<typeof mountAdmin>

/**
 * Reloads the tab: the admin starts anew with what the browser keeps, the
 * cookie and the open history entry with its state.
 *
 * @param admin - the mounted admin.
 * @returns the admin after the reload.
 */
function reload({ api, router, unmount }: MountedAdmin): MountedAdmin {
  unmount()
  return mountAdmin(router.state.location, api)
}

/** What {@link watchExit} records from its call on. */
interface ExitWatch {
  /** How many navigations led to the sign-in page. */
  signInNavigations: number
  /**
   * Where the admin was each time the query cache was cleared. ra-core clears
   * it in the task in which it navigates to the sign-in page; a sign-in
   * clears it before the navigation away from that page.
   */
  readonly clearedOver: ("the sign-in page" | "another page")[]
  /** The text of every notification that appeared. */
  readonly notifications: string[]
}

/** Stops the notification observer of the running test's {@link watchExit}. */
let stopWatching: (() => void) | undefined

/**
 * Starts to record how the admin leaves the signed-in pages.
 *
 * @param admin - the mounted admin.
 * @returns the record, which grows as things happen.
 */
function watchExit({ router, queryClient }: MountedAdmin): ExitWatch {
  const watch: ExitWatch = {
    signInNavigations: 0,
    clearedOver: [],
    notifications: [],
  }
  let { key } = router.state.location
  router.subscribe(({ location }) => {
    if (location.key === key) {
      return
    }
    key = location.key
    if (location.pathname === "/admin/login") {
      watch.signInNavigations += 1
    }
  })
  const clear = queryClient.clear.bind(queryClient)
  vi.spyOn(queryClient, "clear").mockImplementation(() => {
    // The screen follows the router: on the way out the sign-in page must be
    // on screen already, on the way in the router must not have left it yet.
    watch.clearedOver.push(
      screen.queryByTestId("sign-in-page") !== null &&
        router.state.location.pathname === "/admin/login"
        ? "the sign-in page"
        : "another page"
    )
    clear()
  })
  const observer = new MutationObserver((records) => {
    for (const node of records.flatMap((record) => [...record.addedNodes])) {
      if (!(node instanceof Element)) {
        continue
      }
      const toasts = node.matches("[data-sonner-toast]")
        ? [node]
        : [...node.querySelectorAll("[data-sonner-toast]")]
      watch.notifications.push(...toasts.map((toast) => toast.textContent))
    }
  })
  observer.observe(document.body, { childList: true, subtree: true })
  stopWatching = () => {
    observer.disconnect()
  }
  return watch
}

/**
 * Lets everything that is already on its way happen: timers, answers,
 * renders. A check that something did not happen runs after it.
 */
async function settle(): Promise<void> {
  await act(() => new Promise<void>((resolve) => setTimeout(resolve, 100)))
}

/**
 * Checks the one exit of a sign-out: see the module documentation.
 *
 * @param admin - the mounted admin.
 * @param watch - what {@link watchExit} recorded.
 */
async function expectOneExit(
  { api, router, queryClient }: MountedAdmin,
  watch: ExitWatch
): Promise<void> {
  await waitFor(() => expect(watch.clearedOver).not.toEqual([]))
  expect(watch.clearedOver[0]).toBe("the sign-in page")
  await settle()
  expect(screen.getByTestId("sign-in-page")).toBeInTheDocument()
  expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
  expect(router.state.location.pathname).toBe("/admin/login")
  expect(watch).toEqual({
    signInNavigations: 1,
    clearedOver: ["the sign-in page"],
    notifications: [],
  })
  // One confirmed sign-out; after the server's word, not one request more.
  expect(api.count(LOGOUT_REQUEST)).toBe(1)
  expect(api.log.at(-1)).toBe("signed out")
  expect(api.signedIn).toBe(false)
  expect(queryClient.getQueryCache().getAll()).toEqual([])
}

/** The session-expiry dialog, once it is open. */
function expiryDialog(): Promise<HTMLElement> {
  return screen.findByRole("dialog", { name: "Lejárt a munkamenet" })
}

/** Leaves the open session-expiry dialog with „Kilépés”. */
async function leaveDialog(): Promise<void> {
  await userEvent.click(
    within(await expiryDialog()).getByRole("button", { name: "Kilépés" })
  )
}

/** Signs out with the user menu's „Kijelentkezés”. */
async function signOutFromMenu(): Promise<void> {
  await userEvent.click(screen.getByRole("button", { name: "Profil" }))
  await userEvent.click(
    await screen.findByRole("menuitem", { name: "Kijelentkezés" })
  )
}

/**
 * What ra-core's store keeps, such as a list's sort and selected rows.
 *
 * @returns the keys in localStorage.
 */
function storedPreferences(): string[] {
  return Object.keys(localStorage).filter((key) => key.startsWith("RaStore"))
}

/** Brings the tab back into view: react-query asks the session check again. */
function returnToTab(): void {
  act(() => {
    window.dispatchEvent(new Event("visibilitychange"))
  })
}

/**
 * Reads the labels on screen again. `act` lasts until the answer has come:
 * the first update of the refetch comes in a timer, which on a busy machine
 * ran just after a shorter `act`, and React warned.
 *
 * @param admin - the mounted admin.
 */
async function refetchLabels({ queryClient }: MountedAdmin): Promise<void> {
  await act(async () => {
    void queryClient.invalidateQueries({ queryKey: ["labels"] })
    await new Promise<void>((resolve) => setTimeout(resolve, 100))
  })
}

/** Types a new title into the probe form, which makes it dirty. */
async function typeTitle(): Promise<void> {
  const input = await screen.findByDisplayValue("Régi cím")
  await userEvent.clear(input)
  await userEvent.type(input, "Új cím")
}

/** The label form's name input, once the form is on screen. */
function labelName(): Promise<HTMLElement> {
  return screen.findByRole("textbox", { name: /^Név/ })
}

/** Types a new name into the label form, which makes it dirty. */
async function typeLabelName(): Promise<void> {
  const input = await labelName()
  await userEvent.clear(input)
  await userEvent.type(input, "Új címke")
}

/**
 * Clicks a button of the label form's save toolbar.
 *
 * @param name - the button's label.
 */
async function clickInToolbar(name: string): Promise<void> {
  await userEvent.click(await screen.findByRole("button", { name }))
}

/**
 * Signs in on the sign-in page.
 *
 * @param password - the password to type; the right one when left out.
 */
async function signIn(password = PASSWORD): Promise<void> {
  for (const [label, value] of [
    [/E-mail-cím/, ME.email],
    [/Jelszó/, password],
  ] as const) {
    // A refused sign-in leaves both inputs filled.
    await userEvent.clear(screen.getByLabelText(label))
    await userEvent.type(screen.getByLabelText(label), value)
  }
  await userEvent.click(screen.getByRole("button", { name: "Bejelentkezés" }))
}

/** Signs in with a wrong password, which the server refuses. */
async function failToSignIn(): Promise<void> {
  await signIn("rossz jelszó")
  expect(await screen.findByRole("alert")).toHaveTextContent(
    "Hibás e-mail-cím vagy jelszó."
  )
}

/**
 * Goes back, step by step, to the sign-in page that the visit began at.
 *
 * @param admin - the mounted admin.
 */
async function backToSignIn({ router }: MountedAdmin): Promise<void> {
  while (router.state.location.pathname !== "/admin/login") {
    await act(() => router.navigate(-1))
  }
  await screen.findByTestId("sign-in-page")
}

beforeEach(() => {
  // The tests of this file share ra-core's store (a list's sort), which
  // lives in localStorage, and sonner's list of open notifications.
  localStorage.clear()
  toast.dismiss()
  return () => {
    stopWatching?.()
    stopWatching = undefined
  }
})

describe("leaving the session-expiry dialog is one exit", () => {
  it("after a navigation to the dashboard met the ended session", async () => {
    const admin = mountAdmin("/admin/about")
    await screen.findByTestId("about-page")
    admin.api.signedIn = false
    await act(() => admin.router.navigate("/admin/"))
    await expiryDialog()
    const watch = watchExit(admin)
    await leaveDialog()
    await expectOneExit(admin, watch)
  })

  it("after another tab signed out and the user came back to this one", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    admin.api.signedIn = false
    returnToTab()
    await expiryDialog()
    const watch = watchExit(admin)
    await leaveDialog()
    await expectOneExit(admin, watch)
  })

  it("after a list's refetch met the ended session", async () => {
    const admin = mountAdmin("/admin/labels")
    await screen.findByText("Próbacímke")
    admin.api.signedIn = false
    await refetchLabels(admin)
    await expiryDialog()
    const watch = watchExit(admin)
    await leaveDialog()
    await expectOneExit(admin, watch)
  })

  it("after a save met the ended session, and the save is neither sent again nor reported as done", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    admin.api.signedIn = false
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await expiryDialog()
    const watch = watchExit(admin)
    await leaveDialog()
    await expectOneExit(admin, watch)
    expect(admin.api.count(SAVE_REQUEST)).toBe(1)
  })

  it("when the sign-in in the dialog left another account's session (a restart)", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    admin.api.signedIn = false
    admin.api.loginAs = OTHER
    returnToTab()
    const dialog = await expiryDialog()
    const watch = watchExit(admin)
    await userEvent.type(within(dialog).getByLabelText("Jelszó"), PASSWORD)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Bejelentkezés" })
    )
    await expectOneExit(admin, watch)
  })

  it("when the sign-in in the dialog asks for a new password first (a restart)", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    admin.api.signedIn = false
    admin.api.loginAs = DUE
    returnToTab()
    const dialog = await expiryDialog()
    const watch = watchExit(admin)
    await userEvent.type(within(dialog).getByLabelText("Jelszó"), PASSWORD)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Bejelentkezés" })
    )
    await expectOneExit(admin, watch)

    // The sign-in page is where that account goes on.
    await signIn()
    await screen.findByTestId("forced-password-change")
  })
})

describe("leaving the forced password change is one exit", () => {
  /** Mounts the admin in a session that can only change the password. */
  async function mountForced(): Promise<MountedAdmin> {
    const api = new FakeApi()
    api.account = DUE
    const admin = mountAdmin("/admin/labels", api)
    await screen.findByTestId("forced-password-change")
    return admin
  }

  /**
   * Checks the one exit of a session that had ended: nothing is posted.
   *
   * @param admin - the mounted admin.
   * @param watch - what {@link watchExit} recorded.
   * @param lastRequest - the request that met the ended session.
   */
  async function expectEndedExit(
    admin: MountedAdmin,
    watch: ExitWatch,
    lastRequest: string
  ): Promise<void> {
    await screen.findByTestId("sign-in-page")
    await settle()
    expect(watch).toEqual({
      signInNavigations: 1,
      clearedOver: ["the sign-in page"],
      notifications: [],
    })
    expect(admin.api.log.at(-1)).toBe(lastRequest)
  }

  it("with „Kijelentkezés”, which closes the screen's notices too", async () => {
    const admin = await mountForced()
    await userEvent.click(
      screen.getByRole("button", { name: hu.auth.change_password.submit })
    )
    await screen.findByText(hu.ra.message.invalid_form)
    const watch = watchExit(admin)
    await userEvent.click(screen.getByRole("button", { name: "Kijelentkezés" }))
    await expectOneExit(admin, watch)
    expect(screen.queryByText(hu.ra.message.invalid_form)).toBeNull()
  })

  /** Presses „Kijelentkezés” twice before React hears of the first press. */
  function doubleClickSignOut(): void {
    const button = screen.getByRole("button", { name: "Kijelentkezés" })
    act(() => {
      button.click()
      button.click()
    })
  }

  it("with a double click on „Kijelentkezés”", async () => {
    const admin = await mountForced()
    const watch = watchExit(admin)
    doubleClickSignOut()
    await expectOneExit(admin, watch)
  })

  it("with a double click whose second request would fail after the first one signed out", async () => {
    const admin = await mountForced()
    const later = held<Response>()
    admin.api.laterSignOut = () => later.promise
    const watch = watchExit(admin)
    doubleClickSignOut()
    await screen.findByTestId("sign-in-page")
    later.letGo(serverBusy())
    // No refusal of a sign-out that worked, over the sign-in page.
    await expectOneExit(admin, watch)
  })

  it("only after a „Kijelentkezés” that the server confirms: a refused one can be pressed again", async () => {
    const admin = await mountForced()
    const signOut = admin.api.hold(LOGOUT_REQUEST)
    const button = screen.getByRole("button", { name: "Kijelentkezés" })
    await userEvent.click(button)
    await signOut.arrived
    expect(button).toBeDisabled()
    await signOut.answer(serverBusy())
    expect(await screen.findByText(hu.errors.server_busy)).toBeVisible()
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    expect(screen.queryByTestId("sign-in-page")).toBeNull()

    await userEvent.click(button)
    await screen.findByTestId("sign-in-page")
    expect(admin.api.count(LOGOUT_REQUEST)).toBe(2)
    expect(admin.api.signedIn).toBe(false)
  })

  it("when the password change meets the ended session", async () => {
    const admin = await mountForced()
    const { current, new: next, repeat, submit } = hu.auth.change_password
    for (const label of [current, next, repeat]) {
      const input = screen.getByLabelText(`${label} *`)
      await userEvent.type(input, "új jelszó 2027")
    }
    admin.api.signedIn = false
    const watch = watchExit(admin)
    await userEvent.click(screen.getByRole("button", { name: submit }))
    await expectEndedExit(admin, watch, CHANGE_REQUEST)
  })

  it("when the user comes back to the tab after the session ended", async () => {
    const admin = await mountForced()
    admin.api.signedIn = false
    const watch = watchExit(admin)
    returnToTab()
    await expectEndedExit(admin, watch, ME_REQUEST)
  })
})

describe("a page that the forced password change replaces", () => {
  /** Plays another tab's sign-in that can only change the password. */
  function signInElsewhere({ api }: MountedAdmin): void {
    api.signedIn = true
    api.account = DUE
  }

  /**
   * Checks that the forced change stays on screen, and that the replaced
   * page's refused save neither signs out nor is reported as done.
   *
   * @param admin - the mounted admin.
   * @param watch - what {@link watchExit} recorded.
   */
  async function expectForcedStays(
    admin: MountedAdmin,
    watch: ExitWatch
  ): Promise<void> {
    await settle()
    expect(screen.getByTestId("forced-password-change")).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(admin.router.state.location.pathname).toBe("/admin/probe")
    expect(watch).toEqual({
      signInNavigations: 0,
      clearedOver: [],
      notifications: [],
    })
    expect(admin.api.count(SAVE_REQUEST)).toBe(1)
    expect(admin.api.count(LOGOUT_REQUEST)).toBe(0)
  }

  beforeEach(() => {
    // ra-core logs the refused save.
    vi.spyOn(console, "error").mockImplementation(() => {})
  })

  it("gives no answer to its save that waited for the in-place sign-in", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    admin.api.signedIn = false
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await expiryDialog()
    const watch = watchExit(admin)
    signInElsewhere(admin)
    returnToTab()
    await screen.findByTestId("forced-password-change")
    await expectForcedStays(admin, watch)
  })

  it("gives no answer to its save that is refused only afterwards", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const save = admin.api.hold(SAVE_REQUEST)
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await save.arrived
    const watch = watchExit(admin)
    signInElsewhere(admin)
    returnToTab()
    await screen.findByTestId("forced-password-change")
    await save.answer(unauthorized())
    await expectForcedStays(admin, watch)
  })
})

describe("the sign-in after „Kilépés”", () => {
  it("starts at the dashboard, not at the page that was left", async () => {
    const admin = mountAdmin("/admin/labels/1")
    await typeLabelName()
    admin.api.signedIn = false
    returnToTab()
    await leaveDialog()
    await screen.findByTestId("sign-in-page")
    await signIn()
    expect(await screen.findByTestId("dashboard")).toBeInTheDocument()
    expect(admin.router.state.location.pathname).toBe("/admin/")
  })
})

describe("the user menu's sign-out is one exit", () => {
  it("with a double click, before the menu has closed", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    await userEvent.click(screen.getByRole("button", { name: "Profil" }))
    const item = await screen.findByRole("menuitem", { name: "Kijelentkezés" })
    const watch = watchExit(admin)
    act(() => {
      item.click()
      item.click()
    })
    await expectOneExit(admin, watch)
  })

  it("from the dashboard", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    const watch = watchExit(admin)
    await signOutFromMenu()
    await expectOneExit(admin, watch)
  })

  it("from a list whose sort order ra-core's store keeps", async () => {
    const admin = mountAdmin("/admin/labels")
    await screen.findByText("Próbacímke")
    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() =>
      expect(admin.router.state.location.search).toContain("sort=color")
    )
    await settle()
    const watch = watchExit(admin)
    await signOutFromMenu()
    await expectOneExit(admin, watch)
  })

  it("with the „Visszavonás” of a delete still open, which no later page shows", async () => {
    const admin = mountAdmin("/admin/labels")
    const button = (name: string) => screen.findByRole("button", { name })
    await userEvent.click(await button(hu.ra.action.delete))
    const dialog = await screen.findByRole("dialog")
    await userEvent.click(
      within(dialog).getByRole("button", { name: hu.ra.action.delete })
    )
    expect(await button(hu.ra.action.undo)).toBeEnabled()
    // sonner would show the notice again in the next page's Toaster.
    const watch = watchExit(admin)
    await signOutFromMenu()
    await expectOneExit(admin, watch)

    admin.api.loginAs = OTHER
    await signIn()
    await screen.findByTestId("dashboard")
    await settle()
    expect(watch.notifications).toEqual([])
    expect(screen.queryByText("A lomtárba került: „Próbacímke”.")).toBeNull()
  })

  it("while a session check is on its way that then meets the ended session", async () => {
    const admin = mountAdmin("/admin/")
    await screen.findByTestId("dashboard")
    const check = admin.api.hold(ME_REQUEST)
    const signOut = admin.api.hold(LOGOUT_REQUEST)
    returnToTab()
    await check.arrived
    const watch = watchExit(admin)
    await signOutFromMenu()
    await signOut.arrived
    // The server ended the session, and the check's answer overtakes the
    // sign-out's.
    await check.answer(unauthorized())
    await signOut.answer()
    await expectOneExit(admin, watch)
  })

  it("over a form with unsaved changes, and the next sign-in does not return to that form", async () => {
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false)
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const watch = watchExit(admin)
    await signOutFromMenu()
    await expectOneExit(admin, watch)
    expect(confirm).not.toHaveBeenCalled()
    expect(admin.router.state.location.state).toBeNull()
  })
})

describe("the label form with unsaved changes", () => {
  const { save_and_back, save_and_edit, save_and_new } = hu.app.form

  it("keeps them over an ended session, and the in-place sign-in sends the save again, once", async () => {
    const admin = mountAdmin("/admin/labels/1")
    await typeLabelName()
    admin.api.signedIn = false
    const watch = watchExit(admin)
    await clickInToolbar(save_and_edit)
    const dialog = await expiryDialog()
    expect(screen.getByDisplayValue("Új címke")).toBeInTheDocument()
    expect(admin.api.label.name).toBe("Próbacímke")

    await userEvent.type(within(dialog).getByLabelText("Jelszó"), PASSWORD)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Bejelentkezés" })
    )
    await waitFor(() => expect(watch.notifications).toEqual(["Módosítva"]))
    await settle()
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(await labelName()).toHaveValue("Új címke")
    expect(admin.router.state.location.pathname).toBe("/admin/labels/1")
    expect(admin.api.label).toMatchObject({
      id: 1,
      name: "Új címke",
      color: "#1E88E5",
    })
    // The refused one and the one after the sign-in.
    expect(admin.api.count(LABEL_SAVE_REQUEST)).toBe(2)
    expect(watch.signInNavigations).toBe(0)
    expect(watch.clearedOver).toEqual([])
  })

  // Each button goes on in its own way after a save: none may do so here.
  it.each([save_and_back, save_and_edit, save_and_new])(
    "is left once with „Kilépés” after „%s” met the ended session, and nothing is stored",
    async (button) => {
      const admin = mountAdmin("/admin/labels/1")
      await typeLabelName()
      admin.api.signedIn = false
      await clickInToolbar(button)
      await expiryDialog()
      const watch = watchExit(admin)
      await leaveDialog()
      await expectOneExit(admin, watch)
      expect(admin.api.count(LABEL_SAVE_REQUEST)).toBe(1)
      expect(admin.api.label.name).toBe("Próbacímke")
    }
  )

  it.each(
    ["/admin/labels/1", "/admin/labels/create"].flatMap((entry) =>
      [save_and_back, save_and_edit, save_and_new].map((button) => ({
        entry,
        button,
      }))
    )
  )(
    "tells nothing on the sign-in page after „$button” of $entry met the ended session and the editor went back",
    async ({ entry, button }) => {
      // ra-core logs the refused save.
      const logged = vi.spyOn(console, "error").mockImplementation(() => {})
      vi.spyOn(window, "confirm").mockReturnValue(true)
      const admin = mountAdmin(entry, new FakeApi(false))
      await screen.findByTestId("sign-in-page")
      // Signing in returns to the form, so the sign-in page is one step back.
      await signIn()
      await typeLabelName()
      // A new label has no colour yet, without which nothing is sent.
      const color = screen.getByRole("textbox", { name: /^Szín/ })
      await userEvent.clear(color)
      await userEvent.type(color, "#1E88E5")
      admin.api.signedIn = false
      await clickInToolbar(button)
      await expiryDialog()
      expect(logged).not.toHaveBeenCalled()

      // Back, in place of the password: the save gets its `401`, on which
      // ra-core signs out and answers `{ data: {} }`.
      const watch = watchExit(admin)
      await backToSignIn(admin)
      await waitFor(() => expect(logged).toHaveBeenCalled())
      await settle()
      expect(screen.getByTestId("sign-in-page")).toBeInTheDocument()
      expect(watch.notifications).toEqual([])
    }
  )

  it("is left once with „Kilépés” after the label's refetch met the ended session", async () => {
    const admin = mountAdmin("/admin/labels/1")
    await typeLabelName()
    admin.api.signedIn = false
    await refetchLabels(admin)
    await expiryDialog()
    const watch = watchExit(admin)
    await leaveDialog()
    await expectOneExit(admin, watch)
    expect(admin.api.count(LABEL_SAVE_REQUEST)).toBe(0)
  })

  it.each(["/admin/labels/1", "/admin/labels/create"])(
    "is left once by the user menu's sign-out from %s, and nothing is sent",
    async (entry) => {
      const admin = mountAdmin(entry)
      await typeLabelName()
      const watch = watchExit(admin)
      await signOutFromMenu()
      await expectOneExit(admin, watch)
      expect(admin.api.count(LABEL_SAVE_REQUEST)).toBe(0)
      expect(admin.api.count("POST /api/admin/labels")).toBe(0)
    }
  )
})

describe("a page that was left gets no more answers", () => {
  it("keeps the old account's record out of the cache when its save is answered after the sign-out", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const save = admin.api.hold(SAVE_REQUEST)
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await save.arrived
    const watch = watchExit(admin)
    await signOutFromMenu()
    await screen.findByTestId("sign-in-page")
    await save.answer(json(200, { id: 1, title: "Új cím" }))
    await expectOneExit(admin, watch)
  })

  it("never signs the next session out on a 401 that the old one's save gets", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const save = admin.api.hold(SAVE_REQUEST)
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await save.arrived
    await signOutFromMenu()
    await screen.findByTestId("sign-in-page")
    await signIn()
    await screen.findByTestId("dashboard")

    const watch = watchExit(admin)
    await save.answer(unauthorized())
    await settle()
    expect(screen.getByTestId("dashboard")).toBeInTheDocument()
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(watch).toEqual({
      signInNavigations: 0,
      clearedOver: [],
      notifications: [],
    })
    expect(admin.api.signedIn).toBe(true)
    // Not sent again under the new session either.
    expect(admin.api.count(SAVE_REQUEST)).toBe(1)
  })

  it("drops a save that was sent between the sign-out's answer and the sign-in page", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const save = admin.api.hold(SAVE_REQUEST)
    const button = screen.getByRole("button", { name: "Mentés" })
    const { leave } = admin.sessionExpiry
    vi.spyOn(admin.sessionExpiry, "leave").mockImplementationOnce(() => {
      leave()
      // The server has answered, and ra-core navigates in a later task.
      button.click()
    })
    await signOutFromMenu()
    await save.arrived
    expect(admin.api.log.slice(-2)).toEqual(["signed out", SAVE_REQUEST])
    await screen.findByTestId("sign-in-page")
    admin.api.loginAs = OTHER
    await signIn()
    await screen.findByTestId("dashboard")

    const watch = watchExit(admin)
    await save.answer(unauthorized())
    await settle()
    // No dialog that would send the old account's save under this one.
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByTestId("dashboard")).toBeInTheDocument()
    expect(watch).toEqual({
      signInNavigations: 0,
      clearedOver: [],
      notifications: [],
    })
    expect(admin.api.count(SAVE_REQUEST)).toBe(1)
  })
})

describe("a session check that fails without a 401", () => {
  it("keeps the open form: the session may still hold", async () => {
    const admin = mountAdmin("/admin/probe")
    await typeTitle()
    const check = admin.api.hold(ME_REQUEST)
    const watch = watchExit(admin)
    returnToTab()
    await check.arrived
    await check.answer(new Response(null, { status: 503 }))
    await settle()
    expect(screen.getByDisplayValue("Új cím")).toBeInTheDocument()
    expect(watch).toEqual({
      signInNavigations: 0,
      clearedOver: [],
      notifications: [],
    })
    // The next check that gets an answer counts again.
    admin.api.signedIn = false
    returnToTab()
    expect(await expiryDialog()).toBeInTheDocument()
  })

  it("navigates once to the sign-in page when the visit has no page yet", async () => {
    const api = new FakeApi()
    const check = api.hold(ME_REQUEST)
    const admin = mountAdmin("/admin/", api)
    const watch = watchExit(admin)
    await check.arrived
    await check.answer(new Response(null, { status: 503 }))
    await screen.findByTestId("sign-in-page")
    await settle()
    expect(watch.signInNavigations).toBe(1)
    expect(watch.clearedOver).toEqual(["the sign-in page"])
    expect(api.log).toEqual([ME_REQUEST])
  })
})

describe("the browser's Back button", () => {
  it("asks before it leaves a form with unsaved changes for the sign-in page behind it", async () => {
    const confirm = vi.spyOn(window, "confirm").mockReturnValue(false)
    const admin = mountAdmin("/admin/probe", new FakeApi(false))
    await screen.findByTestId("sign-in-page")
    // Signing in returns to the form, so the sign-in page is one step back.
    await signIn()
    await typeTitle()
    await act(() => admin.router.navigate(-1))
    await settle()
    expect(confirm).toHaveBeenCalledTimes(1)
    expect(admin.router.state.location.pathname).toBe("/admin/probe")
    expect(screen.getByDisplayValue("Új cím")).toBeInTheDocument()
  })
})

describe("a sign-in on the sign-in page", () => {
  it("shows nothing of the account that went back to it without signing out", async () => {
    const admin = mountAdmin("/admin/labels", new FakeApi(false))
    await screen.findByTestId("sign-in-page")
    await signIn()
    await screen.findByText("Próbacímke")
    await userEvent.click(
      screen.getByRole("button", { name: hu.resources.labels.fields.color })
    )
    await waitFor(() =>
      expect(admin.router.state.location.search).toContain("sort=color")
    )
    await settle()
    expect(storedPreferences()).not.toEqual([])
    await backToSignIn(admin)

    admin.api.loginAs = OTHER
    admin.api.label = { ...admin.api.label, name: "Másik címke" }
    const me = admin.api.hold(ME_REQUEST)
    const list = admin.api.hold("GET /api/admin/labels")
    const watch = watchExit(admin)
    await signIn()
    await me.arrived
    await settle()
    // Not even the layout: it would show the old account's name and menu.
    expect(screen.queryByRole("button", { name: "Profil" })).toBeNull()
    expect(storedPreferences()).toEqual([])
    expect(watch.clearedOver).toEqual(["the sign-in page"])

    await me.answer()
    await screen.findByTestId("dashboard")
    await act(() => admin.router.navigate("/admin/labels"))
    await list.arrived
    await settle()
    expect(screen.queryByText("Próbacímke")).toBeNull()
    await list.answer()
    expect(await screen.findByText("Másik címke")).toBeInTheDocument()
    expect(admin.router.state.location.search).not.toContain("sort=color")
    await userEvent.click(screen.getByRole("button", { name: "Profil" }))
    expect(await screen.findByRole("menu")).toHaveTextContent(OTHER.name)
  })

  it.each([
    ["stored", () => json(200, { id: 1, title: "Új cím" })],
    ["refused for its ended session", unauthorized],
  ])(
    "gives the old account's save no answer when it was %s after that",
    async (_, answer) => {
      vi.spyOn(window, "confirm").mockReturnValue(true)
      const admin = mountAdmin("/admin/probe", new FakeApi(false))
      await screen.findByTestId("sign-in-page")
      await signIn()
      await typeTitle()
      const save = admin.api.hold(SAVE_REQUEST)
      await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
      await save.arrived
      await backToSignIn(admin)
      admin.api.loginAs = OTHER
      await signIn()
      await screen.findByTestId("dashboard")
      await act(() => admin.router.navigate("/admin/probe"))
      await screen.findByDisplayValue("Régi cím")

      const watch = watchExit(admin)
      await save.answer(answer())
      await settle()
      expect(screen.getByDisplayValue("Régi cím")).toBeInTheDocument()
      expect(screen.queryByRole("dialog")).toBeNull()
      expect(watch).toEqual({
        signInNavigations: 0,
        clearedOver: [],
        notifications: [],
      })
      expect(admin.api.count(SAVE_REQUEST)).toBe(1)
    }
  )
})

describe("the page that a sign-in opens", () => {
  /** Opens a link to the about page while signed out. */
  async function openLink(): Promise<MountedAdmin> {
    const admin = mountAdmin("/admin/about", new FakeApi(false))
    await screen.findByTestId("sign-in-page")
    return admin
  }

  /** Opens that link, signs in, and goes Back without a sign-out. */
  async function openLinkAndGoBack(): Promise<MountedAdmin> {
    const admin = await openLink()
    await signIn()
    await screen.findByTestId("about-page")
    await backToSignIn(admin)
    return admin
  }

  /**
   * Signs in as the other account, and checks that it starts at the
   * dashboard.
   *
   * @param admin - the mounted admin, at the sign-in page.
   */
  async function expectDashboardAfterSignIn({
    api,
    router,
  }: MountedAdmin): Promise<void> {
    api.loginAs = OTHER
    await signIn()
    expect(await screen.findByTestId("dashboard")).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/")
  }

  it.each([
    ["at once", async (admin: MountedAdmin) => admin],
    [
      "after a reload of the sign-in page",
      async (admin: MountedAdmin) => reload(admin),
    ],
    [
      "after a refused sign-in",
      async (admin: MountedAdmin) => {
        await failToSignIn()
        return admin
      },
    ],
  ])("is a link's that was opened while signed out, %s", async (_, then) => {
    const admin = await then(await openLink())
    await signIn()
    expect(await screen.findByTestId("about-page")).toBeInTheDocument()
    expect(admin.router.state.location.pathname).toBe("/admin/about")
  })

  it("is still the link's when the first /auth/me after the sign-in fails", async () => {
    const admin = await openLink()
    const me = admin.api.hold(ME_REQUEST)
    await signIn()
    await me.arrived
    // Nobody has seen the page yet: ra-core shows the sign-in page again.
    const watch = watchExit(admin)
    await me.answer(new Response(null, { status: 503 }))
    await waitFor(() => expect(watch.signInNavigations).toBe(1))
    await settle()
    await signIn()
    expect(await screen.findByTestId("about-page")).toBeInTheDocument()
    expect(admin.router.state.location.pathname).toBe("/admin/about")
  })

  it.each([
    ["while the old session holds", async (admin: MountedAdmin) => admin],
    [
      "after the old session expired",
      async (admin: MountedAdmin) => {
        admin.api.signedIn = false
        return admin
      },
    ],
    [
      "after a refused sign-in",
      async (admin: MountedAdmin) => {
        await failToSignIn()
        return admin
      },
    ],
    [
      "after a reload of the sign-in page",
      async (admin: MountedAdmin) => reload(admin),
    ],
  ])(
    "is the dashboard when somebody went Back without a sign-out, %s",
    async (_, then) => {
      await expectDashboardAfterSignIn(await then(await openLinkAndGoBack()))
    }
  )

  it("is the dashboard when the browser loads the used sign-in page anew from its history", async () => {
    const admin = await openLink()
    // A jump over several steps of the history: no page of the old session
    // runs in the new page load.
    let entry = admin.router.state.location
    let action: string | undefined
    expect(entry.state).toMatchObject({ nextPathname: "/admin/about" })
    admin.router.subscribe(({ location, historyAction }) => {
      if (location.pathname === "/admin/login") {
        entry = location
        action = historyAction
      }
    })
    await signIn()
    await screen.findByTestId("about-page")
    // The same entry: a second one would leave the asked page in the first.
    expect(action).toBe("REPLACE")
    admin.unmount()
    await expectDashboardAfterSignIn(mountAdmin(entry, admin.api))
  })

  it("is the open one after Back and Forward, also when the in-place sign-in comes next", async () => {
    const admin = await openLinkAndGoBack()
    admin.api.signedIn = false
    const watch = watchExit(admin)
    await act(() => admin.router.navigate(1))
    const dialog = await expiryDialog()
    await userEvent.type(within(dialog).getByLabelText("Jelszó"), PASSWORD)
    await userEvent.click(
      within(dialog).getByRole("button", { name: "Bejelentkezés" })
    )
    await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull())
    await settle()
    expect(screen.getByTestId("about-page")).toBeInTheDocument()
    expect(admin.router.state.location.pathname).toBe("/admin/about")
    expect(watch.signInNavigations).toBe(0)
  })

  // In the next two, ra-core comes to the sign-in page from the old account's
  // page, and remembers that page.
  it.each([
    ["", (admin: MountedAdmin) => admin],
    [", also after a reload of the sign-in page", reload],
  ])(
    "is the dashboard when somebody signed out and went Back to the old page%s",
    async (_, then) => {
      const admin = mountAdmin("/admin/about")
      await screen.findByTestId("about-page")
      await signOutFromMenu()
      await screen.findByTestId("sign-in-page")
      const watch = watchExit(admin)
      await act(() => admin.router.navigate(-1))
      await waitFor(() => expect(watch.signInNavigations).toBeGreaterThan(0))
      await settle()
      await expectDashboardAfterSignIn(then(admin))
    }
  )

  it("is the dashboard when somebody went Back from a save that met the expired session", async () => {
    vi.spyOn(window, "confirm").mockReturnValue(true)
    // ra-core logs the refused save.
    vi.spyOn(console, "error").mockImplementation(() => {})
    const admin = mountAdmin("/admin/probe", new FakeApi(false))
    await screen.findByTestId("sign-in-page")
    await signIn()
    await typeTitle()
    admin.api.signedIn = false
    await userEvent.click(screen.getByRole("button", { name: "Mentés" }))
    await expiryDialog()
    const watch = watchExit(admin)
    await backToSignIn(admin)
    // The step back, then ra-core's own sign-out for the save's 401.
    await waitFor(() => expect(watch.signInNavigations).toBeGreaterThan(1))
    await settle()
    await expectDashboardAfterSignIn(admin)
    expect(admin.api.count(SAVE_REQUEST)).toBe(1)
  })

  it("is the dashboard when another tab's session opened the link's page before", async () => {
    const admin = await openLink()
    admin.api.signedIn = true
    await act(() => admin.router.navigate(-1))
    await screen.findByTestId("about-page")
    await act(() => admin.router.navigate(1))
    await screen.findByTestId("sign-in-page")
    // Back still leaves the sign-in page: forgetting the asked page adds no
    // step to the history.
    await act(() => admin.router.navigate(-1))
    await screen.findByTestId("about-page")
    await act(() => admin.router.navigate(1))
    await screen.findByTestId("sign-in-page")
    await expectDashboardAfterSignIn(admin)
  })
})

describe("a visit without a session", () => {
  it.each(["/admin/", "/admin/labels", "/admin/labels/1"])(
    "asks /auth/me once and navigates once from %s",
    async (entry) => {
      const admin = mountAdmin(entry, new FakeApi(false))
      const watch = watchExit(admin)
      await screen.findByTestId("sign-in-page")
      await settle()
      expect(watch.signInNavigations).toBe(1)
      expect(watch.clearedOver).toEqual(["the sign-in page"])
      expect(admin.api.log).toEqual([ME_REQUEST])
    }
  )
})

describe("the session check after a sign-out", () => {
  it("asks the server again when the user goes back, and lets a session of another tab in", async () => {
    const admin = mountAdmin("/admin/about")
    await screen.findByTestId("about-page")
    await signOutFromMenu()
    await screen.findByTestId("sign-in-page")
    admin.api.signedIn = true
    await act(() => admin.router.navigate(-1))
    expect(await screen.findByTestId("about-page")).toBeInTheDocument()
    // That session is watched as any other: its end opens the dialog.
    admin.api.signedIn = false
    returnToTab()
    expect(await expiryDialog()).toBeInTheDocument()
  })
})
