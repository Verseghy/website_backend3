/**
 * „Kétlépcsős azonosítás” on „Fiókom” through the whole admin, over the real
 * auth provider and retry queue, with a `fetch` stub for the admin API: the
 * set-up shows the secret in both forms and turns two-factor on with the
 * password and one code (ADR 0069), the password and a code or a recovery
 * code turn it off, the first recovery codes and every new set are shown
 * once (ADR 0006 §6), and every refusal shows at its input or above the
 * form, never as the sign-in dialog.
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
import { held, settled } from "@/test/saved-form"

import { createSessionExpiry } from "./session-expiry"
import { formatRecoveryCode, secretGroups } from "./TwoFactorSection"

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

/** A set of recovery codes, as the server answers it. */
const CODES = [
  "019ahjyz0z",
  "abcdefghjk",
  "mnpqrstvwx",
  "yz01234567",
  "89abcdefgh",
  "jkmnpqrstv",
  "wxyz012345",
  "6789abcdef",
  "ghjkmnpqrs",
  "tvwxyz0123",
]

/** Another set, which replaces {@link CODES}. */
const NEW_CODES = CODES.map((code) => [...code].reverse().join(""))

const OFF =
  "A kétlépcsős azonosítás ki van kapcsolva. Bekapcsolása után a jelszavad mellett a telefonodon futó hitelesítő alkalmazás hatjegyű kódja is kell a bejelentkezéshez."
const ON =
  "A kétlépcsős azonosítás be van kapcsolva: a jelszavad mellett a hitelesítő alkalmazásod hatjegyű kódjával jelentkezel be."
const CODE = "Hatjegyű kód *"
const RECOVERY_CODE = "Helyreállító kód *"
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
 * @param refusals - the answers to the first two-factor requests, in order,
 *   each at once or when the test lets it go; every later one is answered as
 *   the server would answer a right one.
 * @returns the requests to the two-factor endpoints, with their bodies, a
 *   setter of the stored state, and a switch after which `/auth/me` keeps
 *   answering the state from before every change.
 */
function mountAdmin(
  enabled: boolean,
  ...refusals: (Response | Promise<Response>)[]
) {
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
        return await refused
      }
      if (path.endsWith("/start")) {
        return Response.json(STARTED)
      }
      if (path.endsWith("/recovery-codes")) {
        return Response.json({ recovery_codes: NEW_CODES })
      }
      if (!frozen) {
        stored = { ...stored, totp_enabled: path.endsWith("/confirm") }
      }
      return path.endsWith("/confirm")
        ? Response.json({ recovery_codes: CODES })
        : new Response(null, { status: 204 })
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
    // The first recovery codes, once, in two groups each, in place of the
    // forms until they are saved.
    const codes = screen.getByRole("region", { name: "Helyreállító kódok" })
    expect(
      within(codes)
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    ).toEqual(CODES.map(formatRecoveryCode))
    expect(codes).toHaveTextContent("A kódokat csak most mutatjuk meg.")
    expect(screen.queryByLabelText(PASSWORD)).not.toBeInTheDocument()
    await click("Elmentettem a kódokat")
    expect(screen.queryByTestId("recovery-codes")).not.toBeInTheDocument()
    expect(screen.getByRole("button", { name: "Kikapcsolás" })).toBeVisible()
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

