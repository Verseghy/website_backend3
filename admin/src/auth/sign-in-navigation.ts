/**
 * The router provider that `<Admin>` gets: ra-core's own react-router
 * adapter, except that ra-core's navigation to the sign-in page is on screen
 * before the call that started it returns, that no form can block it, and
 * that it ends whatever the page being left still waits for.
 *
 * Why it exists: ra-core signs out by navigating to the sign-in page and
 * then, in the same task, emptying its store and its query cache
 * (`useLogout`). react-router 7 applies a navigation as a React transition,
 * which any more urgent update overtakes, so the page being left was still
 * mounted when the cache emptied. Its session check found no answer and
 * asked `/auth/me` again, the `401` made ra-core sign out again, with a
 * notification and another navigation, and that went round until a
 * transition got through: more than 20 navigations and 10 seconds on a slow
 * machine. With react-router's `flushSync` option, the sign-in page has
 * replaced the old page before ra-core clears anything, so nothing is left
 * to ask. One sign-out is one navigation (`sign-out-flows.test.tsx`).
 *
 * Why only that one of ra-core's navigations: the others stay transitions,
 * which keep the old page on screen while a lazy page loads.
 * `useTransitions={false}` on `<RouterProvider>` would end the loop too, but it
 * blanks the content area whenever a lazy page opens. The lists' filter form
 * (`src/resources/ListFilterForm.tsx`) also uses `flushSync`, in navigations
 * of its own, but only for an address of the list that is on screen, so no
 * lazy page opens.
 *
 * What it relies on:
 *
 * - **A `navigate` from the data route's own element.** react-router honours
 *   `flushSync` only there. ra-core calls `useNavigate` inside its own
 *   nested `<Routes>`, where react-router drops the option without a word.
 *   So `AdminApp`, the data route's element, calls
 *   {@link useAdminRouterProvider} and passes the result down.
 * - **A route without a loader, middleware or lazy part** (`router.tsx`),
 *   and an eagerly loaded sign-in page. With one of them, react-router
 *   finishes the navigation later, or React shows a fallback.
 * - **A call from outside React's rendering and effects**, where React
 *   refuses `flushSync`. ra-core navigates to the sign-in page only from a
 *   timer.
 *
 * Why no form can block it: ra-core's unsaved-changes guard
 * (`warnWhenUnsavedChanges`) blocks navigations, and by the time of this one
 * the session has ended, so there is nothing left to save with. A blocked
 * one would keep the old account's page on screen. A screen that should ask
 * before a sign-out loses changes must ask before `/auth/logout` is posted.
 * The browser's Back button is no sign-out: the sign-in page is one step
 * behind every page that a sign-in returned to, the session still holds
 * there, and the guard asks as for any other step.
 *
 * Why it ends what the page waits for: the auth provider's `logout` did so
 * already (`SessionExpiry.leave`), but ra-core navigates in a later task,
 * and until then the old page can still send a request, such as a click on
 * „Mentés”. Its late `401` would open the session-expiry dialog over the
 * next account, whose sign-in there would send that request again.
 */
import { useCallback, useMemo } from "react"
import {
  reactRouterProvider,
  type RouterBlockerFunction,
  type RouterNavigateFunction,
  type RouterProvider,
} from "ra-core"
import { useNavigate, type NavigateFunction } from "react-router-dom"

import { ADMIN_BASENAME } from "@/router"

import type { SessionExpiry } from "./session-expiry"

/** The sign-in page's path: ra-core's `/login` under the basename. */
export const SIGN_IN_PATH = `${ADMIN_BASENAME}/login`

/**
 * Whether a navigation leads to the sign-in page.
 *
 * @param to - the target as ra-core passes it to `navigate`: a path with any
 *   query and hash, a location, or a number of history steps.
 * @returns `true` only for {@link SIGN_IN_PATH} itself, whatever its query
 *   and hash.
 */
export function isSignInTarget(
  to: Parameters<RouterNavigateFunction>[0]
): boolean {
  if (typeof to === "number") {
    return false
  }
  const pathname = typeof to === "string" ? to.split(/[?#]/, 1)[0] : to.pathname
  return pathname === SIGN_IN_PATH
}

/**
 * Builds the router provider; see the module documentation.
 *
 * @param navigateNow - react-router's `navigate` of the data route's own
 *   element, which honours `flushSync`.
 * @param expiry - the retry queue, told once the old page is gone.
 * @returns ra-core's react-router adapter with its `useNavigate` and
 *   `useBlocker` replaced.
 */
function createAdminRouterProvider(
  navigateNow: NavigateFunction,
  expiry: Pick<SessionExpiry, "leave">
): RouterProvider {
  return {
    ...reactRouterProvider,

    useNavigate: function useAdminNavigate() {
      const navigate = reactRouterProvider.useNavigate()
      return useCallback<RouterNavigateFunction>(
        (to, options) => {
          if (typeof to !== "number" && isSignInTarget(to)) {
            void navigateNow(to, { ...options, flushSync: true })
            // After it, when nothing of the old page can send any more.
            expiry.leave()
            return
          }
          navigate(to, options)
        },
        [navigate]
      )
    },

    useBlocker: function useAdminBlocker(shouldBlock) {
      return reactRouterProvider.useBlocker(
        useCallback<RouterBlockerFunction>(
          (navigation) =>
            // "POP" is a history step: the user's, never ra-core's sign-out.
            (navigation.historyAction === "POP" ||
              !isSignInTarget(navigation.nextLocation)) &&
            (typeof shouldBlock === "function"
              ? shouldBlock(navigation)
              : shouldBlock),
          [shouldBlock]
        )
      )
    },
  }
}

/**
 * The router provider for `<Admin routerProvider>`. Call it in the element
 * of the data route (`AdminApp`), never below `<Admin>`: the module
 * documentation says why.
 *
 * @param expiry - the retry queue that both providers send through; always
 *   the same object.
 * @returns the provider, the same object on every render.
 */
export function useAdminRouterProvider(
  expiry: Pick<SessionExpiry, "leave">
): RouterProvider {
  const navigateNow = useNavigate()
  return useMemo(
    () => createAdminRouterProvider(navigateNow, expiry),
    [navigateNow, expiry]
  )
}
