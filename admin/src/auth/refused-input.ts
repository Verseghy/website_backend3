/**
 * Where a form of the own credentials shows a refusal that names one of its
 * inputs: the password change, the reset page (`ChangePasswordPage.tsx`,
 * `ResetPasswordPage.tsx`) and the steps of two-factor sign-in
 * (`TwoFactorSection.tsx`).
 *
 * Why it exists: these forms go on taking input while their request is under
 * way, so they follow the rule of `src/resources/refused-values.ts`. An input
 * that still holds what was refused shows the refusal; a refusal of a value
 * that was corrected meanwhile stands above the form, with the input's name.
 *
 * They do not take that module's notice, which speaks of a save: none of them
 * has a „Mentés” button. This one speaks of sending. „Fiókom”, whose button is
 * „Mentés”, keeps the other (`AccountPage.tsx`).
 */
import type { FieldValues, UseFormReturn } from "react-hook-form"

import type { UiMessage } from "@/api/error-envelope"
import type { MessageKey, TypedTranslate } from "@/i18n/keys"
import { placeNow } from "@/resources/refused-values"

/** What {@link showRefusedInput} needs to know. */
export interface RefusedInput {
  /** The form that was sent, as it is now. */
  readonly form: Pick<UseFormReturn<FieldValues>, "getValues" | "setError">
  /** The form's values at the press. */
  readonly sent: Readonly<FieldValues>
  /** The name of the refused input. */
  readonly field: string
  /** The input's label. */
  readonly label: MessageKey
  /** Why the server refused it. */
  readonly display: UiMessage
  /** Fills a message key. */
  readonly translate: TypedTranslate
  /** Shows a message above the form. */
  readonly report: (message: UiMessage) => void
}

/**
 * Shows why the server refused an input: at the input, or above the form if the
 * input has been changed since the press. Neither text holds the value.
 *
 * @param refused - see {@link RefusedInput}.
 */
export function showRefusedInput({
  form,
  sent,
  field,
  label,
  display,
  translate,
  report,
}: RefusedInput): void {
  // A sentence already: ra-core's own lookup of an input's message fills no
  // placeholder and shows it as it is.
  const message =
    display.kind === "key"
      ? translate(display.key, display.values)
      : display.text
  if (placeNow(field, sent, form.getValues()) === undefined) {
    report({
      kind: "key",
      key: "auth.refused_before_change",
      values: { field: translate(label), message },
    })
  } else {
    form.setError(field, { type: "server", message })
  }
}
