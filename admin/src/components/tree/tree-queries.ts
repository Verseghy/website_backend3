/**
 * The react-query side of a tree (ADR 0018 §3.4): where the screen keeps a
 * resource's tree (`./TreeWithDetails.tsx`), the read of it that the screen
 * and a form's parent picker (`./TreeParentInput.tsx`) share, so that both
 * show the same records and a move or a save refreshes both, the parent that
 * an edit form finds its record under in it ({@link useTreeParent}), and the
 * key of its moves (`./MoveButtons.tsx`), which tells how many are still
 * unanswered. A module of their own, so that the screen, its buttons, the
 * picker and the form share them without importing each other.
 */
import { queryOptions, useQuery } from "@tanstack/react-query"
import { useDataProvider, type Identifier } from "ra-core"
import { useCallback } from "react"

import type { AdminDataProvider } from "@/data-provider/data-provider"

import { parentInTree, type TreeRecord } from "./tree-model"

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
 * The read of a resource's tree, one for every hook of this module.
 *
 * @param dataProvider - the provider, whose `getTree` answers every live
 *   record.
 * @param resource - the ra-core resource.
 * @returns react-query's options, under {@link treeQueryKey}.
 */
function treeQuery<R extends TreeRecord>(
  dataProvider: AdminDataProvider,
  resource: string
) {
  return queryOptions({
    queryKey: treeQueryKey(resource),
    queryFn: async ({ signal }): Promise<R[]> => {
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

/**
 * Reads a resource's tree with the data provider's `getTree`, under
 * {@link treeQueryKey}.
 *
 * @param resource - the ra-core resource.
 * @returns react-query's result, whose data is every live record.
 */
export function useTreeRecords<R extends TreeRecord>(resource: string) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery(treeQuery<R>(dataProvider, resource))
}

/**
 * The parent that a resource's tree shows a record under, for the record's
 * edit form beside that tree. It is the tree's own answer: the new parent
 * from the press of a move button or the drop on, and the old one again when
 * the server refuses the move.
 *
 * It never asks the server, and a move does not read the open record again:
 * a new reading of the record resets its form and is what the stale-save
 * check bases the next save on (`src/resources/stale-save/`), while a move
 * leaves the record's own fields and its version alone.
 *
 * @param resource - the ra-core resource.
 * @param id - the record's id.
 * @returns the parent; `null` for a record on the top level; `undefined`
 *   while no tree has been read, or when it does not tell
 *   (`parentInTree` of `./tree-model.ts`): the record's own word counts then.
 */
export function useTreeParent<R extends TreeRecord>(
  resource: string,
  id: Identifier
): R | null | undefined {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const select = useCallback((records: R[]) => parentInTree(records, id), [id])
  return useQuery({
    ...treeQuery<R>(dataProvider, resource),
    enabled: false,
    select,
  }).data
}
