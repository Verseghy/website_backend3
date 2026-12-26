/**
 * Where a refusal of a save is shown in a form that stays on its page: at the
 * input, or, once the user has changed that input, in words of its own.
 *
 * Why it exists: such a form goes on taking input while its save is under way
 * (research: DECISIONS R89 (D406)), so a refused input may have been corrected
 * before the refusal comes. ra-core puts a refusal at its input whatever that
 * holds by then, and the input then showed an error about a text that was no
 * longer there: the corrected number looked refused as well. Left out without a
 * word, the refusal would leave the user with a save that did nothing. So the
 * value that was sent is compared with the one that the form holds now, as
 * `saved-values.ts` does for the answer to a stored save:
 *
 * - An input that still holds what was refused shows the refusal, as in any
 *   form.
 * - A refusal of a value that is no longer there is told with the input's name
 *   and the server's reason ({@link refusedBeforeChange}), which also says to
 *   save the correction. It holds nothing back: the next save is sent.
 *
 * The refused value is more than its own input where the server judges two
 * together, such as an event's end and its start: it is refused at one of them,
 * and a change of either corrects it (`JUDGED_WITH`, `DISHES`).
 *
 * Every form that stays on its page keeps this one rule:
 *
 * - „Mentés és szerkesztés” of an edit form, „Mentés” of a form edited in
 *   place and „Mentés így is” of the stale-save notice, through
 *   {@link useRefusalsAtInputs}, as a notification;
 * - „Fiókom” (`src/auth/AccountPage.tsx`), above its form;
 * - its two-factor forms, the password change and the reset page
 *   (`src/auth/refused-input.ts`), the code of a sign-in
 *   (`codeErrorMessage` of `src/auth/SignInPage.tsx`), and the dialogs of the
 *   media library that take a name or a folder (`media/use-refusal.ts`), above
 *   their form and in words of their own, as none of them has a „Mentés” button
 *   ({@link requestRefusedBeforeChange});
 * - the canteen's week editor (`canteen-weeks/CanteenWeekEditor.tsx`), as a
 *   notification that names the day.
 *
 * A form whose save leads to another page needs none of it: it takes no input
 * from the press to the refusal (`SaveOnce.tsx`), so every refusal is about what
 * its input holds.
 */
import get from "lodash/get"
import isEqual from "lodash/isEqual"
import {
  useNotify,
  useResourceContext,
  useTranslate,
  useTranslateLabel,
} from "ra-core"
import { createContext, use } from "react"
import {
  useFormContext,
  type FieldValues,
  type UseFormReturn,
} from "react-hook-form"

import type { UiMessage } from "@/api/error-envelope"
import { readFormError } from "@/data-provider/write-handlers"
import type { MessageKey } from "@/i18n/keys"

/**
 * How long the notification of a refusal stays that came after its input was
 * changed, in ms: with the server's reason in it, it is too long for the usual
 * four seconds.
 */
const NOTICE_DURATION = 15_000

/**
 * The fields that the server judges together with another one of the form, each
 * with that other one. A refusal names the first, and a change of either is a
 * change of the refused value. A form without the two is not concerned: a
 * banner has a `link` and no `kind`.
 */
const JUDGED_WITH: Readonly<Record<string, string>> = {
  // An event cannot end before it starts.
  ends_at: "starts_at",
  // A menu item's kind says what its link must look like, and whether it has a
  // link or a page: only the one that it has is on the screen.
  link: "kind",
  page_id: "kind",
  // Only a published post must have an author.
  author_id: "published",
}

/**
 * The dishes of a canteen day in the path of a refusal, which may name one of
 * their slots. The server judges the slots together: a dish that was picked
 * twice is refused at the second slot, also when the user has corrected the
 * first one meanwhile. So a change of any slot is a change of the refused
 * value.
 */
const DISHES = /^(?:.+\.)?dish_ids(?=(?:\.\d+)?$)/

