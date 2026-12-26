/**
 * The sign-in screen with the real auth provider over a `fetch` stub: its
 * Hungarian strings, its required fields, which nothing but the user fills,
 * and the message it shows for each kind of failed sign-in (ADR 0006 §4,
 * ADR 0021 §4), and the code step of an account with two-factor on (§4).
 * Which page a sign-in opens is tested through the whole admin
 * (`sign-out-flows.test.tsx`).
 */
import { act, render, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { QueryClient } from "@tanstack/react-query"
import { CoreAdminContext, TestMemoryRouter, memoryStore } from "ra-core"
import { toast } from "sonner"
import { describe, expect, it, vi } from "vitest"

import { noteOwnSave, ownVersion } from "@/data-provider/stale-save"
import { noteSavedBody, savedBodyAt } from "@/data-provider/saved-bodies"
import { createI18nProvider } from "@/i18n/provider"
import { ADMIN_BASENAME } from "@/router"
import { held, settled } from "@/test/saved-form"

import { createAuthProvider, SignInError } from "./auth-provider"
import { createSessionExpiry } from "./session-expiry"
import { SIGN_IN_PATH } from "./sign-in-navigation"
import { createSignInPage, signInErrorMessage } from "./SignInPage"

const SHA = "0123456789abcdef0123456789abcdef01234567"

/** Two versions of a label: one that this page saved over, and its answer. */
const [V1, V2] = ["2026-11-30T08:00:00.000001Z", "2026-11-30T08:00:00.000002Z"]

/** The body that this page's save of post 7 stored at version `V2`. */
const SAVED_BODY = { kind: "written", content: "<p>Régi</p>" } as const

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
 * Renders the sign-in page inside ra-core's admin context, with the real auth
 * provider calling `fetch`.
 *
 * @param fetch - the stub that answers the sign-in.
 * @param location - the query or the state of the page's location.
 * @returns ra-core's store and query client, each with something in it.
 */
function renderSignInPage(
  fetch: typeof globalThis.fetch,
  location: { search?: string; state?: unknown } = {}
) {
  const authProvider = createAuthProvider({
    apiBaseUrl: "/api/admin",
    fetch,
    sessionExpiry: createSessionExpiry(),
  })
  const SignInPage = createSignInPage(SHA, authProvider.hadSession)
  const store = memoryStore({ "labels.selectedIds": [1] })
  const queryClient = new QueryClient()
  queryClient.setQueryData(["labels"], "Próbacímke")
  render(
    <TestMemoryRouter
      initialEntries={[{ pathname: SIGN_IN_PATH, ...location }]}
    >
      <CoreAdminContext
        basename={ADMIN_BASENAME}
        authProvider={authProvider}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        store={store}
        queryClient={queryClient}
      >
        <SignInPage />
      </CoreAdminContext>
    </TestMemoryRouter>
  )
  return { store, queryClient }
}

/**
 * Fills both fields and submits the form.
 *
 * @param email - the address to type.
 * @param password - the password to type.
 */
async function signIn(email: string, password: string) {
  const user = userEvent.setup()
  await user.type(screen.getByLabelText(/E-mail-cím/), email)
  await user.type(screen.getByLabelText(/Jelszó/), password)
  await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
}

/**
 * A `fetch` stub for an account with two-factor on: the password step
 * answers `totp`, and the code step answers `codeAnswers` in turn.
 *
 * @param codeAnswers - the answers of `/auth/totp`, in order.
 * @returns the stub.
 */
function twoFactorFetch(...codeAnswers: (Response | Promise<Response>)[]) {
  return vi.fn<typeof globalThis.fetch>(async (input) => {
    if (String(input).endsWith("/auth/login")) {
      return json(200, { step: "totp" })
    }
    const answer = codeAnswers.shift()
    if (answer === undefined) {
      throw new Error("the test gave no more answers")
    }
    return answer
  })
}

/**
 * An error envelope as the server writes it.
 *
 * @param status - the HTTP status.
 * @param error - the code.
 * @param field - the field it names.
 * @returns the answer.
 */
function refusal(status: number, error: string, field: string | null = null) {
  return json(status, { error, description: "d", field, params: {} })
}

/**
 * Types `code` into the code step and submits it.
 *
 * @param code - the code to type.
 */
async function enterCode(code: string) {
  const user = userEvent.setup()
  await user.type(await screen.findByLabelText(/Hatjegyű kód/), code)
  await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
}

describe("SignInPage", () => {
  it("renders the Hungarian heading, fields, button and source link", () => {
    renderSignInPage(vi.fn())
    expect(
      screen.getByRole("heading", { level: 1, name: "Bejelentkezés" })
    ).toBeInTheDocument()
    expect(screen.getByText("Verseghy-admin")).toBeInTheDocument()
    expect(
      screen.getByText("Jelentkezz be a szerkesztőfelület használatához.")
    ).toBeInTheDocument()
    const email = screen.getByLabelText(/E-mail-cím/)
    expect(email).toHaveAttribute("type", "email")
    expect(email).toHaveAttribute("autocomplete", "username")
    const password = screen.getByLabelText(/Jelszó/)
    expect(password).toHaveAttribute("type", "password")
    expect(password).toHaveAttribute("autocomplete", "current-password")
    for (const input of [email, password]) {
      expect(input).toBeRequired()
    }
    expect(screen.getAllByText("*")).toHaveLength(2)
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
    // The browser's own validation would speak the browser's language.
    expect(email.closest("form")).toHaveAttribute("novalidate")
    // AGPL-3.0 §13: the source offer is on the one page without a session.
    const footer = screen.getByRole("contentinfo")
    expect(
      within(footer).getByRole("link", { name: "Forráskód" })
    ).toHaveAttribute(
      "href",
      `https://github.com/Verseghy/website_backend3/tree/${SHA}`
    )
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  })

  it("requires both fields, in Hungarian, before it sends anything", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>()
    renderSignInPage(fetch)
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findAllByText("Kötelező")).toHaveLength(2)
    expect(fetch).not.toHaveBeenCalled()
  })

  const FILLED = { email: "idegen@example.test", password: "idegen jelszó" }
  it.each([
    [
      "query",
      { search: `?source=${encodeURIComponent(JSON.stringify(FILLED))}` },
    ],
    ["state", { state: { record: FILLED } }],
  ])("takes no value from the location's %s", async (_, location) => {
    const fetch = vi.fn<typeof globalThis.fetch>()
    renderSignInPage(fetch, location)
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findAllByText("Kötelező")).toHaveLength(2)
    expect(screen.getByLabelText(/E-mail-cím/)).toHaveValue("")
    expect(screen.getByLabelText(/Jelszó/)).toHaveValue("")
    expect(fetch).not.toHaveBeenCalled()
  })

  it("posts the typed address and password to the sign-in endpoint", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () =>
      json(200, { step: "done" })
    )
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(1))
    const [url, init] = fetch.mock.calls[0]
    expect(url).toBe("/api/admin/auth/login")
    expect(JSON.parse(String(init?.body))).toEqual({
      email: "proba@example.test",
      password: "titkos jelszó",
    })
  })

  it("empties ra-core's store and query cache, forgets the own saves and closes the notices when the sign-in succeeds", async () => {
    const { store, queryClient } = renderSignInPage(async () =>
      json(200, { step: "done" })
    )
    noteOwnSave("/labels", 1, V1, V2)
    noteSavedBody("posts", 7, V2, SAVED_BODY)
    act(() => {
      toast("A lomtárba került: „Próbacímke”.")
    })
    expect(await screen.findByText(/^A lomtárba került/)).toBeInTheDocument()
    await signIn("proba@example.test", "titkos jelszó")
    await waitFor(() =>
      expect(queryClient.getQueryData(["labels"])).toBeUndefined()
    )
    expect(toast.getToasts()).toEqual([])
    expect(store.getItem("labels.selectedIds")).toBeUndefined()
    // The next account's forms are never based on this page's saves.
    expect(ownVersion("/labels", 1, V1)).toBe(V1)
    // Nor does its post form show a body that this page saved.
    expect(savedBodyAt("posts", 7, V2)).toBeUndefined()
  })

  it("shows the one generic message for a wrong address or password, and empties nothing", async () => {
    const { store, queryClient } = renderSignInPage(async () =>
      json(401, {
        error: "invalid_credentials",
        description: "The e-mail address or the password is wrong.",
        field: null,
        params: {},
      })
    )
    noteOwnSave("/labels", 1, V1, V2)
    noteSavedBody("posts", 7, V2, SAVED_BODY)
    await signIn("proba@example.test", "rossz jelszó")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Hibás e-mail-cím vagy jelszó."
    )
    expect(store.getItem("labels.selectedIds")).toEqual([1])
    expect(queryClient.getQueryData(["labels"])).toBe("Próbacímke")
    expect(ownVersion("/labels", 1, V1)).toBe(V2)
    expect(savedBodyAt("posts", 7, V2)).toBe(SAVED_BODY)
    // The form keeps what was typed, so the user can correct it.
    expect(screen.getByLabelText(/E-mail-cím/)).toHaveValue(
      "proba@example.test"
    )
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
  })

  it.each([
    [422, "invalid_body", "A kérés formátuma hibás."],
    [413, "body_too_large", "Az elküldött adat túl nagy."],
    [
      429,
      "too_many_attempts",
      "Túl sok sikertelen próbálkozás. Próbáld újra később!",
    ],
    [
      503,
      "server_busy",
      "A szerver most túl van terhelve. Próbáld újra néhány másodperc múlva!",
    ],
  ])(
    "shows the envelope's message for a %i %s",
    async (status, error, text) => {
      renderSignInPage(async () =>
        json(status, { error, description: "d", field: null, params: {} })
      )
      await signIn("proba@example.test", "jelszó")
      expect(await screen.findByRole("alert")).toHaveTextContent(text)
    }
  )

  it("shows the server's text for a code this build does not know", async () => {
    renderSignInPage(async () =>
      json(418, {
        error: "no_such_code",
        description: "The server's English text.",
        field: null,
        params: {},
      })
    )
    await signIn("proba@example.test", "jelszó")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "The server's English text."
    )
  })

  it("shows the generic failure when the server cannot be reached", async () => {
    renderSignInPage(async () => {
      throw new TypeError("Failed to fetch")
    })
    await signIn("proba@example.test", "jelszó")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A bejelentkezés most nem sikerült. Próbáld újra később!"
    )
  })

  it("disables the button while the sign-in is under way and clears an old failure", async () => {
    let answer: (response: Response) => void = () => {}
    const fetch = vi
      .fn<typeof globalThis.fetch>()
      .mockResolvedValueOnce(
        json(401, {
          error: "invalid_credentials",
          description: "d",
          field: null,
          params: {},
        })
      )
      .mockImplementationOnce(
        () =>
          new Promise<Response>((resolve) => {
            answer = resolve
          })
      )
    renderSignInPage(fetch)
    await signIn("proba@example.test", "rossz")
    await screen.findByRole("alert")

    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))

    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Bejelentkezés" })
      ).toBeDisabled()
    )
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    answer(
      json(401, {
        error: "invalid_credentials",
        description: "d",
        field: null,
        params: {},
      })
    )
    expect(await screen.findByRole("alert")).toBeInTheDocument()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
  })
})

