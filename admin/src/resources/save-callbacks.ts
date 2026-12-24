/**
 * The callbacks of an ra-core save, for the scopes that stand between a form
 * and its page's save and must pass them on: `CreateOnce.tsx` on a create
 * page, `stale-save/StaleSaveScope.tsx` on an edit page.
 */
import type { SaveHandlerCallbacks } from "ra-core"

/**
 * Picks the callbacks from an ra-core save's second argument. ra-core's
 * `Form` passes the submit event there, which has none of them.
 *
 * @param callbacks - the second argument of a save, of any kind.
 * @returns the callbacks that it has.
 */
export function pickCallbacks(callbacks: unknown): SaveHandlerCallbacks {
  if (typeof callbacks !== "object" || callbacks === null) {
    return {}
  }
  const { onSuccess, onError, transform, meta } =
    callbacks as SaveHandlerCallbacks
  return { onSuccess, onError, transform, meta }
}
