/**
 * The own password change through the whole admin: from the user menu to the
 * page, over the real auth provider, retry queue and sign-in dialog, with a
 * `fetch` stub for the admin API. Above all, a wrong current password shows
 * at its input and never opens the sign-in dialog, and a refusal of an input
 * that was corrected before it came stands above the form.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import {
  RouterProvider,
  createMemoryRouter,
  type Location,
} from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"
import { held, settled } from "@/test/saved-form"

import { createAuthProvider } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"

const ME: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: [],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: {},
}

// ra-core marks a required input with an asterisk after its label.
const CURRENT = "Jelenlegi jelszó *"
const NEW = "Új jelszó *"
const REPEAT = "Új jelszó még egyszer *"
const MISMATCH = "A két új jelszó nem egyezik."

/** A refusal with the error envelope of ADR 0021 §4. */
function refusal(
  status: number,
  error: string,
  field: string | null = null,
  params: Record<string, number> = {}
): Response {
  return Response.json(
    { error, description: "English text", field, params },
    { status }
  )
}

/**
 * Mounts the admin, signed in, and opens the password page.
 *
 * @param entry - the initial path, or a location with a query or a state.
 * @param answers - the answers to the password changes, in order, each at once
 *   or when the test lets it go.
 * @returns the bodies of the changes that the API received.
 */
function mountAdmin(
  entry: string | Partial<Location>,
  ...answers: (Response | Promise<Response>)[]
) {
  const changes: unknown[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    if (String(input) === "/api/admin/auth/me") {
      return Response.json(ME)
    }
    changes.push(JSON.parse(String(init?.body)))
    return (await answers.shift()) ?? refusal(404, "not_found")
  })
  const sessionExpiry = createSessionExpiry()
  const options = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({ ...options, resources: {} })}
        authProvider={createAuthProvider(options)}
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
  return { changes, router }
}

/** Fills the three inputs and submits. */
async function submit(current: string, next: string, repeated = next) {
  const user = userEvent.setup()
  for (const [label, value] of [
    [CURRENT, current],
    [NEW, next],
    [REPEAT, repeated],
  ]) {
    const input = await screen.findByLabelText(label)
    await user.clear(input)
    await user.type(input, value)
  }
  await user.click(screen.getByRole("button", { name: "Jelszó módosítása" }))
}

/** Types `value` into the input labelled `label`, in place of what it holds. */
async function retype(label: string, value: string) {
  const user = userEvent.setup()
  await user.clear(screen.getByLabelText(label))
  await user.type(screen.getByLabelText(label), value)
}

