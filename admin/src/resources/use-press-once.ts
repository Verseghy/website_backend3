/**
 * Lets one press of a button through at a time, for the actions outside a form
 * that must not run twice: the copy of a page, the trash steps, the state of
 * an account, a new password or link, a new folder, a new dish, the rename and
 * the move of a file.
 *
 * Why it exists: a button is still on the screen, and at work, at two moments
 * at which its request must not go out again.
 *
 * - **Before React hears of the first press.** react-query tells the
 *   components of a mutation in a timer, so `isPending` closes the button only
 *   then. A busy computer delivers both clicks of a double click before it.
 * - **After the answer.** `isPending` ends with it, but what the answer leads
 *   to is not there yet: the router renders the next page as a React
 *   transition, which leaves the old one at work until the new one is ready,
 *   and a list still shows a record that has left it until it was read again.
 *
 * A second request made a second copy of the page there, or was refused, and
 * the editor saw „A keresett elem nem található.” beside the notice that the
 * first one was done.
 *
 * So the button closes at the press, and opens again:
 *
 * - **after a refusal**, at once;
 * - **after an answer that leads to another page**, together with that page.
 *   The address does not tell that: it changes first. The state is changed in
 *   a transition that starts in the same event as the router's, and React
 *   shows the two at once (`ResourceForms.tsx` opens its new form in the same
 *   way). An editor who steps back before the next page was ready finds the
 *   button open, because React then shows the old page with both changes;
 * - **after an answer that the same page shows**, once react-query has told
 *   the page of it, which it does in a timer of its own. An outcome that is
 *   read from the server is waited for until it was read, or could not be
 *   read. By then the button has usually gone with its record.
 *
 * A dialog that fades out keeps its buttons for a moment, too. It asks its own
 * state, not this one: a dialog that is closed sends nothing. A dialog that
 * forgets its answer once it has faded out (`CredentialButtons.tsx`) depends on
 * that, since it would hold an answer that comes later. It does not forget with
 * react-query's `reset`, which drops the `onSettled` of a `mutate` that is
 * under way, so the press would never end.
 *
 * The forms that save a record have `SaveOnce.tsx`, which also closes their
 * inputs. Actions whose repetition is the same action need nothing of
 * the kind, such as a move to a stated place (`ListOrderButtons.tsx`,
 * `src/components/tree/MoveButtons.tsx`).
 */
import { notifyManager } from "@tanstack/react-query"
import { startTransition, useLayoutEffect, useRef, useState } from "react"

/**
 * Ends a press. Call it in the event of the answer, after what leads to
 * another page, such as from `onSettled` of react-query's `mutate`.
 *
 * @param error - why the request was refused, or `null` when it was done.
 * @param shown - settles once what the request did was read from the server,
 *   if the page reads it there; the button stays closed until then.
 */
export type EndPress = (error: unknown, shown?: Promise<unknown>) => void

/** What {@link usePressOnce} returns. */
export interface PressOnce {
  /** Whether the button takes no press. */
  readonly isClosed: boolean
  /**
   * Takes a press, unless the button is closed.
   *
   * @param send - sends the request, and ends the press once it is over. A
   *   press that never ends keeps the button closed, as that of a notice that
   *   goes away with it.
   */
  readonly press: (send: (end: EndPress) => void) => void
}

/**
 * Prepares a button that takes one press at a time.
 *
 * @returns whether the button is closed, and what takes a press.
 */
export function usePressOnce(): PressOnce {
  // Beside the state: a second press may come before React has rendered it.
  const isTaken = useRef(false)
  const [isSent, setIsSent] = useState(false)
  const [isUntold, setIsUntold] = useState(false)
  const isClosed = isSent || isUntold

  // A layout effect, so that a press finds the button as it looks.
  useLayoutEffect(() => {
    if (!isClosed) {
      isTaken.current = false
    }
  })

  const end: EndPress = (error, shown = Promise.resolve()) => {
    if (error !== null) {
      setIsSent(false)
      return
    }
    setIsUntold(true)
    // Behind what react-query has to tell the page already, such as the lists
    // that were read, or what `setQueryData` kept of the answer: the button
    // must not open for the moment before the page shows it.
    const open = () => {
      notifyManager.schedule(() => {
        setIsUntold(false)
      })
    }
    shown.then(open, open)
    startTransition(() => {
      setIsSent(false)
    })
  }

  return {
    isClosed,
    press: (send) => {
      if (isTaken.current) {
        return
      }
      isTaken.current = true
      setIsSent(true)
      send(end)
    },
  }
}
