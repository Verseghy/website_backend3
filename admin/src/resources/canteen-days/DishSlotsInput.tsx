/**
 * The single-day form's dishes, „Ételek” (parity CAN-02; ADR 0018 §4.1,
 * §4.5): three slots, „1. étel”, „2. étel” and „3. étel”, each one dish or
 * none, whose order is the order that the public site shows two dishes of one
 * course in.
 *
 * Why it is one input: the three slots are one value of the form,
 * `dish_ids`, the ids in the order of their slots with `null` for an empty
 * one, which `canteenDayRequest` sends as the request's `dish_ids`. The
 * server refuses the slots as a whole (`canteen.dish_count`, at `dish_ids`)
 * or one slot (`canteen.dish_repeated` and `field_unavailable_record`, at
 * `dish_ids.<slot>`), and each refusal is shown where it belongs: the first
 * under the slots, the others under their slot. react-hook-form keeps a
 * refusal until the next save checks the input that its path is under, so
 * the input is registered at `dish_ids`, which both kinds are under: three
 * inputs at `dish_ids.0` to `dish_ids.2` would keep a refusal at `dish_ids`
 * for ever, and every later save would be refused in the browser.
 *
 * Each slot is the dish picker of ADR 0018 §4.3, a {@link DishPickerControl}
 * (parity CAN-03): it searches the live dishes on the server by name, grouped
 * by course with the slot's course first and each with its usage count,
 * creates a new dish of the slot's course inline, and shows a dish of the
 * day that went to the trash by its name, marked, so that the editor sees
 * which one to replace: the server refuses such a dish at its slot, since a
 * live day holds 2 or 3 live dishes (ADR 0018 §4.4, §4.5). The slots' own
 * courses are soup, main dish and dessert, the order of a meal
 * ({@link SLOT_COURSES}, ADR 0018 §4.2); a slot that holds a dish takes the
 * dish's course, and the editor switches it in the picker, for a day of
 * two main dishes, say.
 *
 * The form's value starts as three empty slots on a new day. A stored day and
 * a revision that „Visszaállítás erre a változatra” loads name only their
 * dishes, two or three, and the slots after them are empty
 * ({@link dishSlots}). Picking a dish fills its slot and leaves the others
 * as they are, so the change starts from the form's own value: the slots of
 * the last render lack what another slot got since, as when the dishes that
 * „Új étel” made for two slots are answered together. An emptied slot stays
 * where it is, and the server closes the gap when it saves (positions
 * `0..n-1`). How many dishes a day takes, and whether one repeats, is the
 * server's rule alone, shown in Hungarian (SHR-18); the help text says it
 * beforehand.
 */
import { FieldTitle, useInput, useResourceContext } from "ra-core"
import { useId } from "react"
import { useFormContext } from "react-hook-form"

import { FormError, FormField } from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import type { MessageKey } from "@/i18n/keys"
import type { DishCourse } from "@/bindings/DishCourse"
import { DishPickerControl } from "@/resources/dishes/DishPicker"

import { DISH_SLOTS, dishSlots } from "./canteen-day-handlers"

/** The form's value and the request's member that the slots are. */
export const DISH_SLOTS_SOURCE = "dish_ids"

/**
 * The label of each slot, in the order of the slots, which the week
 * editor's rows share (`src/resources/canteen-weeks/CanteenWeekEditor.tsx`).
 */
export const SLOT_LABELS = [
  "resources.canteen_days.slots.first",
  "resources.canteen_days.slots.second",
  "resources.canteen_days.slots.third",
] as const satisfies readonly MessageKey[]

/**
 * The course of each slot while it holds no dish and the editor has not
 * switched it, in the order of the slots: a meal's soup, main dish and
 * dessert (ADR 0018 §4.2).
 */
export const SLOT_COURSES = [
  "soup",
  "main_dish",
  "dessert",
] as const satisfies readonly DishCourse[]

/**
 * A new day's slots: all empty. One array for every render, so that
 * react-hook-form sees no new default.
 */
const EMPTY_SLOTS: readonly null[] = Array.from(
  { length: DISH_SLOTS },
  () => null
)

/** The help text under the slots, which says the rule of the server. */
const HELPER_TEXT: MessageKey = "resources.canteen_days.help.dish_ids"

/**
 * Renders the three slots of the surrounding canteen day form.
 *
 * @returns the slots' heading with the marker of a required field (SHR-07),
 *   each slot with its own error, the help text and the error of the slots
 *   as a whole.
 */
export function DishSlotsInput() {
  const resource = useResourceContext()
  const headingId = useId()
  const {
    id,
    field,
    fieldState: { error },
  } = useInput({ source: DISH_SLOTS_SOURCE, defaultValue: EMPTY_SLOTS })
  const { getValues } = useFormContext()
  const slots = dishSlots(field.value)
  const groupId = `${id}-slots`
  // Only a refusal of the slots as a whole has a message of its own; one of
  // a slot is an array of the slots' errors here, shown at its slot.
  const isGroupRefused = typeof error?.message === "string"
  const describedBy = [
    `${groupId}-description`,
    isGroupRefused ? `${groupId}-message` : "",
  ]
    .join(" ")
    .trim()
  return (
    <FormField
      id={groupId}
      name={field.name}
      aria-labelledby={headingId}
      aria-describedby={describedBy}
    >
      <span
        id={headingId}
        data-error={isGroupRefused}
        className="text-sm leading-none font-medium data-[error=true]:text-destructive"
      >
        <FieldTitle
          label="resources.canteen_days.fields.dish_ids"
          source={DISH_SLOTS_SOURCE}
          resource={resource}
          isRequired
        />
      </span>
      <div className="grid gap-4 sm:grid-cols-3">
        {SLOT_LABELS.map((label, slot) => (
          <DishPickerControl
            key={label}
            id={`${id}-${slot}`}
            name={`${field.name}.${slot}`}
            source={`${DISH_SLOTS_SOURCE}.${slot}`}
            label={label}
            defaultCourse={SLOT_COURSES[slot]}
            value={slots[slot]}
            onChange={(value) => {
              field.onChange(dishSlots(getValues(field.name)).with(slot, value))
            }}
            onBlur={field.onBlur}
            // react-hook-form focuses the first slot when the slots are
            // refused.
            buttonRef={slot === 0 ? field.ref : undefined}
            disabled={field.disabled}
          />
        ))}
      </div>
      <InputHelperText helperText={HELPER_TEXT} />
      <FormError />
    </FormField>
  )
}
