/**
 * What ra-core has cached of records that a trash step moved (parity NEW-05;
 * ADR 0011 §3, §6). Every step, on one record or on several, goes through
 * here, so that no list shows a record on the wrong side: the lists on screen
 * are read again, and the cached ones are dropped, so that a page that is
 * opened next does not first show the old rows. The global trash lists the
 * records of every type, so it counts as a list of each resource. A tree
 * (`src/components/tree/tree-queries.ts`, the menu items') is a list read
 * whole: a delete or a restore changes the places of the other records in
 * it, so it is read again too. A page that is made of the records of another
 * resource, such as the canteen's week, is read again while it shows nothing
 * yet (`madeOf` of `src/data-provider/admin-query-client.ts`).
 */
import type { QueryClient } from "@tanstack/react-query"

import { readFirstReadsAgain } from "@/data-provider/admin-query-client"

import { TRASH_RESOURCE } from "./global-trash-handlers"

/**
 * The reads that list the records of a resource: ra-core's, and the tree's
 * `getTree` (`treeQueryKey`), which a resource without a tree never reads.
 */
const LIST_READS = ["getList", "getMany", "getManyReference", "getTree"]

/**
 * Reads the lists of some resources, and of the global trash, again.
 *
 * @param queryClient - ra-core's query client.
 * @param resources - the ra-core resources whose records may have moved.
 * @returns a promise that settles once the lists on screen were read, or
 *   could not be.
 */
export async function readListsAgain(
  queryClient: QueryClient,
  resources: readonly string[]
): Promise<void> {
  const reads: Promise<void>[] = []
  for (const resource of new Set([...resources, TRASH_RESOURCE])) {
    for (const read of LIST_READS) {
      const queryKey = [resource, read]
      queryClient.removeQueries({ queryKey, type: "inactive" })
      reads.push(queryClient.invalidateQueries({ queryKey }))
    }
    reads.push(readFirstReadsAgain(queryClient, resource))
  }
  await Promise.all(reads)
}

/**
 * Drops the cached copy of a record that no page shows: ra-core would open
 * the record's form from it.
 *
 * @param queryClient - ra-core's query client.
 * @param resource - the ra-core resource.
 * @param id - the record's id.
 */
export function dropUnusedCopy(
  queryClient: QueryClient,
  resource: string,
  id: string
): void {
  queryClient.removeQueries({
    queryKey: [resource, "getOne", { id }],
    type: "inactive",
  })
}