describe("ChangePasswordPage", () => {
  it("opens from the user menu, changes the password and empties the form", async () => {
    const { changes, router } = mountAdmin(
      "/admin/about",
      new Response(null, { status: 204 })
    )
    const user = userEvent.setup()
    await user.click(await screen.findByRole("button", { name: "Profil" }))
    await user.click(
      await screen.findByRole("menuitem", { name: "Jelszó módosítása" })
    )
    expect(
      await screen.findByText(
        "12–128 karakter; szóköz és ékezetes betű is lehet benne."
      )
    ).toBeInTheDocument()
    expect(router.state.location.pathname).toBe("/admin/change-password")
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toBeRequired()
    }

    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
    expect(changes).toEqual([
      { current_password: "régi jelszó", new_password: "új jelszó 2027" },
    ])
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
  })

  it("shows a wrong current password at its input, without the sign-in dialog", async () => {
    mountAdmin(
      "/admin/change-password",
      refusal(401, "invalid_credentials", "current_password"),
      new Response(null, { status: 204 })
    )
    await submit("rossz jelszó", "új jelszó 2027")
    await waitFor(() =>
      expect(screen.getByLabelText(CURRENT)).toHaveAccessibleDescription(
        "A jelenlegi jelszó hibás."
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByLabelText(NEW)).toHaveValue("új jelszó 2027")

    // The field error does not hold the next try back.
    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
  })

  it("shows the password rule's refusal, with its limit, at the new password", async () => {
    mountAdmin(
      "/admin/change-password",
      refusal(422, "password.too_short", "new_password", { min: 12 })
    )
    await submit("régi jelszó", "rövid")
    expect(
      await screen.findByText(
        "A jelszó túl rövid: legalább 12 karakter legyen."
      )
    ).toBeInTheDocument()
    expect(screen.getByLabelText(NEW)).toBeInvalid()
    expect(screen.getByLabelText(CURRENT)).toBeValid()
  })

  it("shows any other refusal above the form", async () => {
    mountAdmin("/admin/change-password", refusal(429, "too_many_attempts"))
    await submit("régi jelszó", "új jelszó 2027")
    expect(await screen.findByRole("alert")).toHaveTextContent(/Túl sok/)
  })

  // ra-core's own `Form` fills its inputs from both places, so a link could
  // choose the new password, which the user would see only as dots.
  const FILLED = {
    current_password: "idegen jelszó 1",
    new_password: "idegen jelszó 2",
    repeated_password: "idegen jelszó 2",
  }
  it.each([
    [
      "query",
      { search: `?source=${encodeURIComponent(JSON.stringify(FILLED))}` },
    ],
    ["state", { state: { record: FILLED } }],
  ])("takes no password from the location's %s", async (_, location) => {
    const { changes } = mountAdmin(
      { pathname: "/admin/change-password", ...location },
      new Response(null, { status: 204 })
    )
    const user = userEvent.setup()
    const current = await screen.findByLabelText(CURRENT)
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
    await user.type(current, "régi jelszó")
    await user.click(screen.getByRole("button", { name: "Jelszó módosítása" }))
    expect(await screen.findAllByText("Kötelező")).toHaveLength(2)
    expect(changes).toEqual([])

    // The emptied form after a change is not filled either.
    await submit("régi jelszó", "új jelszó 2027")
    expect(
      await screen.findByText("A jelszavad megváltozott.")
    ).toBeInTheDocument()
    for (const label of [CURRENT, NEW, REPEAT]) {
      expect(screen.getByLabelText(label)).toHaveValue("")
    }
    expect(changes).toEqual([
      { current_password: "régi jelszó", new_password: "új jelszó 2027" },
    ])
  })

  it("sends nothing until every input is filled and the new password is repeated alike", async () => {
    const { changes } = mountAdmin("/admin/change-password")
    await userEvent
      .setup()
      .click(await screen.findByRole("button", { name: "Jelszó módosítása" }))
    expect(await screen.findAllByText("Kötelező")).toHaveLength(3)
    await submit("régi jelszó", "új jelszó 2027", "új jelszó 2028")
    expect(await screen.findByText(MISMATCH)).toBeInTheDocument()
    expect(changes).toEqual([])
  })

  it.each([
    ["the new password", NEW, "második jelszó"],
    ["the repeated one", REPEAT, "első jelszó"],
  ])(
    "no longer says that the two differ once %s was made like the other",
    async (_which, corrected, alike) => {
      const { changes } = mountAdmin("/admin/change-password")
      await submit("régi jelszó", "első jelszó", "második jelszó")
      await waitFor(() =>
        expect(screen.getByLabelText(REPEAT)).toHaveAccessibleDescription(
          MISMATCH
        )
      )
      await retype(corrected, "harmadik jelszó")
      expect(screen.getByLabelText(REPEAT)).toHaveAccessibleDescription(
        MISMATCH
      )

      await retype(corrected, alike)
      await waitFor(() => expect(screen.getByLabelText(REPEAT)).toBeValid())
      expect(screen.queryByText(MISMATCH)).not.toBeInTheDocument()
      expect(screen.getByLabelText(corrected)).toHaveFocus()

      // Whoever goes on to the new password again is not told at each letter.
      await retype(NEW, "negyedik jelszó")
      await settled()
      expect(screen.getByLabelText(REPEAT)).toBeValid()
      expect(changes).toEqual([])
    }
  )
})