/**
 * The field of the body editor (`RecordBody.tsx`). It has notices of its own,
 * and is typed into all the time: a refusal of the body names a part of it, not
 * the whole text, and stands under the editor also when the text has changed
 * (docs/design/editor.md §4.5).
 */
const BODY = "content"

/**
 * The message of a refusal of a value that the form no longer holds.
 *
 * @param field - the input's name, as the user reads it.
 * @param message - the server's reason, a whole sentence.
 * @returns the message.
 */
export function refusedBeforeChange(
  field: string,
  message: string
): Extract<UiMessage, { readonly kind: "key" }> {
  return {
    kind: "key",
    key: "app.form.refused_before_change",
    values: { field, message },
  }
}

/**
 * The same for a request that no „Mentés” button sends: the message speaks of
 * sending, not of saving.
 *
 * @param field - the input's name, as the user reads it.
 * @param message - the server's reason, a whole sentence.
 * @returns the message.
 */
export function requestRefusedBeforeChange(
  field: string,
  message: string
): UiMessage {
  return {
    kind: "key",
    key: "app.form.request_refused_before_change",
    values: { field, message },
  }
}

/**
 * Where in its list an item is now that has a refused field.
 *
 * @param sent - the list that was sent.
 * @param now - the list as the form holds it now.
 * @param index - the item's place in `sent`.
 * @param field - the steps from the item to the refused field, none when the
 *   item itself was refused.
 * @returns the place of the item that is as it was sent. When there is none,
 *   because another field of the item was changed, that of the only item that
 *   holds the refused value and is no other one of `sent`; `undefined` when
 *   there is none or more than one.
 */
function itemPlaceNow(
  sent: readonly unknown[],
  now: readonly unknown[],
  index: number,
  field: readonly string[]
): number | undefined {
  const item = sent[index]
  const place = now.findIndex((other) => isEqual(other, item))
  if (place !== -1) {
    return place
  }
  if (field.length === 0) {
    return undefined
  }
  const places = [...now.keys()].filter(
    (at) =>
      isEqual(get(now[at], field), get(item, field)) &&
      !sent.some((other) => isEqual(other, now[at]))
  )
  return places.length === 1 ? places[0] : undefined
}

/**
 * Where in the form a refused value is now.
 *
 * @param path - the refused field, as the server names it, such as
 *   `phones.1.number`.
 * @param sent - the form's values that were sent.
 * @param now - the form's values now.
 * @returns `path` while the form holds what was sent there; the same field at
 *   the refused item's new place when the items of its list were moved
 *   ({@link itemPlaceNow}); `undefined` when the value, or one that the server
 *   judges with it, was changed or taken out.
 */
export function placeNow(
  path: string,
  sent: Readonly<FieldValues>,
  now: Readonly<FieldValues>
): string | undefined {
  if (path === BODY) {
    return path
  }
  const isAsSent = (field: string) => isEqual(get(now, field), get(sent, field))
  const other = JUDGED_WITH[path]
  if (other !== undefined && !isAsSent(other)) {
    return undefined
  }
  const dishes = DISHES.exec(path)?.[0]
  if (isAsSent(dishes ?? path)) {
    return path
  }
  // The days of a week stay at their places.
  if (dishes !== undefined) {
    return undefined
  }
  // The refused item: the one that the path names in the first list on its
  // way. No form moves the items of a list inside a list.
  const steps = path.split(".")
  for (const [at, index] of steps.entries()) {
    const list = steps.slice(0, at)
    const itemsSent: unknown = get(sent, list)
    if (Array.isArray(itemsSent)) {
      const items: unknown = get(now, list)
      const field = steps.slice(at + 1)
      const place = Array.isArray(items)
        ? itemPlaceNow(itemsSent, items, Number(index), field)
        : undefined
      return place === undefined
        ? undefined
        : [...list, place, ...field].join(".")
    }
  }
  return undefined
}

/** The refusals of one save. */
export interface Refusals {
  /** Those that their inputs show: the message by the field's place now. */
  readonly atInputs: Readonly<Record<string, string>>
  /** Those of a value that the form no longer holds, each by its field. */
  readonly late: readonly (readonly [path: string, message: string])[]
}

