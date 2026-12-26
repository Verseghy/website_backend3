/**
 * What a dialog of the media library shows of a refused request: „Új mappa”
 * (`NewFolderButton.tsx`), „Átnevezés” and „Áthelyezés”
 * (`RelocateButtons.tsx`).
 *
 * Why it exists: the dialogs go on taking a name, or opening folders, while
 * their request is under way, and stay open after a refusal. So they follow the
 * rule of `src/resources/refused-values.ts`, which the forms keep:
 *
 * - a refusal of the name or the folder is shown at it for as long as the
 *   dialog holds what was refused;
 * - a refusal of one that was changed meanwhile is told in words of its own,
 *   with the input's name, until the next press;
 * - so is, in the server's words alone, a refusal that is about neither: a busy
 *   server, or a file that a banner uses. No other name or folder would help;
 * - a refusal that comes once the dialog is closed is told in a notice.
 *
 * The dialogs can be closed while their request is under way, as „Törlés” of
 * the same library can (`DeleteMediaButtons.tsx`): the request goes on, and its
 * end is told, so nothing is lost with the dialog, and a request without an
 * answer holds nobody in it. Only a dialog that alone could show its answer
 * stays open until then: a new password or link (`users/CredentialButtons.tsx`,
 * `posts/PostLink.tsx`), and an upload, which it can stop (`UploadDialog.tsx`).
 *
 * A refusal says which one it is about with its `field`, except for a move's
 * `404` ({@link isAbout}).
 *
 * The dialogs keep their one value in React's state and have no form of
 * react-hook-form, which `src/auth/refused-input.ts` asks for. This hook keeps
 * the refusal with the value that was sent instead.
 */
import { useIsMounted } from "ra-core"
import { useLayoutEffect, useRef, useState } from "react"

import type { UiMessage } from "@/api/error-envelope"
import { useT } from "@/i18n/keys"
import { useNotifyRejection } from "@/resources/notify-rejection"
import {
  placeNow,
  requestRefusedBeforeChange,
} from "@/resources/refused-values"

import { refusalEnvelope, refusalMessage } from "./refusal-message"

/** The refusal of the last request. */
interface Refused {
  /** Why it was refused, as the dialog says it. */
  readonly message: UiMessage
  /** The refused value; `undefined` for a refusal that is told above the form. */
  readonly value?: string
}

/** What {@link useRefusal} returns. */
export interface DialogRefusal {
  /** The refusal of what the input holds, to be shown at it. */
  readonly atInput: UiMessage | undefined
  /** Any other refusal of the last request, to be shown above the form. */
  readonly above: UiMessage | undefined
  /** Forgets the refusal; call it at each press. */
  readonly forget: () => void
  /**
   * Takes the refusal of a request: shows it in the dialog, or in a notice
   * once the dialog is closed. So call it from what outlives the dialog, such
   * as the options of react-query's `useMutation`: the callbacks of a `mutate`
   * are dropped with the dialog.
   *
   * @param error - what the data provider rejected with.
   * @param sent - the value that the request sent.
   * @param label - what the message calls the input if it was changed since.
   */
  readonly take: (error: Error, sent: string, label: string) => void
}

/**
 * Whether a refusal is about what the dialog asks for, so that another name or
 * folder may help.
 *
 * @param field - the request's member that the dialog asks for.
 * @param error - what the data provider rejected with.
 * @returns `true` for a refusal that names the member, and for the `not_found`
 *   of a move, which names none: the server gives the same answer whether the
 *   folder is gone or the entry. It is taken for the folder's, which another
 *   one corrects; if it was the entry, the next press is refused the same way.
 *   For a name it is always about something else, the renamed entry or the
 *   folder that gets the new one.
 */
function isAbout(field: "name" | "folder", error: unknown): boolean {
  const envelope = refusalEnvelope(error)
  return (
    envelope?.field === field ||
    (field === "folder" && envelope?.error === "not_found")
  )
}

/**
 * Keeps the refusal of a dialog's last request. For the form in the dialog,
 * which is taken out of it when it closes.
 *
 * @param field - the request's member that the dialog asks for, as the server's
 *   refusal names it.
 * @param value - what the dialog holds for it now.
 * @returns see {@link DialogRefusal}.
 */
export function useRefusal(
  field: "name" | "folder",
  value: string
): DialogRefusal {
  const t = useT()
  const notifyRejection = useNotifyRejection()
  const isOpen = useIsMounted()
  const [refused, setRefused] = useState<Refused>()
  // For the answer, which finds the callbacks of the press and so the value
  // that was sent.
  const now = useRef(value)
  useLayoutEffect(() => {
    now.current = value
  }, [value])

  const isAsSent = (sent: string, held: string) =>
    placeNow(field, { [field]: sent }, { [field]: held }) !== undefined

  const isAbove = refused?.value === undefined
  return {
    atInput:
      !isAbove && isAsSent(refused.value, value) ? refused.message : undefined,
    above: isAbove ? refused?.message : undefined,
    forget: () => {
      setRefused(undefined)
    },
    take: (error, sent, label) => {
      if (!isOpen.current) {
        notifyRejection(error)
        return
      }
      const message = refusalMessage(error)
      if (!isAbout(field, error)) {
        setRefused({ message })
      } else if (isAsSent(sent, now.current)) {
        setRefused({ message, value: sent })
      } else {
        const reason =
          message.kind === "key" ? t(message.key, message.values) : message.text
        setRefused({ message: requestRefusedBeforeChange(label, reason) })
      }
    },
  }
}
