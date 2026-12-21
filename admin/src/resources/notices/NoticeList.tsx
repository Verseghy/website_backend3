/**
 * The „Értesítések” list (parity NEW-01, NEW-05; SHR-02, SHR-03, SHR-04,
 * SHR-05): the home page's live notices, the newest first
 * (`domain::notices::LIST`), or those in the trash.
 *
 * It shows the message, the link, the priority and the end of the
 * visibility, ADR 0019 §5's fields. The end is the Europe/Budapest wall
 * time that the server sends, as an event's (ADR 0010, as ADR 0097 §3 amends
 * its "Wire formats"; research: DECISIONS R62 (D279)), written as
 * ADR 0021 §5's date and time without any conversion (`formatWallTime`), so
 * the browser's own time zone never moves it, and „Nem jár le” for a notice
 * that never ends. Whether the home page shows a notice now is the server's
 * question, which compares the end with its own clock (`GET /notices`), so
 * the list marks no notice as ended by the browser's clock. The message, the
 * link and the end sort on the server, as the id does, the default: the end
 * by the stored instant, which in the repeated autumn hour can differ from
 * the order of the shown times. The priority does not sort, as the server
 * refuses it (`domain::notices::LIST`). The search box covers the message
 * and the link, and „Lomtár” lists the trash (`trashed=true`, ADR 0011 §8)
 * in the same order.
 *
 * A text longer than 40 characters is cut, with the whole text in its
 * tooltip (SHR-05). A row opens the notice's edit form (`./NoticeForm.tsx`),
 * as its „Szerkesztés” link does, and „Új” its create form, for an account
 * that the access map offers them. „Törlés” moves the row's notice to the
 * trash, or the selected notices at once (ADR 0056); in the trash a row has
 * „Visszaállítás” and, for an admin, „Végleges törlés”, which deletes the
 * notice and its earlier versions (`src/resources/trash/`). No other record
 * refers to a notice, so the server refuses none of these steps but for a
 * notice that is no longer where the step expects it.
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { NoticeResponse } from "@/bindings/NoticeResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { formatWallTime } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The notices' default order: the newest first, as the server orders them
 * when a request names no sort (`domain::notices::LIST`).
 */
export const NOTICE_LIST_SORT: SortPayload = { field: "id", order: "DESC" }

/**
 * The notices' filters, always in view: the search box over the message and
 * the link, and „Lomtár”.
 */
const NOTICE_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/**
 * A notice's priority, in words.
 *
 * @param props.notice - the row's notice.
 * @returns the cell's content.
 */
function Priority({ notice }: { readonly notice: NoticeResponse }) {
  const t = useT()
  return <>{t(`enums.notice_priority.${notice.priority}`)}</>
}

/**
 * A notice's end of the visibility, as ADR 0021 §5's date and time in
 * Budapest, or „Nem jár le”.
 *
 * @param props.notice - the row's notice.
 * @returns the cell's content: a `<time>` element, whose `dateTime` keeps
 *   the whole wall time.
 */
function VisibleUntil({ notice }: { readonly notice: NoticeResponse }) {
  const t = useT()
  const { visible_until } = notice
  if (visible_until === null) {
    return (
      <span className="text-muted-foreground">
        {t("resources.notices.never")}
      </span>
    )
  }
  return (
    <time dateTime={visible_until} className="whitespace-nowrap">
      {formatWallTime(visible_until)}
    </time>
  )
}

/**
 * The list screen of the `notices` resource.
 *
 * @returns the list page.
 */
export function NoticeList() {
  return (
    <ResourceList<NoticeResponse>
      sort={NOTICE_LIST_SORT}
      filters={NOTICE_LIST_FILTERS}
    >
      <TrashDataTable<NoticeResponse> rowButtons={<CanAccessEditButton />}>
        <DataTable.Col<NoticeResponse>
          source="message"
          field={TruncatedTextField}
        />
        <DataTable.Col<NoticeResponse>
          source="link"
          field={TruncatedTextField}
        />
        <DataTable.Col<NoticeResponse>
          source="priority"
          disableSort
          render={(notice) => <Priority notice={notice} />}
        />
        <DataTable.Col<NoticeResponse>
          source="visible_until"
          render={(notice) => <VisibleUntil notice={notice} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
