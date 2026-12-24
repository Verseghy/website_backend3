/**
 * The callbacks of an ra-core save, for the scopes that stand between a form
 * and its page's save and must pass them on: `SaveOnce.tsx` on both pages, and
 * `stale-save/StaleSaveScope.tsx` on an edit page.
 *
 * Beside ra-core's own callbacks, a save button says here whether its save
 * stays on the page. It travels with the callbacks because „Mentés így is” of
 * the stale-save notice sends the save once more with those of the button that
 * was pressed last, and so goes on, and closes the form, as that one does.
 */
import type { SaveHandlerCallbacks } from "ra-core"

/** The callbacks of a save, and what its button says about the way on. */
export interface SaveCallbacks extends SaveHandlerCallbacks {
  /**
   * Whether the form stays in use once its record is stored, and so keeps
   * what is typed during the save. Left out by a save that leads to another
   * page or opens a new form: the form then closes at the press
   * (`SaveOnce.tsx`).
   */
  readonly staysOnPage?: boolean
}

/**
 * Picks the callbacks from an ra-core save's second argument. ra-core's
 * `Form` passes the submit event there, which has none of them.
 *
 * @param callbacks - the second argument of a save, of any kind.
 * @returns the callbacks that it has.
 */
export function pickCallbacks(callbacks: unknown): SaveCallbacks {
  if (typeof callbacks !== "object" || callbacks === null) {
    return {}
  }
  const { onSuccess, onError, transform, meta, staysOnPage } =
    callbacks as SaveCallbacks
  return { onSuccess, onError, transform, meta, staysOnPage }
}