describe("SignInPage, the code step", () => {
  it("asks for the code after a right password, and signs in with it", async () => {
    const fetch = twoFactorFetch(json(200, { step: "done" }))
    const { store, queryClient } = renderSignInPage(fetch)
    noteOwnSave("/labels", 1, V1, V2)
    await signIn("proba@example.test", "titkos jelszó")

    expect(
      await screen.findByRole("heading", {
        level: 1,
        name: "Kétlépcsős azonosítás",
      })
    ).toBeInTheDocument()
    expect(
      screen.getByText(
        "Írd be a hitelesítő alkalmazásod által most mutatott hatjegyű kódot."
      )
    ).toBeInTheDocument()
    const code = screen.getByLabelText(/Hatjegyű kód/)
    expect(code).toHaveAttribute("autocomplete", "one-time-code")
    expect(code).toHaveAttribute("inputmode", "numeric")
    expect(code).toBeRequired()
    expect(screen.queryByLabelText(/Jelszó/)).not.toBeInTheDocument()
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    // No session yet: nothing of the old page is emptied.
    expect(store.getItem("labels.selectedIds")).toEqual([1])
    expect(ownVersion("/labels", 1, V1)).toBe(V2)

    await enterCode("123 456")
    await waitFor(() =>
      expect(queryClient.getQueryData(["labels"])).toBeUndefined()
    )
    expect(store.getItem("labels.selectedIds")).toBeUndefined()
    // The next account's forms are never based on this page's saves.
    expect(ownVersion("/labels", 1, V1)).toBe(V1)
    expect(fetch).toHaveBeenCalledTimes(2)
    const [url, init] = fetch.mock.calls[1]
    expect(url).toBe("/api/admin/auth/totp")
    expect(init?.method).toBe("POST")
    expect(JSON.parse(String(init?.body))).toEqual({ code: "123 456" })
  })

  it("requires the code, in Hungarian, before it sends it", async () => {
    const fetch = twoFactorFetch()
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await screen.findByLabelText(/Hatjegyű kód/)
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByText("Kötelező")).toBeInTheDocument()
    expect(fetch).toHaveBeenCalledTimes(1)
  })

  it("keeps the code step for a wrong code, with the code emptied", async () => {
    renderSignInPage(
      twoFactorFetch(refusal(401, "invalid_credentials", "code"))
    )
    await signIn("proba@example.test", "titkos jelszó")
    await enterCode("111111")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját!"
    )
    expect(screen.getByLabelText(/Hatjegyű kód/)).toHaveValue("")
    expect(
      screen.getByRole("heading", { level: 1, name: "Kétlépcsős azonosítás" })
    ).toBeInTheDocument()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
  })

  it.each([
    [429, "too_many_attempts", null, "Túl sok sikertelen próbálkozás."],
    [422, "totp.code_malformed", "code", "A kód hat számjegyből áll."],
  ])(
    "shows the envelope's message for a %i %s and keeps the code step",
    async (status, error, field, text) => {
      renderSignInPage(twoFactorFetch(refusal(status, error, field)))
      await signIn("proba@example.test", "titkos jelszó")
      await enterCode("123456")
      expect(await screen.findByRole("alert")).toHaveTextContent(text)
      expect(screen.getByLabelText(/Hatjegyű kód/)).toBeInTheDocument()
    }
  )

  it("goes back to the password, with the address kept, when the code step has run out", async () => {
    renderSignInPage(twoFactorFetch(refusal(401, "unauthorized")))
    await signIn("proba@example.test", "titkos jelszó")
    await enterCode("123456")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Lejárt a kód megadására szánt idő, vagy közben megváltozott a fiók. Jelentkezz be újra a jelszavaddal!"
    )
    expect(
      screen.getByRole("heading", { level: 1, name: "Bejelentkezés" })
    ).toBeInTheDocument()
    expect(screen.getByLabelText(/E-mail-cím/)).toHaveValue(
      "proba@example.test"
    )
    expect(screen.getByLabelText(/Jelszó/)).toHaveValue("")
    expect(screen.queryByLabelText(/Hatjegyű kód/)).not.toBeInTheDocument()
  })

  it("goes back to the password on „Vissza”, without a message", async () => {
    const fetch = twoFactorFetch()
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await screen.findByLabelText(/Hatjegyű kód/)
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Vissza" }))
    expect(
      screen.getByRole("heading", { level: 1, name: "Bejelentkezés" })
    ).toBeInTheDocument()
    expect(screen.getByLabelText(/E-mail-cím/)).toHaveValue(
      "proba@example.test"
    )
    expect(screen.getByLabelText(/Jelszó/)).toHaveValue("")
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    expect(fetch).toHaveBeenCalledTimes(1)
  })
})

