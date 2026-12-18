/**
 * The date and time input of an event's start and end, and of a notice's
 * end of the visibility: a Europe/Budapest wall time shown and typed as
 * `2026. 10. 24. 14:05` on the 24-hour clock (ADR 0021 §5), held in the form
 * as the API's `YYYY-MM-DD HH:MM:SS` (ADR 0010, the `EventWallTime`
 * binding).
 *
 * Why it exists: the kit's `DateTimeInput` is the browser's own
 * `<input type="datetime-local">`, which follows the browser, not the page:
 * an editor with an American English browser reads `10/24/2026, 2:05 PM`,
 * on the 12-hour clock, against ADR 0021 §5. It also turns the value into
 * an instant with the browser's own time zone, so an editor abroad would
 * save another time than the one typed; the server reads only the wall time
 * itself (ADR 0010). This input never makes a `Date` of the value: the text
 * is Budapest's time, whatever the browser's zone (`DateInput.test.tsx`
 * keeps the kit's inputs off every screen).
 *
 * The field is a text input, as `DateInput`'s is. Its seconds show only when
 * they are not zero, so a legacy time with a picker second is saved as it
 * is unless the editor types another one. The calendar button opens the
 * browser's own day calendar, through an invisible native date input behind
 * the field, not a date and time one, whose popup would show the browser's
 * clock: a picked day keeps the time that the field holds, or takes
 * `pickedTime`, such as 00:00 for a start and 23:59 for an end, the times of
 * a whole-day event (parity EVT-03). The button has the field's label as
 * its name.
 *
 * The form only ever gets a wall time or nothing from here, never a text
 * that names no time. While a time is half typed, the form keeps the one it
 * has. When the editor leaves the field or presses Enter, a text that names
 * no time empties the form's value and stays in the field with the error,
 * and the form refuses to save. Whether Budapest's clocks show the time is
 * the server's question: a time that the spring change skips comes back as
 * `field_invalid_time` at the field, and an end before the start as
 * `event.ends_before_start`, both in Hungarian (SHR-18).
 */
import { CalendarIcon } from "lucide-react"
import {
  FieldTitle,
  ValidationError,
  useInput,
  useResourceContext,
  type InputProps,
  type Validator,
} from "ra-core"
import { useId, useRef, useState } from "react"

import { FormField, FormLabel } from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import {
  formatWallTimeInput,
  isWallTime,
  parseWallTime,
  wallTimeOnDay,
} from "@/i18n/dates"
import type { MessageKey } from "@/i18n/keys"

/** The error shown for a text that names no time. */
const INVALID = "app.form.invalid_wall_time" satisfies MessageKey

/** Props of {@link WallTimeInput}. */
export interface WallTimeInputProps extends Pick<
  InputProps,
  "source" | "label" | "defaultValue" | "disabled"
> {
  /**
   * The time of day, `HH:MM:SS`, that a day picked in the calendar gets when
   * the field holds no time yet.
   */
  readonly pickedTime: string
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
  /** Further validators, such as ra-core's `required()`. */
  readonly validate?: Validator | Validator[]
}

/** A text that the editor typed. */
interface TypedText {
  /** The text. */
  readonly text: string
  /**
   * The form's value that the text belongs to. When the form holds another
   * one (a loaded revision, a form reset), the field shows that instead.
   */
  readonly over: unknown
  /** Whether the editor has left the field or pressed Enter since. */
  readonly left: boolean
}

/**
 * Reads the field's text.
 *
 * @param text - the text.
 * @returns the wall time as `YYYY-MM-DD HH:MM:SS`, `""` for a blank text, or
 *   `undefined` when the text names no time.
 */
function readText(text: string): string | undefined {
  return text.trim() === "" ? "" : parseWallTime(text)
}

/**
 * Whether the form's value is neither empty nor a wall time in the API's
 * form, such as a value that another client stored in the form's state.
 *
 * @param held - the form's value, `""` for none.
 * @returns `true` for a value that the server would refuse.
 */
function isNoWallTime(held: unknown): boolean {
  return held !== "" && !isWallTime(held)
}

/**
 * Renders the date and time field of the surrounding form.
 *
 * @param props - see {@link WallTimeInputProps}.
 * @returns the labelled text input, the calendar button and the error.
 */
