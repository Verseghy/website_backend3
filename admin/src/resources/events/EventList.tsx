/**
 * The „Események” list (parity EVT-01, EVT-03, EVT-04; SHR-02, SHR-03,
 * SHR-04; NEW-05): the live events of the school calendar, by start, the
 * latest first (`domain::events::LIST`), with the id as the tie-break of two
 * events that start together, or those in the trash.
 *
 * It shows the title, the description, the start and the end, which EVT-01
 * names. The start and the end are the Europe/Budapest wall times that the
 * server sends (ADR 0010), written as ADR 0021 §5's date and time without any
 * conversion, so the browser's own time zone never moves them; a whole-day
 * event reads 00:00 to 23:59 (EVT-03). Each column sorts on the server: the
 * start and the end by the stored instant, which in the repeated autumn hour
 * can differ from the order of the shown times. The search box covers the
 * title and the description, and „Lomtár” lists the trash (`trashed=true`,
 * ADR 0011 §8) in the same order.
 *
 * A text longer than 40 characters is cut, with the whole text in its
 * tooltip (SHR-05). A row opens the event's edit form (`./EventForm.tsx`),
 * as its „Szerkesztés” link does, and „Új” its create form, for an account
 * that the access map offers them. „Törlés” moves the row's event to the
 * trash, or the selected events at once (ADR 0056, parity EVT-04); in the
 * trash a row has „Visszaállítás” and, for an admin, „Végleges törlés”, which
 * deletes the event and its earlier versions (`src/resources/trash/`). No
 * other record refers to an event, so the server refuses none of these steps
 * but for an event that is no longer where the step expects it.
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { EventResponse } from "@/bindings/EventResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { formatWallTime } from "@/i18n/dates"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The events' default order: the latest start first, as the server orders
 * them when a request names no sort (EVT-01, `domain::events::LIST`).
 */
const EVENT_LIST_SORT: SortPayload = { field: "starts_at", order: "DESC" }

/**
 * The events' filters, always in view: the search box over the title and
 * the description, and „Lomtár”.
 */
const EVENT_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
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
      <TrashDataTable<EventResponse> rowButtons={<CanAccessEditButton />}>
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
      </TrashDataTable>
    </ResourceList>
  )
}
