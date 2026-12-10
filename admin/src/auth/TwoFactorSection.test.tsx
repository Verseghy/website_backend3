/**
 * „Kétlépcsős azonosítás” on „Fiókom” through the whole admin, over the real
 * auth provider and retry queue, with a `fetch` stub for the admin API: the
 * set-up shows the secret in both forms and turns two-factor on with the
 * password and one code (ADR 0069), the password and a code turn it off,
 * and every refusal shows at its input or above the form, never as the
 * sign-in dialog.
 */
import { QueryClient } from "@tanstack/react-query"
import { render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import fc from "fast-check"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { describe, expect, it, vi } from "vitest"

import { AdminApp } from "@/App"
import type { MeResponse } from "@/bindings/MeResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { adminRoutes } from "@/router"

import { createAuthProvider } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"
import { secretGroups } from "./TwoFactorSection"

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

/** The RFC 6238 test secret, as a start answers it. */
const STARTED = {
  otpauth_uri:
    "otpauth://totp/localhost:proba%40example.test?secret=GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ&issuer=localhost&algorithm=SHA1&digits=6&period=30",
  secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ",
}

const OFF =
  "A kétlépcsős azonosítás ki van kapcsolva. Bekapcsolása után a jelszavad mellett a telefonodon futó hitelesítő alkalmazás hatjegyű kódja is kell a bejelentkezéshez."
const ON =
  "A kétlépcsős azonosítás be van kapcsolva: a jelszavad mellett a hitelesítő alkalmazásod hatjegyű kódjával jelentkezel be."
const CODE = "Hatjegyű kód *"
const PASSWORD = "Jelenlegi jelszó *"
const QR = "QR-kód a hitelesítő alkalmazásnak"

/** A navigation renders as a transition, which a loaded machine holds back. */
const AFTER_NAVIGATION = { timeout: 15_000 }

/** A refusal with the error envelope of ADR 0021 §4. */
function refusal(
  status: number,
  error: string,
  field: string | null = null
): Response {
  return Response.json(
    { error, description: "English text", field, params: {} },
    { status }
  )
}

/**
 * Mounts the admin at „Fiókom”, signed in as {@link ME} with two-factor as
 * `enabled` says.
 *
 * @param enabled - whether two-factor is on at first.
 * @param refusals - the answers to the first two-factor requests, in order;
 *   every later one is answered as the server would answer a right one.
 * @returns the requests to the two-factor endpoints, with their bodies, a
 *   setter of the stored state, and a switch after which `/auth/me` keeps
 *   answering the state from before every change.
 */
function mountAdmin(enabled: boolean, ...refusals: Response[]) {
  const sent: { path: string; body: unknown }[] = []
  let stored: MeResponse = { ...ME, totp_enabled: enabled }
  let frozen = false
  const fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const path = String(input)
    if (path.startsWith("/api/admin/account/totp/")) {
      sent.push({
        path: path.slice("/api/admin/account/totp/".length),
        body:
          init?.body === undefined ? undefined : JSON.parse(String(init.body)),
      })
      const refused = refusals.shift()
      if (refused !== undefined) {
        return refused
      }
      if (path.endsWith("/start")) {
        return Response.json(STARTED)
      }
      if (!frozen) {
        stored = { ...stored, totp_enabled: path.endsWith("/confirm") }
      }
      return new Response(null, { status: 204 })
    }
    return Response.json(stored)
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
    { initialEntries: ["/admin/account"] }
  )
  render(<RouterProvider router={router} />)
  const store = (totp_enabled: boolean) => {
    stored = { ...stored, totp_enabled }
  }
  const freeze = () => {
    frozen = true
  }
  return { sent, store, freeze }
}

/** The section, once the page shows it. */
async function section() {
  return screen.findByTestId("two-factor", {}, AFTER_NAVIGATION)
}

/** Clicks the button named `name`. */
async function click(name: string) {
  await userEvent.setup().click(screen.getByRole("button", { name }))
}

/** Types `value` into the input labelled `label`. */
async function type(label: string, value: string) {
  const user = userEvent.setup()
  const input = screen.getByLabelText(label)
  await user.clear(input)
  await user.type(input, value)
}

