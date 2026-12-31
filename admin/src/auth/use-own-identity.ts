/**
 * The signed-in account for a page that changes it: ra-core's
 * `useGetIdentity`, and a way to read it again after a write.
 *
 * Why this module exists: an answer to a question that was asked before a
 * write ended must never be kept as fresh. The admin's query client sees to
 * that for every query (`src/data-provider/admin-query-client.ts`): it gives
 * the running read up and calls the query's function again. That is not enough
 * for this one query, whose function is the auth provider's `getIdentity`.
 * The provider shares one `/auth/me` request among all who ask while it is on
 * its way, because the opening of a page asks several times, so the function
 * would be handed the older answer once more. `readAgain` tells the provider
 * first.
 *
 * A page that only shows the account, such as the user menu, uses ra-core's
 * hook: it follows the same query.
 */
import type { QueryObserverResult } from "@tanstack/react-query"
import {
  useAuthProvider,
  useGetIdentity,
  type UseGetIdentityOptions,
  type UseGetIdentityResult,
  type UserIdentity,
} from "ra-core"
import { useCallback } from "react"

import type { BackendAuthProvider } from "./auth-provider"

/** What {@link useOwnIdentity} answers. */
export type OwnIdentity = Omit<UseGetIdentityResult, "refetch"> & {
  /**
   * Reads the account with a request that is sent now, whatever is on its way,
   * and shows the answer wherever the account is shown. It may be called after
   * the page is gone: the answer of a save may come later than that.
   *
   * @returns the query's new state; it never rejects.
   */
  readonly readAgain: () => Promise<QueryObserverResult<UserIdentity>>
}

/**
 * Reads the signed-in account.
 *
 * @param options - when to read it, as ra-core's hook takes them.
 * @returns the account and the state of the read, and `readAgain` in the place
 *   of ra-core's `refetch`, which could share an older request.
 */
export function useOwnIdentity(options: UseGetIdentityOptions): OwnIdentity {
  const authProvider = useAuthProvider<BackendAuthProvider>()
  const { refetch, ...result } = useGetIdentity(options)
  const readAgain = useCallback(() => {
    authProvider?.dropAccountReads()
    return refetch()
  }, [authProvider, refetch])
  return { ...result, readAgain }
}
