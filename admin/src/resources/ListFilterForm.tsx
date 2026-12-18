/**
 * The filter form of every list: ra-core's `FilterLiveForm`, kept from
 * bringing back a filter that was removed, or a list that was left, and from
 * undoing a click on the list, or being undone by one.
 *
 * Why it exists: half a second after an edit, ra-core's form sends every value
 * that it holds, and it can hold one that the list no longer has:
 *
 * - It skips the first change of the list's filters after an edit, taking it
 *   for the edit's own. An edit that changes no filter (a letter typed and
 *   deleted at once) leaves that skip for a later change, such as the removal
 *   of a filter, whose value then goes out again with the next search.
 * - A filter removed within the half second after its edit is sent all the
 *   same.
 * - A list left within the half second sends as it unmounts, which leads the
 *   editor back from the row that they just opened.
 * - ra-core builds every change of the list on the sort order, page and
 *   filters that the page shows, and react-router shows a new address in a
 *   transition, which takes a while on a slow machine. So a search sent just
 *   after a click on a column header undid the sort, and such a click just
 *   after a search was sent undid the search.
 *
 * So this form notes which fields were edited since it last sent, sends only
 * those, over the filters that the list has, and gives every other field the
 * list's value whenever the list's filters change. It has the page show the
 * current address just before it sends, and the search's address as soon as
 * there is one (`showAddress`). Edits not sent yet are dropped when the list is
 * left. ra-core itself is neither patched nor copied (`admin/CLAUDE.md`,
 * "Dependencies"). The kit's `FilterForm` renders it, so no screen uses it
 * directly.
 *
 * What remains: sending takes three timers (the half second, one of this form,
 * one of ra-core), each of the last two due as soon as it starts. A sort, a page
 * or a filter button clicked between them is joined with the search. But:
 *
 * - A filter removed in the filter menu, which is outside this form, between
 *   the first two comes back with the search.
 * - A new address between the last two (an opened row or any other page, a
 *   saved query, the Back button) is left again: ra-core's timer leads back to
 *   the list with the search.
 * - Two quick clicks on the list can undo each other without any search, which
 *   is ra-core's own and has nothing to do with this form.
 */
import cloneDeep from "lodash/cloneDeep"
import get from "lodash/get"
import isEqual from "lodash/isEqual"
import set from "lodash/set"
import {
  FilterLiveForm,
  ListContext,
  getFilterFormValues,
  useEvent,
  useFilterContext,
  useListContext,
  type FilterLiveFormProps,
  type ListControllerResult,
} from "ra-core"
import {
  isValidElement,
  useContext,
  useEffect,
  useLayoutEffect,
  useRef,
  type ReactNode,
  type RefObject,
} from "react"
import { useFormContext } from "react-hook-form"
import { UNSAFE_DataRouterContext, useLocation } from "react-router-dom"

/**
 * Whether a filter's value is empty, by the rule of the kit's private
 * `isEmptyValue`: an array or object is empty when all that it holds is.
 *
 * @param value - the value.
 * @returns whether it is empty.
 */
function isEmptyValue(value: unknown): boolean {
  if (value === undefined || value === null || value === "") {
    return true
  }
  return typeof value === "object" && Object.values(value).every(isEmptyValue)
}

/**
 * Drops the edits of the filters that have no field on the page, because they
 * were removed. Which ones have a field is the rule of the kit's
 * `FilterFormBase`.
 *
 * @param unsent - the names of the edited fields, which this changes.
 * @param filters - the list's filter inputs.
 * @param list - the list's filters, and those that the filter button added.
 */
