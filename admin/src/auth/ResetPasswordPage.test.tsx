/**
 * The page of a reset link through the whole admin, for a visitor without a
 * session, over the real auth provider with a `fetch` stub for the admin API:
 * the token goes from the fragment into the body and nowhere else, and every
 * refusal is shown on the page.
 */
import { QueryClient } from "@tanstack/react-query"
import { act, render, screen } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"

import { createAuthProvider } from "./auth-provider"
import { resetToken } from "./ResetPasswordPage"
import { createSessionExpiry } from "./session-expiry"

const PAGE = "/admin/jelszo-visszaallitas"
// ra-core marks a required input with an asterisk after its label.
const NEW = "Új jelszó *"
const REPEAT = "Új jelszó még egyszer *"
const INVALID =
  "Ez a link érvénytelen vagy lejárt. Kérj új linket attól, akitől ezt kaptad!"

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
 * Mounts the admin at `entry` without a session.
 *
 * @param entry - the initial address.
 * @param answers - the answers to the resets, in order; an error is a network
 *   failure.
 * @returns the router, and the URL and body of every reset.
 */
function mountAdmin(entry: string, ...answers: (Response | Error)[]) {
  const resets: { url: string; body: unknown }[] = []
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = String(input)
    if (url === "/api/admin/auth/me") {
      return refusal(401, "unauthorized")
    }
    resets.push({ url, body: JSON.parse(String(init?.body)) })
    const answer = answers.shift() ?? refusal(404, "not_found")
    if (answer instanceof Error) {
      throw answer
    }
    return answer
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
  return { router, resets }
}

/** Fills both inputs and submits. */
async function submit(password: string, repeated = password) {
  const user = userEvent.setup()
  for (const [label, value] of [
    [NEW, password],
    [REPEAT, repeated],
  ]) {
    const input = await screen.findByLabelText(label)
    await user.clear(input)
    await user.type(input, value)
  }
  await user.click(screen.getByRole("button", { name: "Új jelszó beállítása" }))
}

describe("resetToken", () => {
  it.each([
    ["#token=a-B_9", "a-B_9"],
    ["#x=1&token=a", "a"],
    ["#token=", ""],
    ["#a", ""],
    ["", ""],
  ])("reads %j as %j", (hash, token) => {
    expect(resetToken(hash)).toBe(token)
  })
})

describe("ResetPasswordPage", () => {
  it("sets the password without a session and leads to the sign-in page", async () => {
    const { router, resets } = mountAdmin(
      `${PAGE}#token=a-B_9`,
      new Response(null, { status: 204 })
    )
    expect(
      await screen.findByRole("heading", { name: "Jelszó visszaállítása" })
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        "12–128 karakter; szóköz és ékezetes betű is lehet benne."
      )
    ).toBeInTheDocument()
    // The licence's source offer, as on the sign-in page.
    expect(screen.getByRole("contentinfo")).toHaveTextContent("Forráskód")

    await submit("új jelszó 2027")
    expect(await screen.findByRole("status")).toHaveTextContent(
      "Az új jelszavad érvényes. Most már bejelentkezhetsz vele."
    )
    expect(screen.queryByLabelText(NEW)).not.toBeInTheDocument()
    expect(resets).toEqual([
      {
        url: "/api/admin/auth/reset-password",
        body: { token: "a-B_9", new_password: "új jelszó 2027" },
      },
    ])

    await userEvent.click(screen.getByRole("link", { name: "Bejelentkezés" }))
    expect(
      await screen.findByTestId("sign-in-page", {}, { timeout: 15_000 })
    ).toBeInTheDocument()
    expect(router.state.location).toMatchObject({
      pathname: "/admin/login",
      hash: "",
      state: null,
    })
    expect(router.state.historyAction).toBe("REPLACE")
  })

  it("says that an address without a token is no link", async () => {
    // Nor does a token in the query make one.
    mountAdmin(`${PAGE}?token=a`)
    expect(await screen.findByRole("alert")).toHaveTextContent(INVALID)
    expect(screen.queryByLabelText(NEW)).not.toBeInTheDocument()
    expect(
      screen.getByRole("link", { name: "Bejelentkezés" })
    ).toBeInTheDocument()
  })

  it("shows every refusal of the link above the form, which can be sent again", async () => {
    const { resets } = mountAdmin(
      `${PAGE}#token=a`,
      refusal(422, "reset.invalid_or_expired"),
      new TypeError("Failed to fetch"),
      new Response(null, { status: 204 })
    )
    await submit("új jelszó 2027")
    expect(await screen.findByText(INVALID)).toBeInTheDocument()
    await submit("új jelszó 2027")
    expect(
      await screen.findByText(/^Nem tudjuk, sikerült-e beállítani/)
    ).toBeInTheDocument()
    expect(screen.queryByText(INVALID)).not.toBeInTheDocument()
    await submit("új jelszó 2027")
    expect(await screen.findByRole("status")).toBeInTheDocument()
    expect(resets).toHaveLength(3)
  })

  it("shows a refused password at its input, and sends no two different ones", async () => {
    const { resets } = mountAdmin(
      `${PAGE}#token=a`,
      refusal(422, "password.too_short", "new_password", { min: 12 })
    )
    await submit("rövid", "másik")
    expect(
      await screen.findByText("A két új jelszó nem egyezik.")
    ).toBeInTheDocument()
    expect(resets).toEqual([])
    await submit("rövid")
    expect(
      await screen.findByText(
        "A jelszó túl rövid: legalább 12 karakter legyen."
      )
    ).toBeInTheDocument()
    expect(screen.getByLabelText(NEW)).toBeInvalid()
  })

  it("starts afresh for another link in the same tab", async () => {
    const { router, resets } = mountAdmin(
      `${PAGE}#token=a`,
      new Response(null, { status: 204 }),
      new Response(null, { status: 204 })
    )
    await submit("új jelszó 2027")
    await screen.findByRole("status")
    await act(() => router.navigate(`${PAGE}#token=b`))
    expect(await screen.findByLabelText(NEW)).toHaveValue("")
    await submit("másik jelszó 2027")
    await screen.findByRole("status")
    expect(resets.map(({ body }) => body)).toEqual([
      { token: "a", new_password: "új jelszó 2027" },
      { token: "b", new_password: "másik jelszó 2027" },
    ])
  })
})
