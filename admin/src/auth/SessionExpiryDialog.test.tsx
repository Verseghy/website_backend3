/**
 * The in-place sign-in dialog over a real retry queue, with the auth
 * provider's two calls as stubs: when it opens, what it shows in Hungarian,
 * how each way out ends the waiting requests, and that what is open on the
 * page behind it stays open (ADR 0006, "Follow-up work"; ADR 0021); and the
 * code of an account with two-factor on (ADR 0006 §4).
 */
import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import type { ReactNode } from "react"
import { describe, expect, it, vi } from "vitest"

import { keyMessage } from "@/api/error-envelope"
import {
  Dialog,
  DialogContent,
  DialogTitle,
  DialogTrigger,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { renderHungarian } from "@/test/render"
import { held } from "@/test/saved-form"

import {
  SignInError,
  SignOutError,
  TOTP_CODE_WRONG_KEY,
  TotpStepRequired,
  type ResumeOutcome,
  type SessionAccount,
} from "./auth-provider"
import { SessionExpiryDialog } from "./SessionExpiryDialog"
import { createSessionExpiry, type SessionExpiry } from "./session-expiry"

const ACCOUNT: SessionAccount = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  totpEnabled: false,
}

/** The same account with two-factor sign-in on. */
const TWO_FACTOR_ACCOUNT: SessionAccount = { ...ACCOUNT, totpEnabled: true }

/**
 * Mounts the dialog over a fresh queue.
 *
 * @param resume - the auth provider's `resumeSession` stand-in.
 * @param signOut - the confirmed sign-out's stand-in; it resolves, as for a
 *   sign-out that the server confirmed, unless the test says otherwise.
 * @param account - the account whose session ended.
 * @param page - the page beside which the layout mounts the dialog.
 * @returns the queue, the sign-out stand-in and Testing Library's render
 *   result.
 */
function mountDialog(
  resume: (password: string, code?: string) => Promise<ResumeOutcome> = vi.fn(
    async () => "resumed" as const
  ),
  signOut: () => Promise<void> = vi.fn(async () => undefined),
  account: SessionAccount = ACCOUNT,
  page: ReactNode = null
) {
  const expiry = createSessionExpiry()
  const view = renderHungarian(
    <>
      <SessionExpiryDialog
        expiry={expiry}
        account={() => account}
        resume={resume}
        signOut={signOut}
      />
      {page}
    </>
  )
  return { expiry, signOut, view }
}

/**
 * Lets a request meet a `401` in round 0, as the providers do.
 *
 * @param expiry - the queue.
 * @returns the request's wait.
 */
function expire(expiry: SessionExpiry): Promise<string> {
  let wait: Promise<string> = Promise.resolve("not started")
  act(() => {
    wait = expiry.waitForSignIn(expiry.round())
  })
  return wait
}

