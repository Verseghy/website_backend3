/**
 * „Fel”, „Le”, „Beljebb” and „Kijjebb” of the generic tree screen (ADR 0018
 * §3.4, "Keyboard and buttons"): the selected node moves one place up or
 * down among its siblings, last under the sibling above it, or right after
 * its parent, with buttons that the keyboard reaches like any other, so a
 * move needs no mouse. Each button is disabled where the node has nowhere
 * to go that way, or where the server would refuse the move: a cycle, or a
 * subtree deeper than the tree's cap (`nodeMoves` of `./tree-moves.ts`).
 * A drop in the tree (`./use-tree-drag.ts`) is the same move, through the
 * same {@link useTreeMove}: what follows holds for both.
 *
 * The move follows ADR 0018 §3.4's "Server is authoritative": the tree shows
 * it at once (`moveInTree` of `./tree-moves.ts`, the server's own plan of
 * the move), the request goes to the data provider's `moveInTree`, and the
 * whole tree that the server answers replaces what the tree shows. A
 * refused move puts back what the tree showed before it and shows the
 * Hungarian message of the refusal, and the tree is read again.
 *
 * Several presses in a row each show at once, and their requests go one at
 * a time, in the order of the presses (react-query's mutation `scope`): each
 * index is counted in the tree that the presses before it left, which is
 * the tree that the server moves it in. Only the answer to the last pending
 * move replaces the tree, since an earlier one does not hold the later
 * moves yet. A move ends where it is going even when the screen is left
 * meanwhile: its callbacks are the mutation's own options.
 *
 * Focus: React moves the DOM node of a node that goes down past its
 * sibling, and mounts it anew under its new parent after „Beljebb” or
 * „Kijjebb”, which takes the focus from the button that was pressed, and a
 * button may become disabled. So the screen keeps the last press
 * ({@link usePressedMove}), which outlives the buttons, and after each move
 * that took the focus away the pressed button gets it back, or the first
 * other one that is enabled, and a press of Enter or Space can follow the
 * last.
 *
 * The screen's polite status line, for a screen reader, says where the node
 * is once the server has moved it, in the tree that the server answered
 * (`TreeMoveCallbacks.onMoved`), never on the press: a refused move did not
 * happen, so its refusal clears the line (`onRefused`), and the
 * notification says why.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import {
  ArrowDown,
  ArrowUp,
  ListIndentDecrease,
  ListIndentIncrease,
  type LucideIcon,
} from "lucide-react"
import { useDataProvider } from "ra-core"
import {
  useCallback,
  useLayoutEffect,
  useRef,
  type FocusEvent,
  type RefObject,
} from "react"

import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT, type MessageKey } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"

import { treeKey, type TreeRecord } from "./tree-model"
import { moveInTree, type NodeMoves, type TreeTarget } from "./tree-moves"
import { treeMoveKey, treeQueryKey } from "./tree-queries"

/** One press of a move button, or one drop. */
interface Move<R extends TreeRecord> {
  /** The record, as the tree showed it at the press or the drop. */
  readonly record: R
  /** Where it goes: the parent and the index among its other children. */
  readonly to: TreeTarget
}

/** What the tree screen hears of its moves, through {@link useTreeMove}. */
export interface TreeMoveCallbacks<R extends TreeRecord> {
  /**
   * The server has moved a record: called for every answered move, also one
   * whose answer does not replace the tree since a later move is pending.
   *
   * @param record - the record, as the tree showed it at the press or drop.
   * @param tree - the whole tree that the server answered.
   */
  readonly onMoved?: (record: R, tree: readonly R[]) => void
  /** The server refused a move, or its request failed: it was put back. */
  readonly onRefused?: () => void
}

/** What {@link useTreeMove} gives the tree screen. */
export interface TreeMove<R extends TreeRecord> {
  /**
   * Moves a record to an index among the children of a parent, its own or
   * another one.
   *
   * @param record - the record, as the tree shows it.
   * @param to - its new parent and its index among the parent's other
   *   children, from 0.
   */
  readonly move: (record: R, to: TreeTarget) => void
}

