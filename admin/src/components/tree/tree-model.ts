/**
 * The pure model of the generic tree (ADR 0018 §3.4): it nests flat records
 * by their `parent_id`, orders each node's children by `position`, and
 * answers what the tree component asks of the nesting (a node's depth, the
 * way from the top level down to it, whether it may take a child).
 *
 * Why it exists: the server answers a hierarchy as flat rows, each with its
 * `id`, `parent_id` and `position` (the menu's `GET /menu-items/tree`), and
 * the tree component must not care which resource they come from. It is
 * built only from the behaviour that ADR 0018 §3.4 describes and from public
 * documentation (the clean-room rule there).
 *
 * The depths count as ADR 0018 §3.2 counts them: a top-level node has depth
 * 1, its children 2, and so on; "no parent" is 0. A tree with a `maxDepth`
 * offers a new child only under a node whose depth is below it.
 *
 * A node is found by the text of its id, its key, because an address
 * carries an id as text (`/menu_items/7`) while a record holds it as a
 * number: `7` and `"7"` name one node. The key also names the node's
 * elements in the page (`treeIdPart`), so their ids follow the record and
 * not its place among the rows, which moves whenever a row before it comes
 * or goes.
 *
 * The nesting is never trusted: a row whose parent is not among the rows
 * (it is in the trash, or the answer is partial) becomes a top-level node,
 * and the rows of a cycle, which the server's rules forbid, are still shown
 * once each: the cycle is cut at the first of its rows in sibling order,
 * which becomes a top-level node, and every other row stays under the
 * parent that it names. So every row appears exactly once, and building
 * never loops. Below such a top-level node the depths are not the records'
 * own (the node is not `rooted`), so a tree with a depth cap offers no new
 * child there.
 */
import type { Identifier } from "ra-core"

/** What the tree needs of a record. */
export interface TreeRecord {
  /** The record's id, unique among the rows. */
  readonly id: Identifier
  /** Its parent's id, or `null` on the top level. */
  readonly parent_id: Identifier | null
  /** Its place among its parent's children, from 0 (ADR 0018 §3.1). */
  readonly position: number
}

/** One node of a built tree. */
export interface TreeNode<R extends TreeRecord> {
  /** The record. */
  readonly record: R
  /** The text of the record's id, which the tree finds the node by. */
  readonly key: string
  /** Its depth in the built tree: 1 on the top level (ADR 0018 §3.2). */
  readonly depth: number
  /**
   * Whether that depth is its record's own: the top-level node above it, or
   * the node itself on the top level, has no parent. A row whose parent is
   * not among the rows, or that a cycle was cut at, is shown on the top
   * level although it names a parent, and then neither it nor any node
   * below it is rooted.
   */
  readonly rooted: boolean
  /** Its children, in `position` order, then by id. */
  readonly children: readonly TreeNode<R>[]
}

/** A built tree, with its nodes by key. */
export interface BuiltTree<R extends TreeRecord> {
  /** The top-level nodes, in `position` order, then by id. */
  readonly roots: readonly TreeNode<R>[]
  /** Every node by its key, the text of its record's id. */
  readonly nodes: ReadonlyMap<string, TreeNode<R>>
  /** The key of each node's parent in the built tree, `null` for a root. */
  readonly parents: ReadonlyMap<string, string | null>
}

/**
 * The key of an id: its text.
 *
 * @param id - a record's id, or an id from an address.
 * @returns the text that the tree finds the node by.
 */
export function treeKey(id: Identifier): string {
  return String(id)
}

/** One UTF-16 code unit that {@link treeIdPart} writes out. */
const ESCAPED_UNIT = /[^A-Za-z0-9-]/g

/**
 * The part of an HTML id that names a node: its key, with every UTF-16 code
 * unit other than `A`–`Z`, `a`–`z`, `0`–`9` and `-` written as `_` and its
 * four hexadecimal digits (`"a b"` is `a_0020b`, `7` stays `7`).
 *
 * So the part has no white space, which would split the id list of an ARIA
 * attribute such as `aria-controls`, and two keys never share a part: `_`
 * is written out too, so the part reads back to its key. It follows the
 * record, not the node's place in the tree: a new read of the rows in which
 * other rows come, go or move leaves it as it was, and an id read once
 * names the same node's element for as long as the node is shown.
 *
 * @param key - a node's key, the text of its record's id.
 * @returns the part, of `A`–`Z`, `a`–`z`, `0`–`9`, `_` and `-` only.
 */