describe("SignInPage, a recovery code at the code step", () => {
  /** Switches the code step to the recovery code. */
  async function useRecoveryCode() {
    await screen.findByLabelText(/Hatjegyű kód/)
    await userEvent
      .setup()
      .click(
        screen.getByRole("button", { name: "Helyreállító kódot használok" })
      )
  }

  /**
   * Types `code` into the recovery code's input and submits it.
   *
   * @param code - the code to type.
   */
  async function enterRecoveryCode(code: string) {
    const user = userEvent.setup()
    const input = screen.getByLabelText(/Helyreállító kód/)
    await user.clear(input)
    await user.type(input, code)
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
  }

  it("signs in with a recovery code in place of the code, and sends only it", async () => {
    const fetch = twoFactorFetch(json(200, { step: "done" }))
    const { store } = renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await useRecoveryCode()
    expect(
      screen.getByText(
        "Írd be az egyik helyreállító kódodat. Mindegyik kód csak egyszer használható."
      )
    ).toBeInTheDocument()
    expect(screen.queryByLabelText(/Hatjegyű kód/)).not.toBeInTheDocument()
    const input = screen.getByLabelText(/Helyreállító kód/)
    expect(input).toBeRequired()
    expect(input).toHaveAttribute("autocomplete", "off")

    await enterRecoveryCode("ABCDE-fghjk")
    await waitFor(() =>
      expect(store.getItem("labels.selectedIds")).toBeUndefined()
    )
    expect(fetch).toHaveBeenCalledTimes(2)
    const [url, init] = fetch.mock.calls[1]
    expect(url).toBe("/api/admin/auth/totp")
    expect(JSON.parse(String(init?.body))).toEqual({
      recovery_code: "ABCDE-fghjk",
    })
  })

  it("requires the recovery code, in Hungarian, before it sends it", async () => {
    const fetch = twoFactorFetch()
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await useRecoveryCode()
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByText("Kötelező")).toBeInTheDocument()
    expect(fetch).toHaveBeenCalledTimes(1)
  })

  it("keeps the code step and what was typed for a wrong or used recovery code", async () => {
    const fetch = twoFactorFetch(
      refusal(401, "invalid_credentials", "recovery_code"),
      refusal(422, "totp.recovery_code_malformed", "recovery_code"),
      json(200, { step: "done" })
    )
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await useRecoveryCode()
    await enterRecoveryCode("abcde-fghjz")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A helyreállító kód hibás, vagy már felhasználtad."
    )
    // Copied from paper: kept for a fix.
    expect(screen.getByLabelText(/Helyreállító kód/)).toHaveValue("abcde-fghjz")
    await enterRecoveryCode("abcde-fghj")
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A helyreállító kód tíz betűből és számjegyből áll."
    )
    await enterRecoveryCode("abcde-fghjk")
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(4))
    expect(JSON.parse(String(fetch.mock.calls[3][1]?.body))).toEqual({
      recovery_code: "abcde-fghjk",
    })
  })

  it("goes back to the app's code, and a new code step starts with it", async () => {
    const fetch = twoFactorFetch(json(200, { step: "done" }))
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await useRecoveryCode()
    const user = userEvent.setup()
    await user.click(
      screen.getByRole("button", {
        name: "A hitelesítő alkalmazás kódját használom",
      })
    )
    expect(screen.queryByLabelText(/Helyreállító kód/)).not.toBeInTheDocument()
    expect(
      screen.getByText(
        "Írd be a hitelesítő alkalmazásod által most mutatott hatjegyű kódot."
      )
    ).toBeInTheDocument()
    // „Vissza” and a right password again: the code step asks for the
    // app's code first.
    await useRecoveryCode()
    await user.click(screen.getByRole("button", { name: "Vissza" }))
    // The address is kept.
    await user.type(screen.getByLabelText(/Jelszó/), "titkos jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByLabelText(/Hatjegyű kód/)).toBeInTheDocument()
    await enterCode("123456")
    await waitFor(() => expect(fetch).toHaveBeenCalledTimes(3))
    expect(JSON.parse(String(fetch.mock.calls[2][1]?.body))).toEqual({
      code: "123456",
    })
  })
})

