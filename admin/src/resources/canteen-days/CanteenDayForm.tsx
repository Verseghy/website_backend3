/**
 * The create and edit pages of the canteen days, „menzanapok”: the
 * single-day form (parity CAN-02, CAN-03; ADR 0018 §4.1, §4.5): the day,
 * required, and its dishes in three slots, two or three of them filled.
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `CanteenDayRequest`. The day is a `DateInput`, which holds `YYYY-MM-DD`
 * (ADR 0010, ADR 0021 §5), and any day may have a menu, a Saturday school
 * day included: the week editor, which comes with its own slice, shows only
 * Monday to Friday. The dishes are {@link DishSlotsInput}. `required()` gives
 * the day its marker (SHR-07) and catches an empty one before a request; the
 * slots' marker is their heading's. Every other rule is the server's alone,
 * shown at its input in Hungarian (SHR-18): a day that another live day has
 * (`canteen.date_taken`), a day that has no Budapest midnight to store, and
 * the slots' rules.
 *
 * „Visszaállítás erre a változatra” loads both fields of the revision, the
 * dishes in their slots' order (ADR 0011 §4, ADR 0073 §2): a canteen day has
 * no field that says who sees it, so the form keeps none on a revert.
 */
import { required, type RaRecord } from "ra-core"

import { formatDay } from "@/i18n/dates"
import { DateInput } from "@/resources/DateInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import { DishSlotsInput } from "./DishSlotsInput"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * How a canteen day is named on its edit page and in the activity log's
 * type filter: by its day, as ADR 0021 §5 writes it. The server labels the
 * day's activity entries and its row in the global trash with the day as
 * `YYYY-MM-DD`, which those screens show in this form too (`recordLabel` of
 * `src/resources/record-label.ts`; research: DECISIONS R66 (D304)).
 *
 * @param record - the day, as the record route answered it.
 * @returns the day, such as `2026. 09. 01.`, or nothing for a record that
 *   holds none.
 */
export function canteenDayRepresentation(record: RaRecord): string {
  const { date } = record as Readonly<Record<string, unknown>>
  return typeof date === "string" ? formatDay(date) : ""
}

/**
 * The canteen day form: the day and the slots over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function CanteenDayForm() {
  return (
    <ResourceForm>
      <DateInput
        source="date"
        validate={REQUIRED}
        invalidMessage="app.form.invalid_day"
        helperText="resources.canteen_days.help.date"
      />
      <DishSlotsInput />
    </ResourceForm>
  )
}

/**
 * The create page of the `canteen_days` resource.
 *
 * @returns the page.
 */
export function CanteenDayCreate() {
  return (
    <ResourceCreate>
      <CanteenDayForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `canteen_days` resource.
 *
 * @returns the page.
 */
export function CanteenDayEdit() {
  return (
    <ResourceEdit>
      <CanteenDayForm />
    </ResourceEdit>
  )
}
