/**
 * „Fel” and „Le” of the generic tree screen (ADR 0018 §3.4, "Keyboard and
 * buttons"): the selected node moves one place up or down among its
 * siblings, with buttons that the keyboard reaches like any other, so a
 * move needs no mouse. A move to another parent („Beljebb”, „Kijjebb”) and
 * drag and drop come with their own slices.
 *
 * The move follows ADR 0018 §3.4's "Server is authoritative": the tree shows
 * it at once (`moveAmongSiblings` of `./tree-moves.ts`, the server's own
 * plan of the move), the request goes to the data provider's `moveInTree`,
 * and the whole tree that the server answers replaces what the tree shows.
 * A refused move puts back what the tree showed before it and shows the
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
 * sibling, which takes the focus from the button that was pressed, and a
 * button at the end of the list becomes disabled. So after each move that
 * took the focus away, the pressed button gets it back, or the other one
 * when the pressed one has nowhere left to go, and a press of Enter or Space
 * can follow the last.
 *
 * The screen's polite status line, for a screen reader, says where the node
 * is once the server has moved it, in the tree that the server answered
 * (`TreeMoveCallbacks.onMoved`), never on the press: a refused move did not
 * happen, so its refusal clears the line (`onRefused`), and the
 * notification says why.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import { ArrowDown, ArrowUp } from "lucide-react"
import { useDataProvider } from "ra-core"
import { useCallback, useLayoutEffect, useRef, type FocusEvent } from "react"

import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { useNotifyRejection } from "@/resources/notify-rejection"

import type { TreeRecord } from "./tree-model"
import { moveAmongSiblings, type SiblingPlace } from "./tree-moves"
import { treeMoveKey, treeQueryKey } from "./tree-queries"

/** One press of „Fel” or „Le”. */
interface Move<R extends TreeRecord> {
  /** The record, as the tree showed it when the button was pressed. */
  readonly record: R
  /** Where it goes among its siblings, from 0. */
  readonly index: number
}

/** What the tree screen hears of its moves, through {@link useTreeMove}. */
export interface TreeMoveCallbacks<R extends TreeRecord> {
  /**
   * The server has moved a record: called for every answered move, also one
   * whose answer does not replace the tree since a later move is pending.
   *
   * @param record - the record, as the tree showed it when it was pressed.
   * @param tree - the whole tree that the server answered.
   */
  readonly onMoved?: (record: R, tree: readonly R[]) => void
  /** The server refused a move, or its request failed: it was put back. */
  readonly onRefused?: () => void
}

/** What {@link useTreeMove} gives the tree screen. */
export interface TreeMove<R extends TreeRecord> {
  /**
   * Moves a record to an index among its siblings.
   *
   * @param record - the record, as the tree shows it.
   * @param index - its new index, from 0.
   */
  readonly move: (record: R, index: number) => void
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
    gcTime: 0,
    mutationFn: async ({ record, index }: Move<R>) => {
      const { data } = await dataProvider.moveInTree<R>(resource, {
        id: record.id,
        parentId: record.parent_id,
        index,
      })
      return data
    },
    onMutate: async ({ record, index }: Move<R>) => {
      // A read that is on its way may hold the tree before the move.
      await queryClient.cancelQueries({ queryKey })
      const before = queryClient.getQueryData<R[]>(queryKey)
      const moved =
        before === undefined
          ? undefined
          : moveAmongSiblings(before, record.id, index)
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
    (record: R, index: number) => {
      mutate({ record, index })
    },
    [mutate]
  )
  return { move }
}

/** Props of {@link MoveButtons}. */
export interface MoveButtonsProps<R extends TreeRecord> {
  /** The selected node's record. */
  readonly record: R
  /** Its place among its siblings. */
  readonly place: SiblingPlace
  /** Its name, for the buttons' tooltips. */
  readonly name: string
  /** The move of the screen's {@link useTreeMove}. */
  readonly move: TreeMove<R>["move"]
}

/** Which of the two buttons was pressed. */
type Direction = "up" | "down"

/**
 * Whether the focus was taken from the buttons: it is on the page's body,
 * nowhere, or on one of them that is now disabled.
 *
 * @param buttons - the two buttons.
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
 * „Fel” and „Le” of the selected node: one place up or down among its
 * siblings, each disabled where the node has nowhere to go.
 *
 * @param props - see {@link MoveButtonsProps}.
 * @returns the two buttons.
 */
export function MoveButtons<R extends TreeRecord>({
  record,
  place,
  name,
  move,
}: MoveButtonsProps<R>) {
  const t = useT()
  const up = useRef<HTMLButtonElement>(null)
  const down = useRef<HTMLButtonElement>(null)
  // The button last pressed, until the focus goes elsewhere on purpose. It
  // stays while the moves are answered: a refused one puts the node back,
  // which can take the focus away once more.
  const pressed = useRef<Direction | null>(null)
  useLayoutEffect(() => {
    const direction = pressed.current
    if (direction === null || !focusLost([up.current, down.current])) {
      return
    }
    const [wanted, other] =
      direction === "up"
        ? [up.current, down.current]
        : [down.current, up.current]
    const target = wanted?.disabled === false ? wanted : other
    if (target?.disabled === false) {
      target.focus()
    }
  }, [place.index, place.count])
  const press = (direction: Direction) => {
    const index = place.index + (direction === "up" ? -1 : 1)
    pressed.current = direction
    move(record, index)
  }
  const onBlur = (event: FocusEvent<HTMLButtonElement>) => {
    // A focus that leaves for another element was moved by the user; one
    // that leaves for nowhere was taken by the move.
    const next = event.relatedTarget
    if (next !== null && next !== up.current && next !== down.current) {
      pressed.current = null
    }
  }
  return (
    <>
      <Button
        ref={up}
        type="button"
        variant="outline"
        size="sm"
        className="shrink-0"
        disabled={place.index <= 0}
        title={t("tree.move_up_help", { name })}
        onClick={() => press("up")}
        onBlur={onBlur}
      >
        <ArrowUp aria-hidden />
        {t("tree.move_up")}
      </Button>
      <Button
        ref={down}
        type="button"
        variant="outline"
        size="sm"
        className="shrink-0"
        disabled={place.index >= place.count - 1}
        title={t("tree.move_down_help", { name })}
        onClick={() => press("down")}
        onBlur={onBlur}
      >
        <ArrowDown aria-hidden />
        {t("tree.move_down")}
      </Button>
    </>
  )
}