export function WallTimeInput({
  source,
  label,
  defaultValue,
  disabled,
  pickedTime,
  helperText,
  validate = [],
}: WallTimeInputProps) {
  const resource = useResourceContext()
  const labelId = useId()
  const picker = useRef<HTMLInputElement>(null)

  // The typed text twice: the state is what the field shows, and the ref is
  // what the validator reads, because react-hook-form validates inside
  // `onChange`, before the new state is rendered.
  const [typed, setTyped] = useState<TypedText>()
  const latest = useRef<TypedText>(undefined)
  const keep = (next: TypedText | undefined) => {
    latest.current = next
    setTyped(next)
  }

  const checkTime: Validator = (value: unknown) => {
    const held = value ?? ""
    const isWrong =
      latest.current?.over === held
        ? readText(latest.current.text) === undefined
        : isNoWallTime(held)
    return isWrong ? INVALID : undefined
  }
  const {
    id,
    field: { ref, name, value, onChange, onBlur, disabled: isDisabled },
    fieldState: { error: formError },
    isRequired,
  } = useInput({
    source,
    defaultValue,
    disabled,
    // First, so that `required()` does not call an unreadable text missing.
    validate: [checkTime, ...[validate].flat()],
  })

  const held: unknown = value ?? ""
  const shown = typed?.over === held ? typed : undefined
  const text = shown?.text ?? formatWallTimeInput(String(held))
  const isWrong =
    shown === undefined
      ? isNoWallTime(held)
      : shown.left && readText(shown.text) === undefined
  const error = formError?.message ?? (isWrong ? INVALID : undefined)
  const errorId = `${id}-message`
  // The id that the kit's InputHelperText gives its text.
  const describedBy = [
    helperText === undefined ? "" : `${id}-description`,
    error === undefined ? "" : errorId,
  ]
    .join(" ")
    .trim()

  // A shown error of the form needs the value again, to be checked again.
  const give = (wall: string) => {
    if (wall !== held || formError !== undefined) {
      onChange(wall)
    }
  }
  const type = (next: string) => {
    const wall = readText(next)
    keep({ text: next, over: wall ?? held, left: false })
    if (wall !== undefined) {
      give(wall)
    }
  }
  const leave = () => {
    const wall = readText(text)
    keep(
      wall === undefined
        ? { text: text.trim(), over: "", left: true }
        : undefined
    )
    // Not `give`: passing through the field must not clear a server's error.
    if ((wall ?? "") !== held) {
      onChange(wall ?? "")
    }
  }
  // The time that a picked day keeps: the typed one, or the form's.
  const typedWall = readText(text)
  const current =
    typedWall !== undefined && typedWall !== ""
      ? typedWall
      : isWallTime(held)
        ? held
        : undefined

  return (
    <FormField id={id} name={name}>
      <FormLabel id={labelId} data-error={error !== undefined}>
        <FieldTitle
          label={label}
          source={source}
          resource={resource}
          isRequired={isRequired}
        />
      </FormLabel>
      <div className="relative w-60">
        {/* Behind the field, so the calendar opens under it. Out of the tab
            order and hidden from a screen reader: the button opens it. A
            date input, not a date and time one, whose popup would show the
            browser's clock. */}
        <input
          ref={picker}
          type="date"
          aria-hidden="true"
          tabIndex={-1}
          className="pointer-events-none absolute inset-0 opacity-0"
          value={current?.slice(0, 10) ?? ""}
          onChange={(event) => {
            const wall = wallTimeOnDay(event.target.value, current, pickedTime)
            keep(undefined)
            give(wall ?? "")
          }}
          disabled={isDisabled}
        />
        {/* Not in the kit's FormControl, which knows only the form's own
            errors. */}
        <Input
          ref={ref}
          id={id}
          name={name}
          className="relative pr-9"
          autoComplete="off"
          aria-required={isRequired}
          aria-invalid={error !== undefined}
          aria-describedby={describedBy === "" ? undefined : describedBy}
          value={text}
          onChange={(event) => {
            type(event.target.value)
          }}
          onBlur={() => {
            leave()
            onBlur()
          }}
          onKeyDown={(event) => {
            // Enter submits the form without leaving the field.
            if (event.key === "Enter") {
              leave()
            }
          }}
          disabled={isDisabled}
        />
        <Button
          type="button"
          variant="ghost"
          size="icon"
          className="absolute inset-y-0 right-0"
          aria-labelledby={labelId}
          aria-haspopup="dialog"
          disabled={isDisabled}
          onClick={() => {
            picker.current?.showPicker()
          }}
        >
          <CalendarIcon />
        </Button>
      </div>
      <InputHelperText helperText={helperText} />
      {error !== undefined && (
        <p id={errorId} className="text-sm text-destructive">
          <ValidationError error={error} />
        </p>
      )}
    </FormField>
  )
}
