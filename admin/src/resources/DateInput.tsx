/**
 * The date input of the admin: a day shown and typed as `2026. 10. 24.`
 * (ADR 0021 §5), held in the form as `YYYY-MM-DD`.
 *
 * Why it exists: the kit's `DateInput` is the browser's own
 * `<input type="date">`, which shows the day in the browser's language, not
 * the page's, so an editor with an English browser reads `10/24/2026`. ADR
 * 0021 §5 has the first slice with a date input check that, and wrap it. So
 * every screen uses this one (a test in `DateInput.test.tsx` checks
 * `src/resources/`).
 *
 * The field is a text input. The calendar button opens the browser's own
 * calendar, through an invisible native date input behind the field. Only
 * that popup still follows the browser: its language, and also its first
 * weekday, which is Sunday in an American English browser although ADR 0021
 * §5 starts the week on Monday. A calendar of backend3's own can replace the
 * popup inside this component. The button has the field's label as its name.
 *
 * The form only ever gets a day or nothing from here, never a text that names
 * no day, which a list's filter form would send to the server. While a day is
 * half typed, the form keeps the day it has. When the editor leaves the field
 * or presses Enter, a text that names no day empties the form's value and
 * stays in the field with the error. A record form then refuses to save; a
 * list's filter (`filter`) counts as not set, and the other filters work on.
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
import { formatDay, parseDay } from "@/i18n/dates"
import type { MessageKey } from "@/i18n/keys"

/** Props of {@link DateInput}. */
export interface DateInputProps extends Pick<
  InputProps,
  "source" | "label" | "defaultValue" | "disabled" | "alwaysOn"
> {
  /** The `hu.ts` key of the error shown for a text that names no day. */
  readonly invalidMessage: MessageKey
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
  /** Further validators, such as ra-core's `required()`. */
  readonly validate?: Validator | Validator[]
  /**
   * Set on a filter of a list. ra-core's filter form applies no filter at all
   * while one of its fields is invalid, so there a text that names no day
   * shows its error without making the form invalid.
   */
  readonly filter?: boolean
}

/** A text that the editor typed. */
interface TypedText {
  /** The text. */
  readonly text: string
  /**
   * The form's value that the text belongs to. When the form holds another
   * one (a removed filter, a form reset), the field shows that instead.
   */
  readonly over: unknown
  /** Whether the editor has left the field or pressed Enter since. */
  readonly left: boolean
}

/**
 * Reads the field's text.
 *
 * @param text - the text.
 * @returns the day as `YYYY-MM-DD`, `""` for a blank text, or `undefined`
 *   when the text names no day.
 */
function readText(text: string): string | undefined {
  return text.trim() === "" ? "" : parseDay(text)
}

/**
 * Whether the form's value is neither empty nor a day in the ISO form. The
 * address of a list can hold any filter value, also the Hungarian form of a
 * day, which the server does not read.
 *
 * @param held - the form's value, `""` for none.
 * @returns `true` for a value that the server would refuse.
 */
function isNoIsoDay(held: unknown): boolean {
  return held !== "" && parseDay(String(held)) !== held
}

/**
 * Renders the date field of the surrounding form.
 *
 * @param props - see {@link DateInputProps}.
 * @returns the labelled text input, the calendar button and the error.
 */
export function DateInput({
  source,
  label,
  defaultValue,
  disabled,
  invalidMessage,
  helperText,
  validate = [],
  filter = false,
}: DateInputProps) {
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

  const checkDay: Validator = (value: unknown) => {
    const held = value ?? ""
    const isWrong =
      latest.current?.over === held
        ? readText(latest.current.text) === undefined
        : isNoIsoDay(held)
    return isWrong ? invalidMessage : undefined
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
    validate: [...(filter ? [] : [checkDay]), ...[validate].flat()],
  })

  const held: unknown = value ?? ""
  const shown = typed?.over === held ? typed : undefined
  const text = shown?.text ?? formatDay(String(held))
  const isWrong =
    shown === undefined
      ? isNoIsoDay(held)
      : shown.left && readText(shown.text) === undefined
  const error = formError?.message ?? (isWrong ? invalidMessage : undefined)
  const errorId = `${id}-message`
  // The id that the kit's InputHelperText gives its text.
  const describedBy = [
    helperText === undefined ? "" : `${id}-description`,
    error === undefined ? "" : errorId,
  ]
    .join(" ")
    .trim()

  // An unchanged value is not given again: a list's filter form would send the
  // same filters once more, which leads back to the first page. Only a shown
  // error of the form needs it, to be checked again.
  const give = (day: string) => {
    if (day !== held || formError !== undefined) {
      onChange(day)
    }
  }
  const type = (next: string) => {
    const day = readText(next)
    keep({ text: next, over: day ?? held, left: false })
    if (day !== undefined) {
      give(day)
    }
  }
  const leave = () => {
    const day = readText(text)
    keep(
      day === undefined
        ? { text: text.trim(), over: "", left: true }
        : undefined
    )
    // Not `give`: passing through the field must not clear a server's error.
    if ((day ?? "") !== held) {
      onChange(day ?? "")
    }
  }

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
      <div className="relative w-44">
        {/* Behind the field, so the calendar opens under it. Out of the tab
            order and hidden from a screen reader: the button opens it. */}
        <input
          ref={picker}
          type="date"
          aria-hidden="true"
          tabIndex={-1}
          className="pointer-events-none absolute inset-0 opacity-0"
          value={parseDay(text) ?? ""}
          onChange={(event) => {
            keep(undefined)
            give(event.target.value)
          }}
          disabled={isDisabled}
        />
        {/* Not in the kit's FormControl, which knows only the form's own
            errors and would mark a filter's wrong text as valid. */}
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
