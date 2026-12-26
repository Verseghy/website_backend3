/**
 * „Fel” and „Le” in a row of a list whose order the editors set by hand,
 * such as the partner banners' (parity NEW-02; ADR 0082): the row's record
 * moves one place up or down the live records, with buttons that the
 * keyboard reaches like any other. The tree's moves are
 * `src/components/tree/MoveButtons.tsx`; these are a flat list's.
 *
 * Where they show: only in the list's own order, by the place ascending,
 * with no search, no trash and no other filter, since only then are the
 * rows on screen neighbours in that order; otherwise the cell shows the
 * record's place alone. A record of the trash shows no place: it keeps the
 * place that it had when it was deleted, which a live record may hold by
 * now, and a restore puts it last (ADR 0082 §1), so the number would mean
 * nothing. They sit behind the `edit` gate of the row's record
 * (`useCanAccess`), which the server's move asks for too. „Fel” is disabled
 * on the first record and „Le” on the last.
 *
 * The move follows the server: the request goes to the data provider's
 * `moveInList`, and once it is answered the resource's lists are read again,
 * which then show the new order, and so is the record's history, which has a
 * `reorder` entry. A refused move shows the Hungarian message of the
 * refusal, and the list is read again. While a move of the resource is on
 * its way, the buttons of every row take no press (`aria-disabled`): the
 * places on screen are those before it, so another press would count from a
 * place that is gone.
 *
 * Focus: the table moves the row's DOM node, which can take the focus from
 * the button that was pressed, and a button at the end of the list becomes
 * disabled. So after a move that took the focus away, the pressed button
 * gets it back, or the other one when the pressed one has nowhere left to
 * go, as the tree's buttons do.
 */
import {
  useIsMutating,
  useMutation,
  useQueryClient,
} from "@tanstack/react-query"
import { ArrowDown, ArrowUp } from "lucide-react"
import {
  useCanAccess,
  useDataProvider,
  useListContext,
  useRecordContext,
  useResourceContext,
  type RaRecord,
} from "ra-core"
import { useLayoutEffect, useRef, type FocusEvent } from "react"

import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { useT, type MessageKey } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"

/** The `hu.ts` keys of the buttons; each tooltip gets the record's `name`. */
export interface ListOrderLabels {
  /** „Fel”. */
  readonly up: MessageKey
  /** What „Fel” does, with `%{name}`. */
  readonly upHelp: MessageKey
  /** „Le”. */
  readonly down: MessageKey
  /** What „Le” does, with `%{name}`. */
  readonly downHelp: MessageKey
  /** The place in the cell, with `%{place}`, the place from 1. */
  readonly place: MessageKey
}

/** Props of {@link ListOrderButtons}. */
export interface ListOrderButtonsProps {
  /** The record's place in the list, from 0: the list's sort field. */
  readonly source: string
  /** The record field whose text names the record in the tooltips. */
  readonly nameSource: string
  /** The texts. */
  readonly labels: ListOrderLabels
}

/** Which of the two buttons was pressed. */
type Direction = "up" | "down"

/**
 * The key of a resource's moves among react-query's mutations.
 *
 * @param resource - the ra-core resource.
 * @returns the key, which {@link useIsMutating} counts.
 */
export function listMoveKey(resource: string): readonly unknown[] {
  return [resource, "moveInList"]
}

/**
 * Whether the list on screen is in its own order: sorted by `source`
 * ascending, with no filter of any kind.
 *
 * @param sort - the list's sort.
 * @param sort.field - the sorted field.
 * @param sort.order - `ASC` or `DESC`.
 * @param filterValues - the list's filters, the search term among them.
 * @param source - the record's place field.
 * @returns `true` when the rows on screen are neighbours in the hand-set
 *   order.
 */
export function inOwnOrder(
  sort: { readonly field: string; readonly order: string },
  filterValues: Readonly<Record<string, unknown>>,
  source: string
): boolean {
  const filtered = Object.entries(filterValues).some(
    ([name, value]) =>
      value !== undefined &&
      value !== null &&
      value !== "" &&
      !(
        name === SEARCH_PARAM &&
        typeof value === "string" &&
        value.trim() === ""
      )
  )
  return sort.field === source && sort.order === "ASC" && !filtered
}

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
 * The cell of a row: the record's place and, in the list's own order and
 * for an account that may edit the record, „Fel” and „Le”.
 *
 * @param props - see {@link ListOrderButtonsProps}.
 * @returns the cell's content.
 */
export function ListOrderButtons({
  source,
  nameSource,
  labels,
}: ListOrderButtonsProps) {
  const t = useT()
  const record = useRecordContext<RaRecord>()
  const resource = useResourceContext() ?? ""
  const { sort, filterValues, total } = useListContext()
  const { canAccess } = useCanAccess({ resource, action: "edit", record })
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const mutationKey = listMoveKey(resource)
  const moving = useIsMutating({ mutationKey }) > 0
  const up = useRef<HTMLButtonElement>(null)
  const down = useRef<HTMLButtonElement>(null)
  // The button last pressed, until the focus goes elsewhere on purpose.
  const pressed = useRef<Direction | null>(null)
  const place: unknown = record?.[source]
  const index = typeof place === "number" ? place : undefined
  const count = typeof total === "number" ? total : undefined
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
  }, [index, count])
  const { mutate } = useMutation({
    mutationKey,
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async (target: number) => {
      if (record === undefined) {
        throw new Error("A list row without its record cannot be moved.")
      }
      return dataProvider.moveInList(resource, { id: record.id, index: target })
    },
    onSuccess: () => {
      if (record !== undefined) {
        refreshHistory({ resource, id: record.id })
      }
    },
    onError: (error) => {
      notifyRejection(error)
    },
    // Every list, record and picker of the resource holds the places.
    onSettled: () => queryClient.invalidateQueries({ queryKey: [resource] }),
  })
  if (record === undefined || index === undefined) {
    return null
  }
  // A record of the trash (the server sends `deleted` with those rows only)
  // has no place in the list: see the module's documentation.
  const deleted: unknown = record.deleted
  if (deleted !== undefined && deleted !== null) {
    return null
  }
  const placeText = t(labels.place, { place: index + 1 })
  if (
    !canAccess ||
    count === undefined ||
    !inOwnOrder(sort, filterValues, source)
  ) {
    return <span className="tabular-nums">{placeText}</span>
  }
  const name = String(record[nameSource] ?? "")
  const press = (direction: Direction) => {
    if (moving) {
      return
    }
    pressed.current = direction
    mutate(index + (direction === "up" ? -1 : 1))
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
    <div
      className="flex items-center gap-2"
      // A press must not open the row's record.
      onClick={(event) => {
        event.stopPropagation()
      }}
    >
      <span className="w-8 tabular-nums">{placeText}</span>
      <Button
        ref={up}
        type="button"
        variant="outline"
        size="sm"
        disabled={index <= 0}
        aria-disabled={moving || undefined}
        title={t(labels.upHelp, { name })}
        onClick={() => press("up")}
        onBlur={onBlur}
      >
        <ArrowUp aria-hidden />
        {t(labels.up)}
      </Button>
      <Button
        ref={down}
        type="button"
        variant="outline"
        size="sm"
        disabled={index >= count - 1}
        aria-disabled={moving || undefined}
        title={t(labels.downHelp, { name })}
        onClick={() => press("down")}
        onBlur={onBlur}
      >
        <ArrowDown aria-hidden />
        {t(labels.down)}
      </Button>
    </div>
  )
}