function dropRemovedFilters(
  unsent: Set<string>,
  filters: ReactNode[] | undefined,
  {
    displayedFilters,
    filterValues,
  }: Pick<ListControllerResult, "displayedFilters" | "filterValues">
): void {
  for (const filter of filters ?? []) {
    if (!isValidElement<{ source: string; alwaysOn?: boolean }>(filter)) {
      continue
    }
    const { source, alwaysOn } = filter.props
    const hasField =
      alwaysOn === true ||
      displayedFilters?.[source] === true ||
      !isEmptyValue(get(filterValues, source))
    if (!hasField) {
      unsent.delete(source)
    }
  }
}

/** Props of {@link FollowingFields}. */
interface FollowingFieldsProps {
  /** The surrounding list, whose `setFilters` keeps the edits just sent. */
  readonly list: ListControllerResult
  /** The list's filter inputs. */
  readonly filters: ReactNode[] | undefined
  /** The names of the fields that were edited since the form last sent. */
  readonly unsent: RefObject<Set<string>>
  /** Called on every edit, which starts the half second again. */
  readonly onEdit: () => void
  /** Sends the edited ones of the form's values. */
  readonly sendEdits: (values: object) => void
  /** The filter inputs. */
  readonly children: ReactNode
}

/**
 * The inputs of the filter form. It notes their edits, and gives the others
 * the list's values when the list's filters change.
 *
 * @param props - see {@link FollowingFieldsProps}.
 * @returns the inputs.
 */
function FollowingFields({
  list,
  filters,
  unsent,
  onEdit,
  sendEdits,
  children,
}: FollowingFieldsProps) {
  const { displayedFilters, filterValues } = list
  const { formState, getValues, reset, watch } = useFormContext()
  const { isValid } = formState

  useEffect(() => {
    // An edit names its field; a reset names none.
    const { unsubscribe } = watch((_values, { name }) => {
      if (name !== undefined) {
        unsent.current.add(name)
        onEdit()
      }
    })
    return unsubscribe
  }, [onEdit, unsent, watch])

  const followed = useRef<string>(undefined)
  useEffect(() => {
    // Compared by value: a new page or sort order also makes new objects, and
    // must not undo an edit that was sent but has not reached the list yet.
    const state = JSON.stringify([filterValues, displayedFilters])
    if (state === followed.current) {
      return
    }
    followed.current = state

    dropRemovedFilters(unsent.current, filters, {
      displayedFilters,
      filterValues,
    })
    const held = getValues()
    const next = getFilterFormValues(held, filterValues)
    for (const name of unsent.current) {
      set(next, name, get(held, name))
    }
    // `reset`, not `setValue`, which ra-core would take for an edit and send.
    if (!isEqual(next, held)) {
      reset(next)
    }
  }, [displayedFilters, filterValues, filters, getValues, reset, unsent])

  // The remove button beside a filter, and a filter button such as „Lomtár”.
  // The other edits go out with the click, even if the half second is not over:
  // sent on their own before the list shows it, they would undo it, because
  // ra-core replaces all filters at once.
  const sendNow = () => {
    if (isValid) {
      sendEdits(getValues())
    }
  }
  const hideFilter = (source: string) => {
    unsent.current.delete(source)
    sendNow()
    list.hideFilter(source)
  }
  const setFilters: ListControllerResult["setFilters"] = (...args) => {
    sendNow()
    list.setFilters(...args)
  }

  return (
    <ListContext.Provider value={{ ...list, hideFilter, setFilters }}>
      {children}
    </ListContext.Provider>
  )
}

/**
 * Renders the filter form of the surrounding list.
 *
 * @param props - the props of ra-core's `FilterLiveForm`; `children` are the
 *   filter inputs.
 * @returns the form.
 */
