/**
 * The filter form of every list: ra-core's `FilterLiveForm`, kept from
 * bringing back a filter that was removed, or a list that was left.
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
 *
 * So this form notes which fields were edited since it last sent, sends only
 * those, over the filters that the list has, and gives every other field the
 * list's value whenever the list's filters change. Edits not sent yet are
 * dropped when the list is left. ra-core itself is neither patched nor copied
 * (`admin/CLAUDE.md`, "Dependencies"). The kit's `FilterForm` renders it, so
 * no screen uses it directly.
 *
 * One case remains. The filter menu, a saved query, the Back button and an
 * opened row change the address, and this form learns of it only when the page
 * renders again. If the half second ends in between, which takes milliseconds,
 * the edit is still sent over the old filters.
 */
import cloneDeep from "lodash/cloneDeep"
import get from "lodash/get"
import isEqual from "lodash/isEqual"
import set from "lodash/set"
import {
  FilterLiveForm,
  ListContext,
  getFilterFormValues,
  useFilterContext,
  useListContext,
  type FilterLiveFormProps,
  type ListControllerResult,
} from "ra-core"
import {
  isValidElement,
  useEffect,
  useLayoutEffect,
  useRef,
  type ReactNode,
  type RefObject,
} from "react"
import { useFormContext } from "react-hook-form"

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
  /** The surrounding list. */
  readonly list: ListControllerResult
  /** The list's filter inputs. */
  readonly filters: ReactNode[] | undefined
  /** The names of the fields that were edited since the form last sent. */
  readonly unsent: RefObject<Set<string>>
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
      }
    })
    return unsubscribe
  }, [unsent, watch])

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

  // The remove button beside a filter. The other edits go out with the removal:
  // sent on their own before the list shows it, they would undo it, because
  // ra-core replaces all filters at once.
  const hideFilter = (source: string) => {
    unsent.current.delete(source)
    if (isValid) {
      sendEdits(getValues())
    }
    list.hideFilter(source)
  }

  return (
    <ListContext.Provider value={{ ...list, hideFilter }}>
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

  // ra-core sends what still waits when its form unmounts, in a layout effect's
  // cleanup. React runs the parent's layout cleanup first, so this one leaves
  // nothing to send. The cleanup of a `useEffect` would run too late.
  useLayoutEffect(() => {
    const edits = unsent.current
    return () => {
      edits.clear()
    }
  }, [])

  const sendEdits = (values: object) => {
    // The list can show a removal before the effect of `FollowingFields` runs.
    dropRemovedFilters(unsent.current, filters, list)
    // Every edit was sent already, or its filter removed. Sending again would
    // only lead back to the first page.
    if (unsent.current.size === 0) {
      return
    }
    const next = cloneDeep(list.filterValues)
    for (const name of unsent.current) {
      set(next, name, get(values, name))
    }
    unsent.current.clear()
    list.setFilters(next)
  }

  // Only ra-core's form has `sendEdits` as its `setFilters`; the inputs get
  // the list's own.
  return (
    <ListContext.Provider value={{ ...list, setFilters: sendEdits }}>
      <FilterLiveForm {...rest}>
        <FollowingFields
          list={list}
          filters={filters}
          unsent={unsent}
          sendEdits={sendEdits}
        >
          {children}
        </FollowingFields>
      </FilterLiveForm>
    </ListContext.Provider>
  )
}
