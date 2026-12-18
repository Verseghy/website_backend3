/**
 * The react-query keys of a tree screen (ADR 0018 §3.4): where the screen
 * keeps a resource's tree (`./TreeWithDetails.tsx`), and the key of its
 * moves (`./MoveButtons.tsx`), which tells how many are still unanswered. A
 * module of their own, so that the screen and its buttons share them
 * without importing each other.
 */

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