export function ListFilterForm({ children, ...rest }: FilterLiveFormProps) {
  const list = useListContext()
  const filters = useFilterContext()
  const unsent = useRef(new Set<string>())
  // The edits that ra-core was given, until its timer puts them in the address.
  const justSent = useRef(new Map<string, unknown>())
  // The timer of `sendAfterClicks`.
  const timer = useRef<ReturnType<typeof setTimeout>>(undefined)
  const router = useContext(UNSAFE_DataRouterContext)?.router
  const shown = useLocation()

  // ra-core sends what still waits when its form unmounts, in a layout effect's
  // cleanup. React runs the parent's layout cleanup first, so this one leaves
  // nothing to send. The cleanup of a `useEffect` would run too late.
  useLayoutEffect(() => {
    const edits = unsent.current
    return () => {
      edits.clear()
    }
  }, [])

  const isLeft = () =>
    router !== undefined && router.state.location.pathname !== shown.pathname

  // Has the page show the router's address now, if it is a newer one of this
  // list, instead of when React gets to it. Never another page's: a lazy one
  // would blank the content while it loads. ra-core cannot pass react-router's
  // `flushSync`, and react-router takes it only with a navigation, so this one
  // leads to where the router already is. Only call it from a timer or a
  // microtask: React refuses `flushSync` while it renders. `useEvent` keeps
  // `shown` current.
  const showAddress = useEvent(() => {
    if (router === undefined || isLeft()) {
      return
    }
    const address = router.state.location
    if (address.key === shown.key) {
      return
    }
    void router.navigate(address, {
      replace: true,
      state: address.state as unknown,
      flushSync: true,
    })
  })

  // Does the same for the address that the search is about to get, right after
  // the timer in which ra-core changes it: a microtask comes before any click
  // that waits.
  const showNextAddress = () => {
    const unsubscribe = router?.subscribe(({ location }) => {
      if (location.key !== shown.key) {
        unsubscribe?.()
        queueMicrotask(showAddress)
      }
    })
  }

  // ra-core replaces all filters at once, and a filter button makes its own
  // from those that the page shows, which lack the edits just sent.
  const setFilters: ListControllerResult["setFilters"] = (
    filterValues,
    ...rest
  ) => {
    const next = cloneDeep(filterValues)
    for (const [name, value] of justSent.current) {
      set(next, name, value)
    }
    list.setFilters(next, ...rest)
  }

  const sendEdits = useEvent((values: object) => {
    // The list can show a removal before the effect of `FollowingFields` runs.
    dropRemovedFilters(unsent.current, filters, list)
    // Every edit was sent already, or its filter removed. Sending again would
    // only lead back to the first page.
    if (unsent.current.size === 0) {
      return
    }
    for (const name of unsent.current) {
      justSent.current.set(name, get(values, name))
    }
    unsent.current.clear()
    showNextAddress()
    setFilters(list.filterValues)
    // Comes after ra-core's timer, which is the older one. Not in
    // `showNextAddress`: a list can keep its filters out of the address
    // (`disableSyncWithLocation`).
    setTimeout(() => {
      justSent.current.clear()
    })
  })

  // ra-core changes the address in a timer that it starts on the click. A busy
  // browser can handle the click, then the end of the half second, and only
  // then that timer. So this waits for one timer more, which comes after it.
  const sendAfterClicks = (values: object) => {
    // Enter can come just before the end of the half second, and `cancelSend`
    // knows only one timer.
    clearTimeout(timer.current)
    timer.current = setTimeout(() => {
      if (isLeft()) {
        unsent.current.clear()
      }
      if (unsent.current.size === 0) {
        return
      }
      showAddress()
      sendEdits(values)
    })
  }

  // The values of a send that still waits are older than the edit.
  const cancelSend = useEvent(() => {
    clearTimeout(timer.current)
  })

  // Only ra-core's form has `sendAfterClicks` as its `setFilters`.
  return (
    <ListContext.Provider value={{ ...list, setFilters: sendAfterClicks }}>
      <FilterLiveForm {...rest}>
        <FollowingFields
          list={{ ...list, setFilters }}
          filters={filters}
          unsent={unsent}
          onEdit={cancelSend}
          sendEdits={sendEdits}
        >
          {children}
        </FollowingFields>
      </FilterLiveForm>
    </ListContext.Provider>
  )
}