describe("TwoFactorSection", () => {
  it("shows the new secret once as a QR code and as text, and turns two-factor on with the password and a code", async () => {
    const { sent } = mountAdmin(false)
    const shown = await section()
    expect(within(shown).getByRole("heading")).toHaveTextContent(
      "Kétlépcsős azonosítás"
    )
    expect(shown).toHaveTextContent(OFF)
    await click("Bekapcsolás")

    const qr = await screen.findByRole("img", { name: QR })
    expect(qr.tagName.toLowerCase()).toBe("svg")
    // Read without spaces, as an app takes it; shown in groups of four.
    const secret = screen.getByTestId("totp-secret")
    expect(secret).toHaveTextContent(STARTED.secret)
    expect(secret.children).toHaveLength(8)
    expect(screen.getByLabelText("Kulcs")).toBe(secret)
    const code = screen.getByLabelText(CODE)
    expect(code).toHaveAttribute("autocomplete", "one-time-code")
    expect(code).toHaveAttribute("inputmode", "numeric")
    // The password too, as for the turn-off (ADR 0069).
    expect(
      screen.getByText(
        "A bekapcsoláshoz add meg a jelszavadat és a hitelesítő alkalmazás által most mutatott kódot."
      )
    ).toBeInTheDocument()
    const password = screen.getByLabelText(PASSWORD)
    expect(password).toHaveAttribute("type", "password")
    expect(password).toHaveAttribute("autocomplete", "current-password")
    for (const input of [password, code]) {
      expect(input).toBeRequired()
    }

    await type(PASSWORD, "jó jelszó")
    await type(CODE, "123 456")
    await click("Megerősítés")
    expect(
      await screen.findByText(
        "Bekapcsoltad a kétlépcsős azonosítást. A többi eszközön és böngészőben újra be kell jelentkezned."
      )
    ).toBeInTheDocument()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    // The secret is gone with the set-up.
    expect(screen.queryByTestId("totp-secret")).not.toBeInTheDocument()
    expect(screen.queryByRole("img", { name: QR })).not.toBeInTheDocument()
    // The server trims the code, so the page sends it as typed.
    expect(sent).toEqual([
      { path: "start", body: undefined },
      {
        path: "confirm",
        body: { current_password: "jó jelszó", code: "123 456" },
      },
    ])
  })

  it("shows a wrong code at its input and stays in the set-up", async () => {
    const { sent } = mountAdmin(
      false,
      Response.json(STARTED),
      refusal(422, "totp.code_wrong", "code")
    )
    await section()
    await click("Bekapcsolás")
    await screen.findByTestId("totp-secret")
    // Nothing is sent without the password and a code.
    await click("Megerősítés")
    expect(await screen.findAllByText("Kötelező")).toHaveLength(2)
    expect(sent).toHaveLength(1)

    await type(PASSWORD, "jó jelszó")
    await type(CODE, "000000")
    await click("Megerősítés")
    await waitFor(() =>
      expect(screen.getByLabelText(CODE)).toHaveAccessibleDescription(
        /A kód hibás\. Írd be a hitelesítő alkalmazás által most mutatott kódot!/
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByTestId("totp-secret")).toHaveTextContent(STARTED.secret)

    await type(CODE, "123456")
    await click("Megerősítés")
    await waitFor(async () => expect(await section()).toHaveTextContent(ON))
  })

  it("shows a wrong password at its input and keeps the secret for another try", async () => {
    const { sent } = mountAdmin(
      false,
      Response.json(STARTED),
      refusal(401, "invalid_credentials", "current_password")
    )
    await section()
    await click("Bekapcsolás")
    await screen.findByTestId("totp-secret")
    await type(PASSWORD, "rossz jelszó")
    await type(CODE, "123456")
    await click("Megerősítés")
    await waitFor(() =>
      expect(screen.getByLabelText(PASSWORD)).toHaveAccessibleDescription(
        /A jelenlegi jelszó hibás\./
      )
    )
    // The session holds, and the scanned secret is still the one on the
    // page: the server keeps it, so no new start is needed.
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(screen.getByTestId("totp-secret")).toHaveTextContent(STARTED.secret)
    expect(screen.getByLabelText(CODE)).toHaveValue("123456")

    await type(PASSWORD, "jó jelszó")
    await click("Megerősítés")
    await waitFor(async () => expect(await section()).toHaveTextContent(ON))
    expect(sent).toEqual([
      { path: "start", body: undefined },
      {
        path: "confirm",
        body: { current_password: "rossz jelszó", code: "123456" },
      },
      {
        path: "confirm",
        body: { current_password: "jó jelszó", code: "123456" },
      },
    ])
  })

  it("hides the secret on „Mégse” and starts afresh", async () => {
    const { sent } = mountAdmin(false)
    const shown = await section()
    await click("Bekapcsolás")
    await screen.findByTestId("totp-secret")
    await click("Mégse")
    expect(screen.queryByTestId("totp-secret")).not.toBeInTheDocument()
    expect(shown).toHaveTextContent(OFF)
    await click("Bekapcsolás")
    expect(await screen.findByTestId("totp-secret")).toBeInTheDocument()
    expect(sent.map(({ path }) => path)).toEqual(["start", "start"])
  })

  it("turns two-factor off with the password and a code", async () => {
    const { sent } = mountAdmin(true)
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    expect(screen.queryByRole("button", { name: "Bekapcsolás" })).toBeNull()
    for (const label of [PASSWORD, CODE]) {
      expect(screen.getByLabelText(label)).toBeRequired()
    }
    await type(PASSWORD, "jó jelszó")
    await type(CODE, "654321")
    await click("Kikapcsolás")
    expect(
      await screen.findByText(
        "Kikapcsoltad a kétlépcsős azonosítást. A többi eszközön és böngészőben újra be kell jelentkezned."
      )
    ).toBeInTheDocument()
    await waitFor(() => expect(shown).toHaveTextContent(OFF))
    expect(sent).toEqual([
      {
        path: "disable",
        body: { current_password: "jó jelszó", code: "654321" },
      },
    ])
  })

  it("shows a wrong password and a wrong code at their inputs without the sign-in dialog", async () => {
    const { sent } = mountAdmin(
      true,
      refusal(401, "invalid_credentials", "current_password"),
      refusal(401, "invalid_credentials", "code")
    )
    await waitFor(async () => expect(await section()).toHaveTextContent(ON))
    await type(PASSWORD, "rossz jelszó")
    await type(CODE, "654321")
    await click("Kikapcsolás")
    await waitFor(() =>
      expect(screen.getByLabelText(PASSWORD)).toHaveAccessibleDescription(
        /A jelenlegi jelszó hibás\./
      )
    )
    await type(PASSWORD, "jó jelszó")
    await click("Kikapcsolás")
    await waitFor(() =>
      expect(screen.getByLabelText(CODE)).toHaveAccessibleDescription(
        /A kód hibás, vagy már felhasználtad\./
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    expect(sent).toHaveLength(2)
    expect(await section()).toHaveTextContent(ON)
  })

  it("shows a refusal of the whole request above the form, and reads the state again", async () => {
    const { store } = mountAdmin(false, refusal(409, "totp.already_enabled"))
    await section()
    // Another tab turned it on meanwhile.
    store(true)
    await click("Bekapcsolás")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A kétlépcsős azonosítást közben bekapcsolták, például egy másik lapon."
    )
    await waitFor(async () => expect(await section()).toHaveTextContent(ON))
  })

  it("shows the state that a change made while the identity still says the old one", async () => {
    const { freeze } = mountAdmin(true)
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    await type(PASSWORD, "jó jelszó")
    await type(CODE, "654321")
    // A read that the change overtook, or a cache that is late.
    freeze()
    await click("Kikapcsolás")
    await waitFor(() => expect(shown).toHaveTextContent(OFF))
    expect(screen.getByRole("button", { name: "Bekapcsolás" })).toBeVisible()
  })
})

describe("secretGroups", () => {
  it("cuts the text into groups of four", () => {
    expect(secretGroups(STARTED.secret)).toEqual([
      "GEZD",
      "GNBV",
      "GY3T",
      "QOJQ",
      "GEZD",
      "GNBV",
      "GY3T",
      "QOJQ",
    ])
    expect(secretGroups("ABCDEF")).toEqual(["ABCD", "EF"])
    expect(secretGroups("")).toEqual([])
  })

  it("keeps every character in order", () => {
    fc.assert(
      fc.property(fc.string(), (secret) => {
        const groups = secretGroups(secret)
        expect(groups.join("")).toBe(secret)
        expect(groups.slice(0, -1).every((group) => group.length === 4)).toBe(
          true
        )
        expect(groups.every((group) => group.length >= 1)).toBe(true)
        expect(groups).toHaveLength(Math.ceil(secret.length / 4))
      })
    )
  })
})
