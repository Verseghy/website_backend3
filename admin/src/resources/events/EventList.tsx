/**
 * The „Események” list (parity EVT-01, EVT-03; SHR-02, SHR-03, SHR-04): the
 * live events of the school calendar, by start, the latest first
 * (`domain::events::LIST`), with the id as the tie-break of two events that
 * start together.
 *
 * It shows the title, the description, the start and the end, which EVT-01
 * names. The start and the end are the Europe/Budapest wall times that the
 * server sends (ADR 0010), written as ADR 0021 §5's date and time without any
 * conversion, so the browser's own time zone never moves them; a whole-day
 * event reads 00:00 to 23:59 (EVT-03). Each column sorts on the server: the
 * start and the end by the stored instant, which in the repeated autumn hour
 * can differ from the order of the shown times. The search box covers the
 * title and the description.
 *
 * A text longer than 40 characters is cut, with the whole text in its
 * tooltip (SHR-05). A row opens the event's edit form (`./EventForm.tsx`),
 * and „Új” its create form, for an account that the access map offers them.
 * The trash comes with its own slice, so the list selects no rows yet.
 */
import type { SortPayload } from "ra-core"

import type { EventResponse } from "@/bindings/EventResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM } from "@/data-provider/list-contract"
import { formatWallTime } from "@/i18n/dates"
import { ResourceList } from "@/resources/ResourceList"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The events' default order: the latest start first, as the server orders
 * them when a request names no sort (EVT-01, `domain::events::LIST`).
 */
const EVENT_LIST_SORT: SortPayload = { field: "starts_at", order: "DESC" }

/** The events' one filter: the search box over the title and description. */
const EVENT_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
]

/**
 * A start or an end, as ADR 0021 §5's date and time.
 *
 * @param props.wall - the wall time as the server sends it.
 * @returns the `<time>` element, whose `dateTime` keeps the whole value.
 */
function WallTime({ wall }: { readonly wall: string }) {
  return (
    <time dateTime={wall} className="whitespace-nowrap">
      {formatWallTime(wall)}
    </time>
  )
}

/**
 * The list screen of the `events` resource.
 *
 * @returns the list page.
 */
export function EventList() {
  return (
    <ResourceList<EventResponse>
      sort={EVENT_LIST_SORT}
      filters={EVENT_LIST_FILTERS}
    >
      {/* No rowClick: ra-core then opens the edit form only for an account
          that the access map offers it. */}
      <DataTable<EventResponse> bulkActionButtons={false}>
        <DataTable.Col<EventResponse>
          source="title"
          field={TruncatedTextField}
        />
        <DataTable.Col<EventResponse>
          source="description"
          field={TruncatedTextField}
        />
        <DataTable.Col<EventResponse>
          source="starts_at"
          render={({ starts_at }) => <WallTime wall={starts_at} />}
        />
        <DataTable.Col<EventResponse>
          source="ends_at"
          render={({ ends_at }) => <WallTime wall={ends_at} />}
        />
      </DataTable>
    </ResourceList>
  )
}