describe("TwoFactorSection recovery codes", () => {
  it("turns two-factor off with the password and a recovery code in place of the code", async () => {
    const { sent } = mountAdmin(
      true,
      refusal(401, "invalid_credentials", "recovery_code")
    )
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    await type(PASSWORD, "jó jelszó")
    await type(CODE, "654321")
    await click("Helyreállító kódot használok")
    expect(screen.queryByLabelText(CODE)).not.toBeInTheDocument()
    expect(
      screen.getByText(
        "A kikapcsoláshoz add meg a jelszavadat és az egyik helyreállító kódodat."
      )
    ).toBeInTheDocument()
    const input = screen.getByLabelText(RECOVERY_CODE)
    expect(input).toBeRequired()
    expect(input).toHaveAttribute("autocomplete", "off")
    expect(input).toHaveAttribute("spellcheck", "false")

    // Nothing is sent without the recovery code.
    await click("Kikapcsolás")
    expect(await screen.findByText("Kötelező")).toBeInTheDocument()
    expect(sent).toEqual([])

    await type(RECOVERY_CODE, "ABCDE-FGHJZ")
    await click("Kikapcsolás")
    await waitFor(() =>
      expect(screen.getByLabelText(RECOVERY_CODE)).toHaveAccessibleDescription(
        /A helyreállító kód hibás, vagy már felhasználtad./
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    // What was typed stays for a fix.
    expect(screen.getByLabelText(RECOVERY_CODE)).toHaveValue("ABCDE-FGHJZ")

    await type(RECOVERY_CODE, "abcde-fghjk")
    await click("Kikapcsolás")
    await waitFor(() => expect(shown).toHaveTextContent(OFF))
    // Only the member of the input on screen, as typed.
    expect(sent).toEqual([
      {
        path: "disable",
        body: { current_password: "jó jelszó", recovery_code: "ABCDE-FGHJZ" },
      },
      {
        path: "disable",
        body: { current_password: "jó jelszó", recovery_code: "abcde-fghjk" },
      },
    ])
  })

  it("goes back to the app's code, and sends only the code then", async () => {
    const { sent } = mountAdmin(true)
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    await click("Helyreállító kódot használok")
    await type(RECOVERY_CODE, "abcde-fghjk")
    await click("A hitelesítő alkalmazás kódját használom")
    expect(screen.queryByLabelText(RECOVERY_CODE)).not.toBeInTheDocument()
    await type(PASSWORD, "jó jelszó")
    await type(CODE, "654321")
    await click("Kikapcsolás")
    await waitFor(() => expect(shown).toHaveTextContent(OFF))
    expect(sent).toEqual([
      {
        path: "disable",
        body: { current_password: "jó jelszó", code: "654321" },
      },
    ])
  })

  it("asks for a new set with the password and a code, shows it once, and keeps two-factor on", async () => {
    const { sent } = mountAdmin(
      true,
      refusal(401, "invalid_credentials", "code")
    )
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    expect(shown).toHaveTextContent(
      "Ha nem éred el a hitelesítő alkalmazást, egy helyreállító kóddal is bejelentkezhetsz."
    )
    await click("Új helyreállító kódok")
    const request = screen.getByTestId("recovery-codes-request")
    expect(request).toHaveTextContent(
      "A régi kódok ezzel érvénytelenné válnak."
    )
    // One form at a time: the turn-off is gone meanwhile.
    expect(screen.queryByRole("button", { name: "Kikapcsolás" })).toBeNull()
    for (const label of [PASSWORD, CODE]) {
      expect(screen.getByLabelText(label)).toBeRequired()
    }
    // No recovery code stands in for the code here.
    expect(
      screen.queryByRole("button", { name: "Helyreállító kódot használok" })
    ).toBeNull()

    await type(PASSWORD, "jó jelszó")
    await type(CODE, "000000")
    await click("Új kódok kérése")
    await waitFor(() =>
      expect(screen.getByLabelText(CODE)).toHaveAccessibleDescription(
        /A kód hibás, vagy már felhasználtad./
      )
    )
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()

    await type(CODE, "123456")
    await click("Új kódok kérése")
    expect(
      await screen.findByText(
        "Új helyreállító kódokat kaptál; a régiek már nem érvényesek."
      )
    ).toBeInTheDocument()
    const codes = screen.getByTestId("recovery-codes")
    expect(
      within(codes)
        .getAllByRole("listitem")
        .map((item) => item.textContent)
    ).toEqual(NEW_CODES.map(formatRecoveryCode))
    expect(shown).toHaveTextContent(ON)
    await click("Elmentettem a kódokat")
    expect(screen.queryByTestId("recovery-codes")).not.toBeInTheDocument()
    expect(screen.getByRole("button", { name: "Kikapcsolás" })).toBeVisible()
    expect(sent).toEqual([
      {
        path: "recovery-codes",
        body: { current_password: "jó jelszó", code: "000000" },
      },
      {
        path: "recovery-codes",
        body: { current_password: "jó jelszó", code: "123456" },
      },
    ])
  })

  it("goes back to the turn-off on „Mégse”, and shows an unanswered request above the form", async () => {
    const { sent } = mountAdmin(
      true,
      new Response("<html></html>", { status: 502 })
    )
    const shown = await section()
    await waitFor(() => expect(shown).toHaveTextContent(ON))
    await click("Új helyreállító kódok")
    await click("Mégse")
    expect(screen.queryByTestId("recovery-codes-request")).toBeNull()
    expect(screen.getByRole("button", { name: "Kikapcsolás" })).toBeVisible()
    expect(sent).toEqual([])

    await click("Új helyreállító kódok")
    await type(PASSWORD, "jó jelszó")
    await type(CODE, "123456")
    await click("Új kódok kérése")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Nem tudjuk, sikerült-e az új kódok kérése."
    )
    expect(screen.queryByTestId("recovery-codes")).not.toBeInTheDocument()
  })
})

describe("TwoFactorSection, when an input was corrected before its refusal came", () => {
  const RECOVERY = "Helyreállító kódot használok"
  const WRONG_CODE =
    "A kód hibás. Írd be a hitelesítő alkalmazás által most mutatott kódot!"
  const USED_CODE =
    "A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját!"

  /** Opens „Új helyreállító kódok”. */
  const askForCodes = () => click("Új helyreállító kódok")

  it.each<
    [
      string,
      boolean,
      () => Promise<void>,
      string,
      string,
      () => Response,
      string,
      string,
    ]
  >([
    [
      "the code of the set-up",
      false,
      async () => {
        await click("Bekapcsolás")
        await screen.findByTestId("totp-secret")
      },
      CODE,
      "Megerősítés",
      () => refusal(422, "totp.code_wrong", "code"),
      "Hatjegyű kód",
      WRONG_CODE,
    ],
    [
      "the password of the set-up",
      false,
      async () => {
        await click("Bekapcsolás")
        await screen.findByTestId("totp-secret")
      },
      PASSWORD,
      "Megerősítés",
      () => refusal(401, "invalid_credentials", "current_password"),
      "Jelenlegi jelszó",
      "A jelenlegi jelszó hibás.",
    ],
    [
      "the code for new recovery codes",
      true,
      askForCodes,
      CODE,
      "Új kódok kérése",
      () => refusal(401, "invalid_credentials", "code"),
      "Hatjegyű kód",
      USED_CODE,
    ],
    [
      "the code of the turn-off",
      true,
      async () => undefined,
      CODE,
      "Kikapcsolás",
      () => refusal(401, "invalid_credentials", "code"),
      "Hatjegyű kód",
      USED_CODE,
    ],
    [
      "the recovery code of the turn-off",
      true,
      () => click(RECOVERY),
      RECOVERY_CODE,
      "Kikapcsolás",
      () => refusal(401, "invalid_credentials", "recovery_code"),
      "Helyreállító kód",
      "A helyreállító kód hibás, vagy már felhasználtad.",
    ],
  ])(
    "says so above the form, and sends the corrected value next: %s",
    async (_what, enabled, open, label, button, refused, name, message) => {
      const answer = held<Response>()
      const { sent } = mountAdmin(
        enabled,
        ...(enabled ? [] : [Response.json(STARTED)]),
        answer.promise
      )
      await section()
      await open()
      const code = label === PASSWORD ? CODE : label
      await type(PASSWORD, "jelszó")
      await type(code, "111111")
      await click(button)
      const before = sent.length
      await type(label, "222222")
      answer.letGo(refused())
      await waitFor(() => {
        expect(screen.getByRole("button", { name: button })).toBeEnabled()
      })
      await settled()

      const input = screen.getByLabelText(label)
      expect(input).not.toHaveAccessibleDescription(
        expect.stringContaining(message)
      )
      expect(input).toHaveValue("222222")
      expect(
        within(await section()).getByText(
          `A mentés nem sikerült. ${name}: ${message} Ha közben már javítottad, mentsd el újra!`
        )
      ).toBeVisible()

      await click(button)
      await waitFor(() => {
        expect(sent).toHaveLength(before + 1)
      })
      expect(Object.values(sent[before]?.body as object)).toContain("222222")
    }
  )

  it("shows the refusal at its input when the other one was changed", async () => {
    const answer = held<Response>()
    mountAdmin(true, answer.promise)
    await section()
    await type(PASSWORD, "jelszó")
    await type(CODE, "111111")
    await click("Kikapcsolás")
    await type(PASSWORD, "másik jelszó")
    answer.letGo(refusal(401, "invalid_credentials", "code"))
    await waitFor(() => {
      expect(screen.getByLabelText(CODE)).toHaveAccessibleDescription(
        expect.stringContaining(USED_CODE)
      )
    })
    expect(screen.queryByText(/^A mentés nem sikerült\./)).toBeNull()
  })
})

describe("formatRecoveryCode", () => {
  it("shows a code in two groups of five", () => {
    expect(formatRecoveryCode("019ahjyz0z")).toBe("019ah-jyz0z")
    expect(formatRecoveryCode("abcde")).toBe("abcde")
    expect(formatRecoveryCode("")).toBe("")
  })

  it("keeps every character in order, with one hyphen after the fifth", () => {
    fc.assert(
      fc.property(fc.string(), (code) => {
        const shown = formatRecoveryCode(code)
        if (code.length <= 5) {
          expect(shown).toBe(code)
        } else {
          expect(shown.slice(0, 5)).toBe(code.slice(0, 5))
          expect(shown[5]).toBe("-")
          expect(shown.slice(6)).toBe(code.slice(5))
        }
      })
    )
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