export function treeIdPart(key: string): string {
  // Without the `u` flag the class matches single code units, so each half
  // of a surrogate pair, and a lone one, gets its own four digits.
  return key.replace(
    ESCAPED_UNIT,
    (unit) => `_${unit.charCodeAt(0).toString(16).padStart(4, "0")}`
  )
}

/**
 * Orders two records as siblings: by `position`, then by id, so the order is
 * total even when the rows share a position. Numeric ids compare by value
 * and come before text ids, which compare as text; one tree holds ids of one
 * kind, but mixing them must not break the sort.
 *
 * @param a - one record.
 * @param b - the other.
 * @returns a negative number when `a` comes first, a positive one when `b`
 *   does, 0 for the same position and id.
 */
export function compareSiblings(a: TreeRecord, b: TreeRecord): number {
  if (a.position !== b.position) {
    return a.position - b.position
  }
  const [left, right] = [a.id, b.id]
  if (typeof left === "number" || typeof right === "number") {
    if (typeof left !== "number") {
      return 1
    }
    return typeof right === "number" ? left - right : -1
  }
  return left < right ? -1 : left > right ? 1 : 0
}

/** A node while its children are being built, in {@link buildTree}. */
interface Frame<R extends TreeRecord> {
  readonly record: R
  readonly key: string
  readonly depth: number
  readonly rooted: boolean
  /** The children still to build, in sibling order. */
  readonly pending: R[]
  /** The children built so far. */
  readonly built: TreeNode<R>[]
}

/**
 * Finds where {@link buildTree} cuts the cycle that a row hangs on: the
 * first of the cycle's rows in sibling order.
 *
 * @param record - a row that no top-level row leads to. Its parent is among
 *   the rows (a row without one is a top-level row), and so is every parent
 *   above it, so the walk up comes back to a row it has passed: the rows are
 *   finite. That row is on the cycle.
 * @param byKey - every row by its key.
 * @returns the cycle's first row.
 */
function cycleHead<R extends TreeRecord>(
  record: R,
  byKey: ReadonlyMap<string, R>
): R {
  const parentOf = (row: R): R | undefined =>
    row.parent_id === null ? undefined : byKey.get(treeKey(row.parent_id))
  const passed = new Set<string>()
  let onCycle = record
  // The `undefined` ends are for the type only: see `record` above.
  for (
    let up = parentOf(onCycle);
    up !== undefined && !passed.has(treeKey(onCycle.id));
    up = parentOf(up)
  ) {
    passed.add(treeKey(onCycle.id))
    onCycle = up
  }
  // Once round the cycle from there, keeping the first in sibling order.
  let head = onCycle
  for (
    let next = parentOf(onCycle);
    next !== undefined && next !== onCycle;
    next = parentOf(next)
  ) {
    if (compareSiblings(next, head) < 0) {
      head = next
    }
  }
  return head
}

/**
 * Nests `records` by their `parent_id`.
 *
 * - A record whose `parent_id` is `null`, or names no record of the list,
 *   is a top-level node.
 * - The rows of a cycle (a record that is, through its parents, its own
 *   ancestor) hang under the first of them in sibling order, which becomes
 *   a top-level node after the others; the cycle is cut there, and the rows
 *   that hang below the cycle stay under the parents that they name.
 * - A later record with a key already seen is left out: a key names one
 *   node.
 *
 * @param records - the flat rows, in any order.
 * @returns the tree, each record once.
 */