describe("ChangePasswordPage, when an input was changed before the refusal came", () => {
  const WRONG = "A jelenlegi jelszó hibás."
  const TOO_SHORT = "A jelszó túl rövid: legalább 12 karakter legyen."
  const SAME =
    "Az új jelszó nem lehet ugyanaz, mint a jelenlegi. Adj meg másik jelszót!"

  const wrongCurrent = () =>
    refusal(401, "invalid_credentials", "current_password")
  const tooShort = () =>
    refusal(422, "password.too_short", "new_password", { min: 12 })

  /** The button that sends the change. */
  const sendButton = () =>
    screen.getByRole("button", { name: "Jelszó módosítása" })

  /** Lets the held answer go, and waits for all that follows it. */
  async function answered(letGo: () => void) {
    // Under way until here: the inputs were changed during the request.
    expect(sendButton()).toBeDisabled()
    letGo()
    await waitFor(() => expect(sendButton()).toBeEnabled())
    await settled()
  }

  it.each<[string, string, string, () => Response, string, object]>([
    [
      "the current password",
      CURRENT,
      "Jelenlegi jelszó",
      wrongCurrent,
      WRONG,
      { current_password: "javított jelszó", new_password: "első jelszó" },
    ],
    [
      "the new password",
      NEW,
      "Új jelszó",
      tooShort,
      TOO_SHORT,
      { current_password: "régi jelszó", new_password: "javított jelszó" },
    ],
  ])(
    "says so above the form, and sends the corrected value next: %s",
    async (_which, label, name, refused, message, corrected) => {
      const answer = held<Response>()
      const { changes } = mountAdmin(
        "/admin/change-password",
        answer.promise,
        new Response(null, { status: 204 })
      )
      await submit("régi jelszó", "első jelszó")
      if (label === NEW) {
        await retype(REPEAT, "javított jelszó")
      }
      await retype(label, "javított jelszó")
      await answered(() => answer.letGo(refused()))

      const input = screen.getByLabelText(label)
      expect(input).toHaveValue("javított jelszó")
      expect(input).toHaveFocus()
      expect(input).not.toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
      expect(input).toBeValid()
      // The whole text: no password is in it.
      expect(screen.getByRole("alert").textContent).toBe(
        `A művelet nem sikerült. ${name}: ${message} Ha közben már javítottad, küldd el újra!`
      )

      await userEvent.click(sendButton())
      expect(
        await screen.findByText("A jelszavad megváltozott.")
      ).toBeInTheDocument()
      expect(screen.queryByRole("alert")).not.toBeInTheDocument()
      expect(changes).toEqual([
        { current_password: "régi jelszó", new_password: "első jelszó" },
        corrected,
      ])
    }
  )

  // The last one: the current password was right, so the new one is still the
  // refused one, whatever the other input holds by now.
  it.each<[string, string, string, () => Response, string]>([
    ["the current password", CURRENT, NEW, wrongCurrent, WRONG],
    ["the new password", NEW, CURRENT, tooShort, TOO_SHORT],
    [
      "a new password that is the current one again",
      NEW,
      CURRENT,
      () => refusal(422, "password.unchanged", "new_password"),
      SAME,
    ],
  ])(
    "shows the refusal at its input when only another one was changed: %s",
    async (_which, label, other, refused, message) => {
      const answer = held<Response>()
      mountAdmin("/admin/change-password", answer.promise)
      await submit("régi jelszó", "első jelszó")
      await retype(other, "másik jelszó")
      await answered(() => answer.letGo(refused()))

      expect(screen.getByLabelText(label)).toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
      expect(screen.getByLabelText(other)).toBeValid()
      expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    }
  )

  // Only the browser compares the repeated password: at each press, and once
  // the first one has been answered also at each change of that input.
  it("shows the refusal at the new password when only the repeated one was changed, and says at the next press that the two differ", async () => {
    const answer = held<Response>()
    const { changes } = mountAdmin("/admin/change-password", answer.promise)
    await submit("régi jelszó", "első jelszó")
    await retype(REPEAT, "másik jelszó")
    await answered(() => answer.letGo(tooShort()))
    expect(screen.getByLabelText(NEW)).toHaveAccessibleDescription(
      expect.stringContaining(TOO_SHORT)
    )
    expect(screen.getByLabelText(REPEAT)).toBeValid()
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()

    await userEvent.click(sendButton())
    await waitFor(() =>
      expect(screen.getByLabelText(REPEAT)).toHaveAccessibleDescription(
        MISMATCH
      )
    )
    expect(changes).toHaveLength(1)
  })

  // From the second request on, the two are compared while they are typed.
  it("holds no mismatch against two that were corrected alike during a second request", async () => {
    const answer = held<Response>()
    mountAdmin("/admin/change-password", tooShort(), answer.promise)
    await submit("régi jelszó", "első jelszó")
    await waitFor(() => expect(screen.getByLabelText(NEW)).toBeInvalid())
    await submit("régi jelszó", "második jelszó")
    await retype(REPEAT, "javított jelszó")
    await waitFor(() =>
      expect(screen.getByLabelText(REPEAT)).toHaveAccessibleDescription(
        MISMATCH
      )
    )
    await retype(NEW, "javított jelszó")
    await answered(() => answer.letGo(tooShort()))

    expect(screen.getByLabelText(NEW)).toBeValid()
    expect(screen.getByLabelText(REPEAT)).toBeValid()
    expect(screen.queryByText(MISMATCH)).not.toBeInTheDocument()
    expect(screen.getByRole("alert")).toHaveTextContent(TOO_SHORT)
  })
})
