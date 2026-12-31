/**
 * The week editor of „Heti étlap” (ADR 0018 §4.2, §4.4; parity NEW-11,
 * CAN-02): Monday to Friday of one week, each row with three dish pickers,
 * saved together with one „Mentés”, which `PUT`s the week
 * (`saveCanteenWeek` of `./canteen-week-handlers.ts`). An account that may
 * list the week but not save it gets the read-only grid instead
 * (`./CanteenWeekGrid.tsx`), whose row heading, columns, link to a day's
 * form and weekend's days this screen shares.
 *
 * The form is ra-core's `Form` over exactly the save's request
 * (`weekFormValues`): one row for each weekday, with its date, the day that
 * the page loaded on it with that day's version, and its slots. A row's
 * slots are one input at `days.<row>.dish_ids`, as the single-day form's
 * slots are one input at `dish_ids` (`src/resources/canteen-days/DishSlotsInput.tsx`),
 * for the same reason: the server refuses the slots of a row as a whole
 * (`canteen.dish_count` at `days.<row>.dish_ids`) or one slot
 * (`canteen.dish_repeated` and `field_unavailable_record` at
 * `days.<row>.dish_ids.<slot>`), and react-hook-form keeps a refusal until
 * the next save checks the input that its path is under. Each slot is the
 * dish picker of ADR 0018 §4.3, whose course defaults to soup, main dish and
 * dessert and can be switched, so a day with two main dishes takes two
 * clicks. How many dishes a row takes is the server's rule alone (SHR-18),
 * which the help text above the rows says beforehand.
 *
 * An empty row means no menu that day (ADR 0018 §4.2). A save that empties
 * the row of a day that the page loaded moves that day to the trash, so it
 * first asks in the page, in a dialog that lists the affected dates
 * (ADR 0018 §4.4; never `window.confirm`), and only „Mentés és törlés”
 * sends it. A row that was loaded empty with its day, as the one imported
 * day without a dish is, is no emptied row: the save leaves its day alone
 * and asks nothing about it (`emptiedDates`; research: DECISIONS R78
 * (D359)). A save sends every row, also one that the editor left alone:
 * the server compares each loaded day's version with the stored one and
 * refuses the whole save when one differs (`409 record_changed`). The page
 * then reads the week again, which puts the stored week into the form in
 * place of what was typed, and says why above the rows until the next
 * save: `errors.record_changed`, as every refused save does, and below it
 * `canteen.week.changed`, which says that the stored week is shown now.
 * A stored save's answer is the saved week, which takes the place of
 * the loaded one in the query cache and in the form. The slots stay open
 * during a save, because the editor stays on this page: a row that changed
 * meanwhile keeps its slots, unsaved, for the next save
 * (`weekValuesAfterSave`), as „Mentés és szerkesztés” of a resource's form
 * keeps its inputs (research: DECISIONS R89 (D406)). So only the save fills
 * the form anew, at once with the answer: ra-core's `Form` would put any new
 * week over every row, a moment later. A refusal of a row that changed
 * meanwhile comes as a notification that names the day, not at the row: it is
 * about slots that are no longer there (`src/resources/refused-values.ts`).
 *
 * The grid is entered from the keyboard (ADR 0018 §4.2, "Keyboard"): Tab
 * moves from slot to slot, row by row, and Enter picks the highlighted dish,
 * after which the focus is back on the slot. Each slot's button is therefore
 * the slot's one Tab stop, in the page's order of the rows and their slots;
 * a row's day link follows its third slot. How a search is opened by typing
 * and a dish taken off with a key is the picker's (`keyboardEntry`):
 * `src/resources/dishes/slot-keys.ts` has the rules. Those keys, and the day
 * link as a Tab stop, are confirmed as built (research: DECISIONS R80
 * (D364)). Each slot shows its course under its label, „Fogás:
 * Leves”, the course filter that „Fogás” in its search switches
 * (`showCourse`; ADR 0018 §4.2, "Slots"). A help line above the rows says
 * all this.
 */
import { useQueryClient } from "@tanstack/react-query"
import { Save } from "lucide-react"
import { Form, HttpError, useDataProvider, useInput, useNotify } from "ra-core"
import { useId, useImperativeHandle, useRef, useState, type Ref } from "react"
import {
  useFormContext,
  useFormState,
  type FieldValues,
  type UseFormReturn,
} from "react-hook-form"