describe("SessionExpiryDialog", () => {
  it("shows nothing while no request waits", () => {
    mountDialog()
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
  })

  it("makes a 401 wait while it is mounted, and hands it back when it unmounts", async () => {
    const { expiry, view } = mountDialog()
    const wait = expire(expiry)
    expect(await screen.findByRole("dialog")).toBeInTheDocument()

    view.unmount()
    await expect(wait).resolves.toBe("abandoned")
    // Unmounted, nothing waits any more.
    await expect(expiry.waitForSignIn(expiry.round())).resolves.toBe(
      "abandoned"
    )
  })

  it("asks in Hungarian for the password of the account whose session ended", async () => {
    const { expiry } = mountDialog()
    void expire(expiry)
    const dialog = await screen.findByRole("dialog", {
      name: "Lejárt a munkamenet",
    })
    expect(dialog).toHaveAccessibleDescription(
      "Jelentkezz be újra a jelszavaddal. Az oldal nyitva marad: amit beírtál, megmarad, és a félbemaradt művelet a bejelentkezés után folytatódik."
    )
    const email = screen.getByLabelText("E-mail-cím")
    expect(email).toHaveValue(ACCOUNT.email)
    expect(email).toHaveAttribute("readonly")
    expect(email).toHaveAttribute("autocomplete", "username")
    const password = screen.getByLabelText("Jelszó")
    expect(password).toHaveAttribute("type", "password")
    expect(password).toHaveAttribute("autocomplete", "current-password")
    // SHR-07: the marker for the eye, the state for a screen reader.
    expect(password).toBeRequired()
    expect(within(dialog).getByText("*")).toBeVisible()
    await waitFor(() => expect(password).toHaveFocus())
    expect(
      screen.getByText(
        "Ha kilépsz, a bejelentkezési oldalra jutsz, és a nem mentett módosítások elvesznek."
      )
    ).toBeInTheDocument()
    expect(screen.getByRole("button", { name: "Kilépés" })).toBeEnabled()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
    // No close button: leaving is a decision, not a dismissal.
    expect(
      screen.queryByRole("button", { name: "Bezárás" })
    ).not.toBeInTheDocument()
  })

  it("stays open on Escape, which would leave the page waiting", async () => {
    const { expiry } = mountDialog()
    void expire(expiry)
    await screen.findByRole("dialog")
    await userEvent.setup().keyboard("{Escape}")
    expect(screen.getByRole("dialog")).toBeInTheDocument()
    expect(expiry.isWaiting()).toBe(true)
  })

  it("stays open on a click beside it, which would leave the page waiting", async () => {
    const { expiry, signOut } = mountDialog()
    void expire(expiry)
    await screen.findByRole("dialog")
    const backdrop = document.querySelector('[data-slot="dialog-overlay"]')
    expect(backdrop).not.toBeNull()
    // The modal dialog makes the page behind it inert to the pointer;
    // Testing Library would refuse the click without this.
    const user = userEvent.setup({ pointerEventsCheck: 0 })
    await user.click(backdrop as Element)
    await user.click(document.body)
    expect(screen.getByRole("dialog")).toBeInTheDocument()
    expect(expiry.isWaiting()).toBe(true)
    expect(signOut).not.toHaveBeenCalled()
  })

  it("asks for the password before it signs in", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry } = mountDialog(resume)
    void expire(expiry)
    await screen.findByRole("dialog")
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(screen.getByText("Kötelező")).toBeInTheDocument()
    expect(screen.getByLabelText("Jelszó")).toHaveAttribute(
      "aria-invalid",
      "true"
    )
    expect(screen.getByLabelText("Jelszó")).toHaveAccessibleDescription(
      "Kötelező"
    )
    expect(resume).not.toHaveBeenCalled()
    expect(expiry.isWaiting()).toBe(true)
  })

  it("signs in again, sends the waiting requests again and closes", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry } = mountDialog(resume)
    const wait = expire(expiry)
    await screen.findByRole("dialog")

    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    await expect(wait).resolves.toBe("resumed")
    expect(resume).toHaveBeenCalledExactlyOnceWith("helyes jelszó")
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    )
    expect(expiry.round()).toBe(1)
  })

  it("leaves a popup of the page open, with what was typed into it", async () => {
    const { expiry } = mountDialog(
      undefined,
      undefined,
      undefined,
      <Popover>
        <PopoverTrigger>Szerző</PopoverTrigger>
        <PopoverContent>
          <Input aria-label="Keresés" />
        </PopoverContent>
      </Popover>
    )
    const user = userEvent.setup()
    const trigger = screen.getByRole("button", { name: "Szerző" })
    await user.click(trigger)
    await user.type(await screen.findByLabelText("Keresés"), "Próba")
    const wait = expire(expiry)

    // Each of these presses is outside the popup.
    await user.type(await screen.findByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    await expect(wait).resolves.toBe("resumed")
    expect(trigger).toHaveAttribute("aria-expanded", "true")
    await waitFor(() => expect(screen.getByLabelText("Keresés")).toHaveFocus())
    expect(screen.getByLabelText("Keresés")).toHaveValue("Próba")
  })

  it("leaves a dialog of the page open on Escape after a click beside it", async () => {
    const { expiry } = mountDialog(
      undefined,
      undefined,
      undefined,
      <Dialog>
        <DialogTrigger>Kép</DialogTrigger>
        <DialogContent>
          <DialogTitle>Kép</DialogTitle>
          <Input aria-label="Leírás" />
        </DialogContent>
      </Dialog>
    )
    // As above: the page behind a modal dialog is inert to the pointer.
    const user = userEvent.setup({ pointerEventsCheck: 0 })
    const trigger = screen.getByRole("button", { name: "Kép" })
    await user.click(trigger)
    const text = await screen.findByLabelText("Leírás")
    await user.type(text, "Próba")
    void expire(expiry)
    await screen.findByLabelText("Jelszó")

    // The sign-in's own backdrop, over the page's dialog. The click takes the
    // focus out of the sign-in, so the Escape is pressed inside neither dialog.
    const backdrop = [
      ...document.querySelectorAll('[data-slot="dialog-overlay"]'),
    ].at(-1)
    await user.click(backdrop as Element)
    await user.keyboard("{Escape}")
    expect(expiry.isWaiting()).toBe(true)
    expect(trigger).toHaveAttribute("aria-expanded", "true")
    expect(text).toBeInTheDocument()
    expect(text).toHaveValue("Próba")
  })

  it("asks for the code too when the account signs in with two-factor", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry } = mountDialog(resume, undefined, TWO_FACTOR_ACCOUNT)
    const wait = expire(expiry)
    const dialog = await screen.findByRole("dialog")
    const code = screen.getByLabelText("Hatjegyű kód")
    expect(code).toHaveAttribute("autocomplete", "one-time-code")
    expect(code).toHaveAttribute("inputmode", "numeric")
    expect(code).toBeRequired()
    expect(code).toHaveAccessibleDescription(
      "Az a kód, amelyet a hitelesítő alkalmazás most mutat."
    )
    expect(within(dialog).getAllByText("*")).toHaveLength(2)
    // The password still comes first.
    await waitFor(() => expect(screen.getByLabelText("Jelszó")).toHaveFocus())

    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.type(code, "123 456")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    await expect(wait).resolves.toBe("resumed")
    expect(resume).toHaveBeenCalledExactlyOnceWith("helyes jelszó", "123 456")
  })

  it("asks for the code before it signs in", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry } = mountDialog(resume, undefined, TWO_FACTOR_ACCOUNT)
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.type(screen.getByLabelText("Hatjegyű kód"), "   ")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    const code = screen.getByLabelText("Hatjegyű kód")
    expect(code).toHaveAttribute("aria-invalid", "true")
    expect(code).toHaveAccessibleDescription(
      "Az a kód, amelyet a hitelesítő alkalmazás most mutat. Kötelező"
    )
    expect(code).toHaveFocus()
    expect(screen.getByLabelText("Jelszó")).toHaveAttribute(
      "aria-invalid",
      "false"
    )
    expect(resume).not.toHaveBeenCalled()
  })

  it("shows the code input when the sign-in needs a code it did not ask for", async () => {
    // Two-factor was turned on after the page read the account.
    const resume = vi
      .fn<(password: string, code?: string) => Promise<ResumeOutcome>>()
      .mockRejectedValueOnce(new TotpStepRequired())
      .mockResolvedValueOnce("resumed")
    const { expiry } = mountDialog(resume)
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    expect(screen.queryByLabelText("Hatjegyű kód")).not.toBeInTheDocument()

    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    const code = await screen.findByLabelText("Hatjegyű kód")
    await waitFor(() => expect(code).toHaveFocus())
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
    expect(expiry.isWaiting()).toBe(true)
    expect(resume).toHaveBeenCalledExactlyOnceWith("helyes jelszó")

    await user.type(code, "123456")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    await expect(wait).resolves.toBe("resumed")
    expect(resume).toHaveBeenLastCalledWith("helyes jelszó", "123456")
  })

  it("empties the code after a failed sign-in and shows why", async () => {
    const resume = vi
      .fn<(password: string, code?: string) => Promise<ResumeOutcome>>()
      .mockRejectedValueOnce(
        new SignInError(401, keyMessage(TOTP_CODE_WRONG_KEY))
      )
    const { expiry } = mountDialog(resume, undefined, TWO_FACTOR_ACCOUNT)
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.type(screen.getByLabelText("Hatjegyű kód"), "111111")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját!"
    )
    expect(screen.getByLabelText("Hatjegyű kód")).toHaveValue("")
    // The password stays, for the next code.
    expect(screen.getByLabelText("Jelszó")).toHaveValue("helyes jelszó")
    expect(expiry.isWaiting()).toBe(true)
  })

  it.each([
    [
      "is about the code before it",
      new SignInError(401, keyMessage(TOTP_CODE_WRONG_KEY), false, "code"),
      "A művelet nem sikerült. Hatjegyű kód: A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját! Ha közben már javítottad, küldd el újra!",
    ],
    [
      "is about no code",
      new SignInError(401, keyMessage("errors.invalid_credentials")),
      "Hibás e-mail-cím vagy jelszó.",
    ],
  ])(
    "keeps a code that was typed during the sign-in, when its refusal %s",
    async (_what, error, message) => {
      const answer = held<ResumeOutcome>()
      const resume = vi
        .fn<(password: string, code?: string) => Promise<ResumeOutcome>>()
        .mockReturnValueOnce(answer.promise)
        .mockResolvedValueOnce("resumed")
      const { expiry } = mountDialog(resume, undefined, TWO_FACTOR_ACCOUNT)
      void expire(expiry)
      await userEvent.type(await screen.findByLabelText("Jelszó"), "jelszó")
      const code = screen.getByLabelText("Hatjegyű kód")
      await userEvent.type(code, "111111{Enter}")
      const signIn = screen.getByRole("button", { name: "Bejelentkezés" })
      expect(signIn).toBeDisabled()
      await userEvent.clear(code)
      await userEvent.type(code, "222222")
      answer.refuse(error)

      expect((await screen.findByRole("alert")).textContent).toBe(message)
      expect(code).toHaveValue("222222")
      expect(code).toHaveFocus()
      await userEvent.keyboard("{Enter}")
      await waitFor(() =>
        expect(resume.mock.calls).toEqual([
          ["jelszó", "111111"],
          ["jelszó", "222222"],
        ])
      )
    }
  )

  it("signs in with the Enter key too", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry } = mountDialog(resume)
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    await userEvent
      .setup()
      .type(screen.getByLabelText("Jelszó"), "helyes jelszó{Enter}")
    await expect(wait).resolves.toBe("resumed")
  })

  it("ends a session that is not the same account's before the waiting requests get their 401", async () => {
    let confirm: () => void = () => undefined
    const signOut = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          confirm = resolve
        })
    )
    const { expiry } = mountDialog(
      vi.fn(async () => "restart" as const),
      signOut
    )
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    await waitFor(() => expect(signOut).toHaveBeenCalledTimes(1))
    // Until the server confirms the sign-out, nothing is handed back, and
    // neither way out can be taken twice.
    expect(expiry.isWaiting()).toBe(true)
    expect(screen.getByRole("button", { name: "Kilépés" })).toBeDisabled()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeDisabled()
    act(() => {
      confirm()
    })
    await expect(wait).resolves.toBe("abandoned")
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    )
  })

  it("keeps the requests waiting when the sign-out after a restart is not confirmed", async () => {
    const signOut = vi
      .fn<() => Promise<void>>()
      .mockRejectedValueOnce(
        new SignOutError(500, keyMessage("auth.sign_out.failed"))
      )
    const { expiry } = mountDialog(
      vi.fn(async () => "restart" as const),
      signOut
    )
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))

    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A kijelentkezés nem sikerült, továbbra is be vagy jelentkezve. Próbáld újra!"
    )
    expect(expiry.isWaiting()).toBe(true)
    expect(screen.getByRole("button", { name: "Kilépés" })).toBeEnabled()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()
  })

  it("keeps the requests waiting after a failed sign-in, with the sign-in screen's message", async () => {
    const resume = vi
      .fn<(password: string) => Promise<ResumeOutcome>>()
      .mockRejectedValueOnce(
        new SignInError(401, keyMessage("errors.invalid_credentials"))
      )
      .mockResolvedValueOnce("resumed")
    const { expiry } = mountDialog(resume)
    const wait = expire(expiry)
    await screen.findByRole("dialog")

    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "rossz jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Hibás e-mail-cím vagy jelszó."
    )
    expect(expiry.isWaiting()).toBe(true)
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeEnabled()

    await user.clear(screen.getByLabelText("Jelszó"))
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    await expect(wait).resolves.toBe("resumed")
    expect(resume).toHaveBeenLastCalledWith("helyes jelszó")
  })

  it("shows the server's own text for a code this build does not know", async () => {
    const { expiry } = mountDialog(
      vi.fn(async () => {
        throw new SignInError(429, {
          kind: "text",
          text: "Too many attempts; try again later.",
        })
      })
    )
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "Too many attempts; try again later."
    )
  })

  it("shows the generic failure for anything but a SignInError", async () => {
    const { expiry } = mountDialog(
      vi.fn(async () => {
        throw new Error("a programming error")
      })
    )
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(await screen.findByRole("alert")).toHaveTextContent(
      "A bejelentkezés most nem sikerült. Próbáld újra később!"
    )
  })

  it("disables both ways out while the sign-in is on its way", async () => {
    let finish: (outcome: ResumeOutcome) => void = () => undefined
    const { expiry } = mountDialog(
      () =>
        new Promise<ResumeOutcome>((resolve) => {
          finish = resolve
        })
    )
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeDisabled()
    expect(screen.getByRole("button", { name: "Kilépés" })).toBeDisabled()
    act(() => {
      finish("resumed")
    })
    await expect(wait).resolves.toBe("resumed")
  })

  it("signs out on „Kilépés”, then gives the waiting requests their 401", async () => {
    const resume = vi.fn(async () => "resumed" as const)
    const { expiry, signOut } = mountDialog(resume)
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Kilépés" }))
    await expect(wait).resolves.toBe("abandoned")
    expect(signOut).toHaveBeenCalledTimes(1)
    expect(resume).not.toHaveBeenCalled()
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    )
  })

  it("disables both ways out while the sign-out is on its way, and keeps the requests waiting", async () => {
    let confirm: () => void = () => undefined
    const signOut = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          confirm = resolve
        })
    )
    const { expiry } = mountDialog(undefined, signOut)
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.click(screen.getByRole("button", { name: "Kilépés" }))
    expect(screen.getByRole("button", { name: "Kilépés" })).toBeDisabled()
    expect(screen.getByRole("button", { name: "Bejelentkezés" })).toBeDisabled()
    expect(expiry.isWaiting()).toBe(true)
    act(() => {
      confirm()
    })
    await expect(wait).resolves.toBe("abandoned")
    expect(signOut).toHaveBeenCalledTimes(1)
  })

  it.each([
    [
      "the provider's message",
      new SignOutError(403, keyMessage("errors.forbidden")),
      "Nincs jogosultságod ehhez a művelethez.",
    ],
    [
      "the generic failure for anything but a SignOutError",
      new TypeError("Failed to fetch"),
      "A kijelentkezés nem sikerült, továbbra is be vagy jelentkezve. Próbáld újra!",
    ],
  ])(
    "stays open with %s when the server did not confirm the sign-out",
    async (_case, failure, text) => {
      const signOut = vi
        .fn<() => Promise<void>>()
        .mockRejectedValueOnce(failure)
        .mockResolvedValueOnce(undefined)
      const { expiry } = mountDialog(undefined, signOut)
      const wait = expire(expiry)
      await screen.findByRole("dialog")
      const user = userEvent.setup()
      await user.click(screen.getByRole("button", { name: "Kilépés" }))

      expect(await screen.findByRole("alert")).toHaveTextContent(text)
      // The cookie may still hold a session: no sign-in page yet.
      expect(expiry.isWaiting()).toBe(true)
      expect(screen.getByRole("button", { name: "Kilépés" })).toBeEnabled()

      // A second try that the server confirms leaves.
      await user.click(screen.getByRole("button", { name: "Kilépés" }))
      await expect(wait).resolves.toBe("abandoned")
      expect(signOut).toHaveBeenCalledTimes(2)
    }
  )

  it("starts over with an empty password and no message when it opens again", async () => {
    const resume = vi
      .fn<(password: string) => Promise<ResumeOutcome>>()
      .mockRejectedValueOnce(
        new SignInError(401, keyMessage("errors.invalid_credentials"))
      )
      .mockResolvedValueOnce("resumed")
    const { expiry } = mountDialog(resume)
    void expire(expiry)
    await screen.findByRole("dialog")
    const user = userEvent.setup()
    await user.type(screen.getByLabelText("Jelszó"), "rossz jelszó")
    await user.click(screen.getByRole("button", { name: "Bejelentkezés" }))
    await screen.findByRole("alert")
    await user.clear(screen.getByLabelText("Jelszó"))
    await user.type(screen.getByLabelText("Jelszó"), "helyes jelszó{Enter}")
    await waitFor(() =>
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
    )

    // The session ends again later.
    void expire(expiry)
    await screen.findByRole("dialog")
    expect(screen.getByLabelText("Jelszó")).toHaveValue("")
    expect(screen.queryByRole("alert")).not.toBeInTheDocument()
  })

  it("does not open again after „Kilépés” while ra-core leaves the page", async () => {
    const { expiry } = mountDialog()
    const wait = expire(expiry)
    await screen.findByRole("dialog")
    await userEvent
      .setup()
      .click(screen.getByRole("button", { name: "Kilépés" }))
    await expect(wait).resolves.toBe("abandoned")
    // ra-core's last session check before it signs out.
    await expect(expire(expiry)).resolves.toBe("abandoned")
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument()
  })
})