describe("SignInPage, a code that is typed while the last one is checked", () => {
  const CODE = /Hatjegyű kód/
  const RECOVERY_CODE = /Helyreállító kód/
  const USED =
    "A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját!"

  const signInButton = () =>
    screen.getByRole("button", { name: "Bejelentkezés" })

  /**
   * Sends a first code, types `next` in its place while the server holds the
   * answer back, and then lets the answer go.
   *
   * @param label - the code's input: the app's or a recovery code's.
   * @param first - the code that is sent.
   * @param next - what is typed in its place.
   * @param refused - the answer to the first one.
   * @returns the input, and the stub, which accepts the code after it.
   */
  async function typeDuringTheCheck(
    label: RegExp,
    first: string,
    next: string,
    refused: Response
  ) {
    const answer = held<Response>()
    const fetch = twoFactorFetch(answer.promise, json(200, { step: "done" }))
    renderSignInPage(fetch)
    await signIn("proba@example.test", "titkos jelszó")
    await screen.findByLabelText(CODE)
    if (label === RECOVERY_CODE) {
      await userEvent.click(
        screen.getByRole("button", { name: "Helyreállító kódot használok" })
      )
    }
    const input = screen.getByLabelText(label)
    await userEvent.type(input, `${first}{Enter}`)
    await waitFor(() => expect(signInButton()).toBeDisabled())
    await userEvent.clear(input)
    await userEvent.type(input, next)
    // Under way until here.
    expect(signInButton()).toBeDisabled()
    answer.letGo(refused)
    await waitFor(() => expect(signInButton()).toBeEnabled())
    await settled()
    return { input, fetch }
  }

  it.each([
    [
      "the app's next code",
      CODE,
      ["111111", "222222"],
      () => refusal(401, "invalid_credentials", "code"),
      `Hatjegyű kód: ${USED}`,
      { code: "222222" },
    ],
    [
      "a corrected recovery code",
      RECOVERY_CODE,
      ["abcde-fghjz", "abcde-fghjk"],
      () => refusal(401, "invalid_credentials", "recovery_code"),
      "Helyreállító kód: A helyreállító kód hibás, vagy már felhasználtad.",
      { recovery_code: "abcde-fghjk" },
    ],
  ])(
    "keeps %s, says which one was refused, and sends it with the next press",
    async (_what, label, [first, next], refused, reason, body) => {
      const { input, fetch } = await typeDuringTheCheck(
        label,
        first,
        next,
        refused()
      )
      expect(input).toHaveValue(next)
      expect(input).toHaveFocus()
      expect(screen.getByRole("alert").textContent).toBe(
        `A művelet nem sikerült. ${reason} Ha közben már javítottad, küldd el újra!`
      )

      await userEvent.keyboard("{Enter}")
      await waitFor(() => expect(fetch).toHaveBeenCalledTimes(3))
      expect(JSON.parse(String(fetch.mock.calls[2][1]?.body))).toEqual(body)
      expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    }
  )

  it("keeps the part of the next code that is there", async () => {
    const { input } = await typeDuringTheCheck(
      CODE,
      "111111",
      "22",
      refusal(401, "invalid_credentials", "code")
    )
    expect(input).toHaveValue("22")
    await userEvent.type(input, "2222")
    expect(input).toHaveValue("222222")
  })

  it("does not blame the code for a refusal that is about none", async () => {
    const { input } = await typeDuringTheCheck(
      CODE,
      "111111",
      "222222",
      refusal(429, "too_many_attempts")
    )
    expect(input).toHaveValue("222222")
    expect(screen.getByRole("alert").textContent).toBe(
      "Túl sok sikertelen próbálkozás. Próbáld újra később!"
    )
  })

  it("empties the refused code when it was typed again meanwhile", async () => {
    const { input } = await typeDuringTheCheck(
      CODE,
      "111111",
      "111111",
      refusal(401, "invalid_credentials", "code")
    )
    expect(input).toHaveValue("")
    expect(input).toHaveFocus()
    expect(screen.getByRole("alert").textContent).toBe(USED)
  })
})

describe("signInErrorMessage", () => {
  it("uses the provider's message for a SignInError", () => {
    const display = { kind: "text", text: "x" } as const
    expect(signInErrorMessage(new SignInError(429, display))).toBe(display)
  })

  it.each([new Error("bug"), "text", undefined])(
    "falls back to the generic failure for %j",
    (error) => {
      expect(signInErrorMessage(error)).toEqual({
        kind: "key",
        key: "auth.sign_in.failed",
        values: {},
      })
    }
  )
})