import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { CanteenWeekRequest } from "@/bindings/CanteenWeekRequest"
import type { CanteenWeekResponse } from "@/bindings/CanteenWeekResponse"
import type { Weekday } from "@/bindings/Weekday"
import { FormError, FormField } from "@/components/admin"
import { Confirm } from "@/components/admin/confirm"
import { Button } from "@/components/ui/button"
import { DialogDescription } from "@/components/ui/dialog"
import { Table, TableBody, TableCell, TableRow } from "@/components/ui/table"
import { replaceCached } from "@/data-provider/admin-query-client"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { isRecord } from "@/data-provider/list-handlers"
import { isRecordChanged } from "@/data-provider/stale-save"
import { formatDay } from "@/i18n/dates"
import { useT, type TypedTranslate } from "@/i18n/keys"
import {
  CANTEEN_DAYS_RESOURCE,
  dishSlots,
} from "@/resources/canteen-days/canteen-day-handlers"
import {
  SLOT_COURSES,
  SLOT_LABELS,
} from "@/resources/canteen-days/DishSlotsInput"
import { DishPickerControl } from "@/resources/dishes/DishPicker"
import { useNotifyRejection } from "@/resources/notify-rejection"
import {
  sortRefusals,
  useNotifyRefusedBeforeChange,
} from "@/resources/refused-values"

import {
  CANTEEN_WEEKS_RESOURCE,
  emptiedDates,
  weekFormValues,
  weekSaveRequest,
  weekValuesAfterSave,
} from "./canteen-week-handlers"
import { canteenWeekQueryKey } from "./canteen-week-query"
import { DayHeading, DayLink, Header, WeekendDays } from "./CanteenWeekGrid"

/**
 * The form's source of a row's slots.
 *
 * @param row - the row's index, 0 for Monday.
 * @returns its path in the form and in the request, `days.<row>.dish_ids`.
 */
export function rowSource(row: number): string {
  return `days.${String(row)}.dish_ids`
}

/**
 * The three slots of one row, one input of the form.
 *
 * @param props.row - the row's index, 0 for Monday.
 * @param props.headingId - the id of the row's heading, its day of the week
 *   and date, which names the group of its slots.
 * @returns the slots, each with its own refusal, and the refusal of the row.
 */
function RowSlots({
  row,
  headingId,
}: {
  readonly row: number
  readonly headingId: string
}) {
  const {
    id,
    field,
    fieldState: { error },
  } = useInput({ source: rowSource(row) })
  const { getValues } = useFormContext()
  const slots = dishSlots(field.value)
  const groupId = `${id}-slots`
  // Only a refusal of the row as a whole has a message of its own; one of a
  // slot is an array of the slots' errors here, shown at its slot.
  const isRowRefused = typeof error?.message === "string"
  return (
    <FormField
      id={groupId}
      name={field.name}
      aria-labelledby={headingId}
      aria-describedby={isRowRefused ? `${groupId}-message` : undefined}
    >
      <div className="grid gap-4 sm:grid-cols-3">
        {SLOT_LABELS.map((label, slot) => (
          <DishPickerControl
            key={label}
            id={`${id}-${String(slot)}`}
            name={`${field.name}.${String(slot)}`}
            source={`${field.name}.${String(slot)}`}
            label={label}
            defaultCourse={SLOT_COURSES[slot]}
            value={slots[slot]}
            onChange={(value) => {
              // From the form's value, as in the single-day form.
              field.onChange(dishSlots(getValues(field.name)).with(slot, value))
            }}
            onBlur={field.onBlur}
            // react-hook-form focuses the first slot when the row is
            // refused.
            buttonRef={slot === 0 ? field.ref : undefined}
            disabled={field.disabled}
            // The grid is entered from the keyboard, and each slot shows its
            // course filter (the module's documentation above).
            keyboardEntry
            showCourse
          />
        ))}
      </div>
      <FormError />
    </FormField>
  )
}

/**
 * One row of the editor: the day's heading, its slots, and the link to the
 * single-day form of a day that the week holds.
 *
 * @param props.row - the row's index, 0 for Monday.
 * @param props.date - its calendar day.
 * @param props.weekday - its day of the week.
 * @param props.day - the day that the week holds there, or `null`.
 * @returns the table row.
 */
function EditorRow({
  row,
  date,
  weekday,
  day,
}: {
  readonly row: number
  readonly date: string
  readonly weekday: Weekday
  readonly day: CanteenDayResponse | null
}) {
  const headingId = useId()
  return (
    <TableRow data-date={date}>
      <DayHeading id={headingId} date={date} weekday={weekday} />
      <TableCell className="align-top whitespace-normal">
        <RowSlots row={row} headingId={headingId} />
      </TableCell>
      <TableCell className="text-right align-top">
        {/* Its history and its trash are the day's form's. A weekday
            without a day is entered here, so it has no create link. */}
        {day === null ? null : <DayLink date={date} day={day} />}
      </TableCell>
    </TableRow>
  )
}

