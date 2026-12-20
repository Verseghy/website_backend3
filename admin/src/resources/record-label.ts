/**
 * The text that names a record of any type by the label that the server
 * sends with it: an entry of the activity log, a row of the global trash and
 * the notices of a trash step (ADR 0011 §5, §8).
 *
 * The server keeps a label as it was written when the entry was made, and
 * sends it so. A canteen day has no title: its label is its calendar day as
 * the API writes one, `YYYY-MM-DD` (ADR 0011 §5's editorial note; research:
 * DECISIONS R65 (D291)). The admin shows that day as ADR 0021 §5 writes one,
 * `2026. 09. 01.`, with `formatDay`, as the canteen day screens do ("Show
 * „2026. 09. 01.” there too", research: DECISIONS R66 (D304)). That is the
 * screen's form only: the stored label, and what a filter or a link sends,
 * stay `YYYY-MM-DD`. Every other type's label is shown as the server sent
 * it.
 */
import { formatDay } from "@/i18n/dates"
import { CANTEEN_DAYS_RESOURCE } from "@/resources/canteen-days/canteen-day-handlers"

/**
 * Writes a record's label for the screen.
 *
 * @param resource - the record's type, an ra-core resource, as an entry's
 *   `entity_type` or a trash row's `resource` names it; `null` for an entry
 *   about no type.
 * @param label - the label, as the server sent it.
 * @returns a canteen day's label as `2026. 09. 01.`, or unchanged when it is
 *   no `YYYY-MM-DD` day (so a name that a screen has written already stays as
 *   it is); every other type's label unchanged.
 */
export function recordLabel(resource: string | null, label: string): string {
  return resource === CANTEEN_DAYS_RESOURCE ? formatDay(label) : label
}