/**
 * The moves of a resource's tree, with the optimistic tree, the rollback
 * and the server's answer of the module documentation.
 *
 * @param resource - the ra-core resource, whose tree is under
 *   {@link treeQueryKey}.
 * @param callbacks - what the screen hears of each move's end; see
 *   {@link TreeMoveCallbacks}.
 * @returns the move.
 */
export function useTreeMove<R extends TreeRecord>(
  resource: string,
  callbacks: TreeMoveCallbacks<R> = {}
): TreeMove<R> {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const queryKey = treeQueryKey(resource)
  const mutationKey = treeMoveKey(resource)
  /** Whether a move is the only one that has not been answered. */
  const isLastMove = () => queryClient.isMutating({ mutationKey }) === 1
  const { mutate } = useMutation({
    mutationKey,
    // One request at a time, in the order of the presses; react-query runs
    // `onMutate` before the wait, so each press shows at once.
    scope: { id: `${resource}:moveInTree` },
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async ({ record, to }: Move<R>) => {
      const { data } = await dataProvider.moveInTree<R>(resource, {
        id: record.id,
        parentId: to.parentId,
        index: to.index,
      })
      return data
    },
    onMutate: async ({ record, to }: Move<R>) => {
      // A read that is on its way may hold the tree before the move.
      await queryClient.cancelQueries({ queryKey })
      const before = queryClient.getQueryData<R[]>(queryKey)
      // The buttons and the drops offer only moves within the cap, so the
      // shown move asks no cap of its own; the server's answer is the one
      // that counts.
      const moved =
        before === undefined
          ? undefined
          : moveInTree(before, record.id, to.parentId, to.index, undefined)
      if (moved !== undefined) {
        queryClient.setQueryData(queryKey, moved)
      }
      return { before }
    },
    onSuccess: async (tree, { record }) => {
      refreshHistory({ resource, id: record.id })
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider): the sign-in page replaces the screen.
      if (!Array.isArray(tree)) {
        return
      }
      callbacks.onMoved?.(record, tree)
      if (!isLastMove()) {
        return
      }
      // A read sent before the move committed would put the old tree back.
      await queryClient.cancelQueries({ queryKey })
      queryClient.setQueryData(queryKey, tree)
    },
    onError: (error, _move, context) => {
      // Put back at once what the tree showed before this press: the read
      // below may take long, or fail, and a later move that is still
      // pending sends no read at all.
      if (context?.before !== undefined) {
        queryClient.setQueryData(queryKey, context.before)
      }
      callbacks.onRefused?.()
      notifyRejection(error)
      // The server's tree is the one that counts; a later move that is
      // still pending brings it with its answer.
      if (isLastMove()) {
        void queryClient.invalidateQueries({ queryKey })
      }
    },
  })
  const move = useCallback(
    (record: R, to: TreeTarget) => {
      mutate({ record, to })
    },
    [mutate]
  )
  return { move }
}

/** Which of the four buttons was pressed. */
export type MoveDirection = keyof NodeMoves

/** The last press of a tree's move buttons, as the screen keeps it. */
export interface PressedMove {
  /** The key of the record whose button was pressed. */
  readonly key: string
  /** Which button. */
  readonly direction: MoveDirection
}

/**
 * The screen's memory of the last press of its move buttons, until the
 * focus goes elsewhere on purpose: the buttons of a node that moves to
 * another parent are mounted anew, and their own state would be gone.
 *
 * @returns the reference that the screen hands every {@link MoveButtons}.
 */
export function usePressedMove(): RefObject<PressedMove | null> {
  return useRef<PressedMove | null>(null)
}