/**
 * The form's „Mentés”, disabled while a save is on its way.
 *
 * @param props.buttonRef - takes the button, whose form the question's
 *   „Mentés és törlés” submits again.
 * @returns the submit button.
 */
function SaveWeekButton({
  buttonRef,
}: {
  readonly buttonRef: Ref<HTMLButtonElement>
}) {
  const t = useT()
  const { isSubmitting } = useFormState()
  return (
    <Button ref={buttonRef} type="submit" disabled={isSubmitting}>
      <Save aria-hidden />
      {t("ra.action.save")}
    </Button>
  )
}

/**
 * Hands react-hook-form's methods to the save, which stands around the form
 * and fills it.
 *
 * @param props.formRef - takes the methods; `null` once the form is gone.
 * @returns nothing to show.
 */
function FormMethods({ formRef }: { readonly formRef: Ref<UseFormReturn> }) {
  const form = useFormContext()
  useImperativeHandle(formRef, () => form, [form])
  return null
}

/**
 * Whether two lists of dates are the same dates in the same order.
 *
 * @param confirmed - the dates that the editor confirmed, if any.
 * @param emptied - the dates that the save empties.
 * @returns `true` when the confirmation covers exactly this save.
 */
function sameDates(
  confirmed: readonly string[] | undefined,
  emptied: readonly string[]
): boolean {
  return (
    confirmed !== undefined &&
    confirmed.length === emptied.length &&
    confirmed.every((date, index) => date === emptied[index])
  )
}

/**
 * What a day of the week is called in a sentence.
 *
 * @param t - fills a message key.
 * @param week - the week.
 * @param date - the day's date.
 * @returns its day of the week and its date, „Kedd, 2026. 12. 29.”.
 */
function dayName(t: TypedTranslate, week: CanteenWeekResponse, date: string) {
  const weekday = week.weekdays.find((row) => row.date === date)?.weekday
  return t("canteen.week.confirm_trash.day", {
    weekday: weekday === undefined ? "" : t(`enums.weekday.${weekday}`),
    date: formatDay(date),
  })
}

/**
 * The save of the editor's form, with its question and its refusals.
 *
 * @param week - the week that the form was filled with.
 * @returns the form's submit handler, the dates that the question lists
 *   (none while it is closed), its answers, whether the last save was
 *   refused for a changed week, and the refs of the form's methods and of the
 *   save button.
 */
function useWeekSave(week: CanteenWeekResponse) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const notifyRefusedBeforeChange = useNotifyRefusedBeforeChange()
  const [question, setQuestion] = useState<readonly string[]>([])
  const [isChanged, setChanged] = useState(false)
  // The dates that the editor confirmed, for the one submit that follows.
  const confirmed = useRef<readonly string[]>(undefined)
  const form = useRef<UseFormReturn>(null)
  const saveButton = useRef<HTMLButtonElement>(null)
  const { iso_year: isoYear, iso_week: isoWeek } = week
  const queryKey = canteenWeekQueryKey(isoYear, isoWeek)

  const submit = async (
    values: FieldValues
  ): Promise<Record<string, unknown> | undefined> => {
    const request: CanteenWeekRequest = weekSaveRequest(values)
    const emptied = emptiedDates(request, week)
    const answer = confirmed.current
    confirmed.current = undefined
    if (emptied.length > 0 && !sameDates(answer, emptied)) {
      setQuestion(emptied)
      return undefined
    }
    setChanged(false)
    try {
      const { data } = await dataProvider.saveCanteenWeek(
        CANTEEN_WEEKS_RESOURCE,
        { isoYear, isoWeek, data: request }
      )
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider); the sign-in page replaces the screen.
      if (!Array.isArray((data as Partial<typeof data>).weekdays)) {
        return undefined
      }
      // Before the page hears of the saved week, so that no pick and no save
      // comes between. The form is gone when the editor has left the week.
      form.current?.reset(
        weekValuesAfterSave(data, request, form.current.getValues())
      )
      replaceCached(queryClient, queryKey, data)
      // The single-day form and the days' list read the days afresh.
      void queryClient.invalidateQueries({
        queryKey: [CANTEEN_DAYS_RESOURCE],
      })
      notify("canteen.week.saved", { type: "success" })
      return undefined
    } catch (error) {
      if (
        error instanceof HttpError &&
        isRecord(error.body) &&
        isRecord(error.body.errors)
      ) {
        const { atInputs, late } = sortRefusals(
          error.body.errors,
          values,
          form.current?.getValues() ?? values
        )
        for (const [path, message] of late) {
          // The slots are all that changes in a row (`rowSource`).
          const date = request.days[Number(path.split(".")[1])]?.date
          if (date !== undefined) {
            notifyRefusedBeforeChange(dayName(t, week, date), message)
          }
        }
        // A refusal of a row's slots: ra-core shows it there.
        return atInputs
      }
      if (isRecordChanged(error)) {
        setChanged(true)
        // The stored week replaces the form's values (ADR 0018 §4.4), what was
        // picked meanwhile among them, as the notice above the rows says.
        await queryClient.invalidateQueries({ queryKey })
        const stored = queryClient.getQueryData<CanteenWeekResponse | null>(
          queryKey
        )
        if (stored !== undefined && stored !== null) {
          form.current?.reset(weekFormValues(stored))
        }
        return undefined
      }
      notifyRejection(error instanceof Error ? error : new Error(String(error)))
      return undefined
    }
  }

  return {
    submit,
    question,
    isChanged,
    form,
    saveButton,
    /** Closes the question; nothing is saved. */
    cancel: () => {
      setQuestion([])
    },
    /** Saves with the trash steps that the question listed. */
    confirm: () => {
      confirmed.current = question
      setQuestion([])
      saveButton.current?.form?.requestSubmit()
    },
  }
}