/**
 * Tells the refusals that their inputs show from those that came too late.
 *
 * @param errors - ra-core's `errors` of a refused save: the message by the
 *   field, where a list may have an object with the messages by their places.
 * @param sent - the form's values that were sent.
 * @param now - the form's values now.
 * @returns see {@link Refusals}.
 */
export function sortRefusals(
  errors: Readonly<Record<string, unknown>>,
  sent: Readonly<FieldValues>,
  now: Readonly<FieldValues>
): Refusals {
  const atInputs: Record<string, string> = {}
  const late: [string, string][] = []
  const sort = (part: Readonly<Record<string, unknown>>, prefix: string) => {
    for (const [name, message] of Object.entries(part)) {
      const path = `${prefix}${name}`
      if (typeof message === "object" && message !== null) {
        sort(message as Record<string, unknown>, `${path}.`)
        continue
      }
      const place = placeNow(path, sent, now)
      if (place === undefined) {
        late.push([path, String(message)])
      } else {
        atInputs[place] = String(message)
      }
    }
  }
  sort(errors, "")
  return { atInputs, late }
}

/**
 * Notifies about a refusal of a value that the form no longer holds.
 *
 * @returns a function that takes the input's name, as the user reads it, and
 *   the refusal's message, as ra-core's `errors` have it.
 */
export function useNotifyRefusedBeforeChange(): (
  field: string,
  error: string
) => void {
  const notify = useNotify()
  const translate = useTranslate()
  return (field, error) => {
    const { message, args } = readFormError(error)
    const { key, values } = refusedBeforeChange(
      field,
      translate(message, { _: message, ...args })
    )
    notify(key, {
      type: "error",
      messageArgs: values,
      autoHideDuration: NOTICE_DURATION,
    })
  }
}

/**
 * The labels of a form's inputs that have one of their own, by the `source` of
 * the input, without the places in a list (`phones.number`). Any other input's
 * is `resources.<resource>.fields.<source>`. `ResourceForm` provides them.
 */
export type OwnLabels = Readonly<Record<string, MessageKey>>

/** The {@link OwnLabels} of the surrounding form; none by default. */
export const OwnLabelsContext = createContext<OwnLabels>({})

/**
 * Tells a form's save which refusals its inputs show.
 *
 * Must be called inside the form, whose `ResourceForm` names the inputs
 * ({@link OwnLabels}).
 *
 * @returns a function that takes what ra-core's save returned and the values
 *   that it sent. It notifies about each refusal of a value that the form no
 *   longer holds, and returns the others for `setSubmissionErrors`; nothing
 *   when the save was not refused at an input.
 */
export function useRefusalsAtInputs(): (
  errors: unknown,
  sent: Readonly<FieldValues>
) => Readonly<Record<string, string>> | undefined {
  const { getValues }: Pick<UseFormReturn, "getValues"> = useFormContext()
  const notifyRefused = useNotifyRefusedBeforeChange()
  const translateLabel = useTranslateLabel()
  const resource = useResourceContext()
  const ownLabels = use(OwnLabelsContext)

  /**
   * The name of an input, as the form shows it.
   *
   * @param path - the refused field.
   * @returns the input's own label; without one, that of the field, or of the
   *   list that the field is in.
   */
  const inputName = (path: string): string => {
    const source = path.replace(/\.\d+(?=\.|$)/g, "")
    const label = ownLabels[source]
    const [field] = source.split(".")
    return String(
      translateLabel(
        label === undefined ? { source: field, resource } : { label }
      )
    )
  }

  return (errors, sent) => {
    if (typeof errors !== "object" || errors === null) {
      return undefined
    }
    const { atInputs, late } = sortRefusals(
      errors as Record<string, unknown>,
      sent,
      getValues()
    )
    for (const [path, error] of late) {
      notifyRefused(inputName(path), error)
    }
    return atInputs
  }
}