/** Props of {@link MoveButtons}. */
export interface MoveButtonsProps<R extends TreeRecord> {
  /** The selected node's record. */
  readonly record: R
  /** Where each button takes it (`nodeMoves` of `./tree-moves.ts`). */
  readonly moves: NodeMoves
  /** Its name, for the buttons' tooltips. */
  readonly name: string
  /** The move of the screen's {@link useTreeMove}. */
  readonly move: TreeMove<R>["move"]
  /** The screen's {@link usePressedMove}: its last press of these buttons. */
  readonly pressedRef: RefObject<PressedMove | null>
}

/** The four buttons, in their order on the screen. */
const BUTTONS: readonly {
  readonly direction: MoveDirection
  readonly label: MessageKey
  readonly help: MessageKey
  readonly Icon: LucideIcon
}[] = [
  {
    direction: "up",
    label: "tree.move_up",
    help: "tree.move_up_help",
    Icon: ArrowUp,
  },
  {
    direction: "down",
    label: "tree.move_down",
    help: "tree.move_down_help",
    Icon: ArrowDown,
  },
  {
    direction: "in",
    label: "tree.move_in",
    help: "tree.move_in_help",
    Icon: ListIndentIncrease,
  },
  {
    direction: "out",
    label: "tree.move_out",
    help: "tree.move_out_help",
    Icon: ListIndentDecrease,
  },
]

/**
 * Whether the focus was taken from the buttons: it is on the page's body,
 * nowhere, or on one of them that is now disabled.
 *
 * @param buttons - the buttons.
 * @returns `true` when the focus is lost.
 */
function focusLost(buttons: readonly (HTMLButtonElement | null)[]): boolean {
  const active = document.activeElement
  return (
    active === null ||
    active === document.body ||
    buttons.some((button) => button === active && button.disabled)
  )
}

/**
 * „Fel”, „Le”, „Beljebb” and „Kijjebb” of the selected node, each disabled
 * where the node has nowhere to go that way.
 *
 * @param props - see {@link MoveButtonsProps}.
 * @returns the four buttons.
 */
export function MoveButtons<R extends TreeRecord>({
  record,
  moves,
  name,
  move,
  pressedRef,
}: MoveButtonsProps<R>) {
  const t = useT()
  const buttons = useRef(new Map<MoveDirection, HTMLButtonElement | null>())
  const key = treeKey(record.id)
  // Where the buttons lead, which every move changes: a move, or a new
  // mount, may have taken the focus.
  const offered = BUTTONS.map(({ direction }) => {
    const to = moves[direction]
    return to === undefined ? "-" : `${String(to.parentId)}:${to.index}`
  }).join(" ")
  useLayoutEffect(() => {
    const last = pressedRef.current
    const all = BUTTONS.map(({ direction }) => buttons.current.get(direction))
    if (last?.key !== key || !focusLost(all.map((each) => each ?? null))) {
      return
    }
    const wanted = buttons.current.get(last.direction)
    const target = [wanted, ...all].find(
      (button) => button !== undefined && button !== null && !button.disabled
    )
    target?.focus()
  }, [key, offered, pressedRef])
  const press = (direction: MoveDirection) => {
    const to = moves[direction]
    if (to === undefined) {
      return
    }
    pressedRef.current = { key, direction }
    move(record, to)
  }
  const onBlur = (event: FocusEvent<HTMLButtonElement>) => {
    // A focus that leaves for another element was moved by the user; one
    // that leaves for nowhere was taken by the move.
    const next = event.relatedTarget
    if (
      next !== null &&
      ![...buttons.current.values()].some((button) => button === next)
    ) {
      pressedRef.current = null
    }
  }
  return (
    <>
      {BUTTONS.map(({ direction, label, help, Icon }) => (
        <Button
          key={direction}
          ref={(button) => {
            buttons.current.set(direction, button)
          }}
          type="button"
          variant="outline"
          size="sm"
          className="shrink-0"
          disabled={moves[direction] === undefined}
          title={t(help, { name })}
          onClick={() => press(direction)}
          onBlur={onBlur}
        >
          <Icon aria-hidden />
          {t(label)}
        </Button>
      ))}
    </>
  )
}