export function buildTree<R extends TreeRecord>(
  records: readonly R[]
): BuiltTree<R> {
  const byKey = new Map<string, R>()
  for (const record of records) {
    const key = treeKey(record.id)
    if (!byKey.has(key)) {
      byKey.set(key, record)
    }
  }
  const unique = [...byKey.values()].sort(compareSiblings)
  const childrenOf = new Map<string, R[]>()
  const tops: R[] = []
  for (const record of unique) {
    const parent = record.parent_id
    if (parent === null || !byKey.has(treeKey(parent))) {
      tops.push(record)
    } else {
      const siblings = childrenOf.get(treeKey(parent)) ?? []
      siblings.push(record)
      childrenOf.set(treeKey(parent), siblings)
    }
  }

  const nodes = new Map<string, TreeNode<R>>()
  const parents = new Map<string, string | null>()

  /**
   * Starts a node: places it under its parent and claims its children, so
   * that a cycle back to any of them finds it placed and stops there.
   */
  const open = (
    record: R,
    depth: number,
    rooted: boolean,
    parent: string | null
  ): Frame<R> => {
    const key = treeKey(record.id)
    parents.set(key, parent)
    const pending = (childrenOf.get(key) ?? []).filter(
      (child) => !parents.has(treeKey(child.id))
    )
    for (const child of pending) {
      parents.set(treeKey(child.id), key)
    }
    return { record, key, depth, rooted, pending, built: [] }
  }

  /**
   * Builds the node of a top-level record with everything below it. An
   * explicit stack instead of recursion: a long chain of rows must not
   * overflow the call stack.
   */
  const build = (record: R): TreeNode<R> => {
    const stack: Frame<R>[] = [open(record, 1, record.parent_id === null, null)]
    for (;;) {
      const frame = stack[stack.length - 1]
      const child = frame.pending.shift()
      if (child !== undefined) {
        stack.push(open(child, frame.depth + 1, frame.rooted, frame.key))
        continue
      }
      stack.pop()
      const node: TreeNode<R> = {
        record: frame.record,
        key: frame.key,
        depth: frame.depth,
        rooted: frame.rooted,
        children: frame.built,
      }
      nodes.set(frame.key, node)
      const parent = stack.at(-1)
      if (parent === undefined) {
        return node
      }
      parent.built.push(node)
    }
  }

  const roots = tops.map(build)
  // What is left hangs on a cycle: no top-level node leads to it. Each cycle
  // starts a top-level node of its own at its first row, from which the
  // build reaches every row that hangs below the cycle, under its parent.
  for (const record of unique) {
    if (!parents.has(treeKey(record.id))) {
      roots.push(build(cycleHead(record, byKey)))
    }
  }
  return { roots, nodes, parents }
}

/**
 * The keys of the nodes above a node, from the top level down to its parent.
 *
 * @param tree - the built tree.
 * @param id - the node's id or key.
 * @returns the ancestors' keys; empty for a top-level node and for an id
 *   that names no node.
 */
export function ancestorKeys<R extends TreeRecord>(
  tree: BuiltTree<R>,
  id: Identifier
): string[] {
  const way: string[] = []
  let parent = tree.parents.get(treeKey(id)) ?? null
  // The built tree has no cycle, so the walk ends at a root.
  while (parent !== null) {
    way.unshift(parent)
    parent = tree.parents.get(parent) ?? null
  }
  return way
}

/**
 * Tells whether a node may take a child under a tree's depth cap.
 *
 * @param node - the node: its depth, 1 on the top level, and whether that
 *   depth is its record's own (`rooted`). Under a cap, a node that is not
 *   rooted takes no child: its record is deeper than the tree shows it, or
 *   on a cycle, so the server would count the child deeper than the cap
 *   allows or refuse it.
 * @param maxDepth - the cap; `undefined` for a tree of any depth.
 * @returns `true` when the child's depth, `depth + 1`, is within the cap.
 */
export function canHaveChildren(
  node: Pick<TreeNode<TreeRecord>, "depth" | "rooted">,
  maxDepth: number | undefined
): boolean {
  return maxDepth === undefined || (node.rooted && node.depth < maxDepth)
}

/**
 * Finds the parent of a record as the rows have it, which are ahead of what
 * the record itself says of its parent once a move was shown
 * (`moveInTree` of `./tree-moves.ts` changes `parent_id` only).
 *
 * @param records - the flat rows, in any order.
 * @param id - the record's id or key.
 * @returns the parent's row; `null` for a record on the top level;
 *   `undefined` when the rows do not tell: the record is not among them, or
 *   it names a parent that is not (`buildTree` shows such a record on the
 *   top level, where it is not).
 */
export function parentInTree<R extends TreeRecord>(
  records: readonly R[],
  id: Identifier
): R | null | undefined {
  const find = (wanted: Identifier) =>
    records.find((record) => treeKey(record.id) === treeKey(wanted))
  const parent = find(id)?.parent_id
  return parent === undefined || parent === null ? parent : find(parent)
}