/**
 * The question before a save that empties the rows of loaded days.
 *
 * @param props.week - the week, for the dates' days of the week.
 * @param props.dates - the affected dates; the dialog is closed while
 *   there are none.
 * @param props.onCancel - closes it without a save.
 * @param props.onConfirm - saves.
 * @returns the dialog.
 */
function TrashQuestion({
  week,
  dates,
  onCancel,
  onConfirm,
}: {
  readonly week: CanteenWeekResponse
  readonly dates: readonly string[]
  readonly onCancel: () => void
  readonly onConfirm: () => void
}) {
  const t = useT()
  return (
    <Confirm
      isOpen={dates.length > 0}
      title={t("canteen.week.confirm_trash.title")}
      content={
        <>
          <DialogDescription>
            {t("canteen.week.confirm_trash.content")}
          </DialogDescription>
          <ul className="list-disc pl-6 text-sm">
            {dates.map((date) => (
              <li key={date}>{dayName(t, week, date)}</li>
            ))}
          </ul>
        </>
      }
      confirm="canteen.week.confirm_trash.confirm"
      confirmColor="warning"
      onClose={onCancel}
      onConfirm={onConfirm}
    />
  )
}

/**
 * The week editor: the weekdays' rows in a form with „Mentés”, and the
 * weekend's days below it, read-only.
 *
 * @param props.week - the week, as the server answered it.
 * @param props.label - the week's label, which names the weekdays' table.
 * @returns the form and the weekend's days.
 */
export function CanteenWeekEditor({
  week,
  label,
}: {
  readonly week: CanteenWeekResponse
  readonly label: string
}) {
  const t = useT()
  const save = useWeekSave(week)
  // The week that the form opens with, always the same: ra-core's `Form` puts
  // another one over every row. A later week comes from the save.
  const [opened] = useState(() => weekFormValues(week))
  return (
    <div className="flex flex-col gap-6">
      <Form record={opened} onSubmit={save.submit} noValidate>
        <FormMethods formRef={save.form} />
        <div className="flex flex-col gap-4">
          <p className="text-sm text-muted-foreground">
            {t("canteen.week.help")}
          </p>
          <p className="text-sm text-muted-foreground">
            {t("canteen.week.keyboard")}
          </p>
          {save.isChanged ? (
            // ADR 0064 §5: the code's own message first, then what the week
            // adds to it. The week offers no „Mentés így is” (ADR 0018
            // §4.4), so the stale-save notice of the forms is not used.
            <div
              role="alert"
              className="space-y-2 rounded-md border border-destructive p-3 text-sm text-destructive"
            >
              <p>{t("errors.record_changed")}</p>
              <p>{t("canteen.week.changed")}</p>
            </div>
          ) : null}
          <Table aria-label={label}>
            <Header />
            <TableBody>
              {week.weekdays.map((row, index) => (
                <EditorRow
                  key={row.date}
                  row={index}
                  date={row.date}
                  weekday={row.weekday}
                  day={row.day}
                />
              ))}
            </TableBody>
          </Table>
          <div>
            <SaveWeekButton buttonRef={save.saveButton} />
          </div>
        </div>
      </Form>
      <TrashQuestion
        week={week}
        dates={save.question}
        onCancel={save.cancel}
        onConfirm={save.confirm}
      />
      <WeekendDays week={week} />
    </div>
  )
}
