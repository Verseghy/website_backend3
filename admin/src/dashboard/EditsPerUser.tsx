/**
 * The dashboard's card of the edits per user (ADR 0019 §6; parity NEW-12): how
 * often each person changed the site's content in the last 90 and in the last
 * 30 days, as a table of bars (`./BarTable.tsx`) whose names open the activity
 * log of that person.
 *
 * The server sends it to the `admin` role alone, because it is about people;
 * an account without that role has no such member in its answer, whatever
 * permissions it has. What an edit is stands in `src/domain/dashboard.rs`, and
 * the card says it in a sentence, so that nobody reads a zero as „was not
 * there”.
 *
 * The order is that of the 90 days, which the bars show; the 30 days stand
 * beside them. Both numbers are of days, so the table shows its headers, unlike
 * the others, whose titles say what is counted.
 */
import { useCreatePath } from "ra-core"

import type { EditsPerUserResponse } from "@/bindings/EditsPerUserResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { useT } from "@/i18n/keys"
import {
  ACTIVITY_FILTERS,
  ACTIVITY_RESOURCE,
} from "@/resources/activity/activity-handlers"
import { filterSearch } from "@/resources/list-link"
import { formatCount } from "@/resources/media/media-format"

import { BarTable } from "./BarTable"

/** Props of {@link EditsPerUser}. */
export interface EditsPerUserProps {
  /** The section, as the server answered it. */
  readonly edits: EditsPerUserResponse
}

/**
 * The card of the edits per user.
 *
 * @param props - see {@link EditsPerUserProps}.
 * @returns the card with its table, or with a sentence instead of it when
 *   nobody edited in the last 90 days.
 */
export function EditsPerUser({ edits }: EditsPerUserProps) {
  const t = useT()
  const createPath = useCreatePath()
  const { rows, others } = edits
  const log = createPath({ resource: ACTIVITY_RESOURCE, type: "list" })
  const none = t("dashboard.edits.none", { smart_count: 90 })
  return (
    <Card data-testid="edits-per-user">
      <CardHeader>
        <CardTitle>
          <h2>{t("dashboard.edits.title")}</h2>
        </CardTitle>
        <CardDescription>
          {rows.length === 0 ? none : t("dashboard.edits.meaning")}
        </CardDescription>
      </CardHeader>
      {rows.length === 0 ? null : (
        <CardContent>
          <BarTable
            title={t("dashboard.edits.by_user")}
            rowHeader={t("dashboard.edits.user")}
            valueHeader={t("dashboard.last_days", { smart_count: 90 })}
            detailHeader={t("dashboard.last_days", { smart_count: 30 })}
            showHeaders
            rows={rows.map((person) => ({
              key: person.id,
              // As the log's own filter names an account out of use.
              name: person.active
                ? person.name
                : t("activity.inactive_actor", { name: person.name }),
              value: person.last_90_days,
              text: formatCount(person.last_90_days),
              detail: formatCount(person.last_30_days),
              to: `${log}${filterSearch({
                [ACTIVITY_FILTERS.actor]: String(person.id),
              })}`,
            }))}
            empty={none}
            note={
              others === 0
                ? undefined
                : t("dashboard.edits.other_users", { smart_count: others })
            }
          />
        </CardContent>
      )}
    </Card>
  )
}
