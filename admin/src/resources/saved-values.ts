/**
 * Shows a stored record in the form that saved it, for a save that stays on
 * its page: „Mentés és szerkesztés” of an edit form and „Mentés” of a form
 * edited in place (`SaveToolbar.tsx`), and „Fiókom”
 * (`src/auth/AccountPage.tsx`).
 *
 * Why it exists: such a form goes on taking input while its save is under way
 * (research: DECISIONS R89 (D406)). The server's answer has to reach the form,
 * because the server changes values too (it trims a name, for example), but it
 * knows nothing of what was typed since the press. Put over the whole form, it
 * threw that away without a word. So the values that were sent are compared
 * with those that the form holds now: a field that still holds what was sent
 * takes the stored value, and one that does not was changed meanwhile and
 * keeps its value.
 *
 * That holds only if no reading of the record fills the form during the save.
 * ra-core does not read the record of an open edit form again when the tab comes
 * back into view. It does read the account, so „Fiókom” takes no reading before
 * the answer of its save.
 *
 * Neither `dirtyFields` nor `keepDirtyValues` can tell the two apart. What was
 * typed before the press is dirty as well, though it is stored now, and a text
 * that was typed back to the old one during the save is not dirty, though it
 * is no longer the stored one.
 *
 * What the server refuses is compared in the same way (`refused-values.ts`).
 * That the rows of a list input stay the same through both resets of a save,
 * this one and ra-core's own for the changed record, with the cursor in them,
 * is `ListRows.tsx`'s work.
 *
 * The canteen's week editor compares whole rows instead (`weekValuesAfterSave`
 * of `canteen-weeks/canteen-week-handlers.ts`).
 */
import isEqual from "lodash/isEqual"
import type { FieldValues, UseFormReturn } from "react-hook-form"

/**
 * Fills a form with a record as the server stored it, except where the user
 * changed a field since the press.
 *
 * Call it in the event of the answer, before anything else is awaited, so that
 * nothing is typed between the comparison and the new values.
 *
 * @param form - the form's methods, of `useForm` or `useFormContext`.
 * @param saved - the form's values as stored, which become its default values:
 *   a field that differs from them counts as typed.
 * @param sent - the form's values at the press, as its submit handler got
 *   them. A field that holds another value now keeps it and counts as typed,
 *   so a later reading of the record that keeps typed values
 *   (`keepDirtyValues`) keeps it too, and the next save sends it.
 */
export function showSavedValues(
  form: Pick<
    UseFormReturn<FieldValues>,
    "getValues" | "reset" | "resetDefaultValues"
  >,
  saved: FieldValues,
  sent: Readonly<FieldValues>
): void {
  const changedSince = Object.entries(form.getValues()).filter(
    ([name, value]) => !isEqual(value, sent[name])
  )
  // In one step with the kept values, not set one by one after it: a list input
  // takes its rows from the reset, and would show a row again that was removed
  // meanwhile. And the options are said here, because a form may have them on for
  // every reset (its `resetOptions`): what was typed before the press would then
  // stay over what was stored.
  form.reset(
    { ...saved, ...Object.fromEntries(changedSince) },
    { keepDirtyValues: false, keepErrors: false }
  )
  form.resetDefaultValues(saved)
}
