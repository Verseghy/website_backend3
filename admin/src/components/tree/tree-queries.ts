/**
 * The react-query side of a tree (ADR 0018 §3.4): where the screen keeps a
 * resource's tree (`./TreeWithDetails.tsx`), the read of it that the screen
 * and a form's parent picker (`./TreeParentInput.tsx`) share, so that both
 * show the same records and a move or a save refreshes both, and the key of
 * its moves (`./MoveButtons.tsx`), which tells how many are still
 * unanswered. A module of their own, so that the screen, its buttons and the
 * picker share them without importing each other.
 */
import { useQuery } from "@tanstack/react-query"
import { useDataProvider } from "ra-core"

import type { AdminDataProvider } from "@/data-provider/data-provider"

import type { TreeRecord } from "./tree-model"

/**
 * The react-query key of a resource's tree.
 *
 * @param resource - the ra-core resource.
 * @returns the key, which a test or a screen may read or refresh.
 */
export function treeQueryKey(resource: string) {
  return [resource, "getTree"] as const
}

/**
 * The react-query key of a resource's moves.
 *
 * @param resource - the ra-core resource.
 * @returns the key, which counts the moves that have no answer yet.
 */
export function treeMoveKey(resource: string) {
  return [resource, "moveInTree"] as const
}

/**
 * Reads a resource's tree with the data provider's `getTree`, under
 * {@link treeQueryKey}.
 *
 * @param resource - the ra-core resource.
 * @returns react-query's result, whose data is every live record.
 */
export function useTreeRecords<R extends TreeRecord>(resource: string) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery({
    queryKey: treeQueryKey(resource),
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getTree<R>(resource, { signal })
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider); the sign-in page replaces the screen.
      return Array.isArray(data) ? data : []
    },
    // ra-core's lists never retry; three retries would hold back the
    // message for seconds. Without a network it fails at once, as any other
    // request, instead of waiting for one.
    retry: false,
    networkMode: "always",
  })
}
