/**
 * Where a refused input of the credentials' forms shows its refusal. How the
 * forms use it is in `ChangePasswordPage.test.tsx`, `ResetPasswordPage.test.tsx`
 * and `TwoFactorSection.test.tsx`.
 */
import type { FieldValues } from "react-hook-form"
import { describe, expect, it, vi } from "vitest"

import { keyMessage, type UiMessage } from "@/api/error-envelope"

import { showRefusedInput } from "./refused-input"

const SENT: FieldValues = { current_password: "első", new_password: "második" }

/** Stands in for `useT`: the key, and the values that fill it. */
const translate = (key: string, values?: object) =>
  values === undefined ? key : `${key} ${JSON.stringify(values)}`

/**
 * Shows a refusal of the new password.
 *
 * @param now - what the form holds when the refusal comes.
 * @param display - the refusal.
 * @returns what was shown at an input, and what above the form.
 */
function refuse(now: FieldValues, display: UiMessage) {
  const setError = vi.fn()
  const report = vi.fn()
  showRefusedInput({
    form: { getValues: (() => now) as never, setError },
    sent: SENT,
    field: "new_password",
    label: "auth.change_password.new",
    display,
    translate,
    report,
  })
  return { atInput: setError.mock.calls, above: report.mock.calls }
}

describe("showRefusedInput", () => {
  const TOO_SHORT = keyMessage("errors.password.too_short", { min: 12 })

  it.each<[string, FieldValues]>([
    ["nothing was changed", SENT],
    ["only another input was", { ...SENT, current_password: "harmadik" }],
  ])("shows the reason at the input when %s", (_what, now) => {
    expect(refuse(now, TOO_SHORT)).toEqual({
      atInput: [
        [
          "new_password",
          { type: "server", message: 'errors.password.too_short {"min":12}' },
        ],
      ],
      above: [],
    })
  })

  it.each<[string, UiMessage, string]>([
    ["a key", TOO_SHORT, 'errors.password.too_short {"min":12}'],
    ["the server's text", { kind: "text", text: "Reason." }, "Reason."],
  ])(
    "names the changed input above the form, with the reason and no value: %s",
    (_what, display, message) => {
      const now = { ...SENT, new_password: "harmadik" }
      expect(refuse(now, display)).toEqual({
        atInput: [],
        above: [
          [
            {
              kind: "key",
              key: "app.form.request_refused_before_change",
              values: { field: "auth.change_password.new", message },
            },
          ],
        ],
      })
    }
  )
})
