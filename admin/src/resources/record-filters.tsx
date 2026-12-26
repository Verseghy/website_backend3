/**
 * The filters of the lists that hold records of every type, the activity log
 * and the global trash: by the record's type and by its id. Together they name
 * one record, and the log links to both lists with them.
 */
import {
  FieldTitle,
  useGetResourceLabel,
  useInput,
  useResourceContext,
  useResourceDefinitions,
} from "ra-core"
import { useState } from "react"

import { FormField, FormLabel, SelectInput } from "@/components/admin"
import { Input } from "@/components/ui/input"
import { useT } from "@/i18n/keys"

/** Props of the two filters. */
export interface RecordFilterProps {
  /** The filter's name, as the server takes it. */
  readonly source: string
  /** Read by the kit's filter form, from the element. */
  readonly alwaysOn?: boolean
}

/**
 * A choice of the types that have records: the resources that name the field
 * which names a record (`recordRepresentation` in `src/App.tsx`). The others,
 * such as the roles or the trash itself, are no types of record.
 *
 * @param props - see {@link RecordFilterProps}.
 * @returns the select.
 */
export function RecordTypeFilter({ source }: RecordFilterProps) {
  const typeName = useGetResourceLabel()
  const choices = Object.values(useResourceDefinitions())
    .filter(({ recordRepresentation }) => recordRepresentation !== undefined)
    .map(({ name }) => ({ id: name, name: typeName(name, 1) }))
    .sort((a, b) => a.name.localeCompare(b.name, "hu"))
  return (
    <SelectInput
      source={source}
      choices={choices}
      translateChoice={false}
      helperText={false}
      className="min-w-40"
    />
  )
}

/**
 * The text of an id without what no id has: anything but digits, and zeros at
 * the start. So the server never refuses what is typed.
 *
 * @param text - the typed text.
 * @returns the id's digits, or `""`, which sets no filter.
 */
export function idDigits(text: string): string {
  return text.replace(/\D/g, "").replace(/^0+/, "")
}

/**
 * Whether digits are more than the largest id, 2^53 - 1, up to which the
 * server takes one. The ids of the media trash are random numbers below it,
 * most of them with its 16 digits, so a count of digits cannot tell.
 *
 * @param digits - what {@link idDigits} left of a text.
 * @returns `true` when no record can have the id.
 */
export function isAboveLargestId(digits: string): boolean {
  // Exact at the limit: every whole number above it reads as 2^53 or more.
  return Number(digits) > Number.MAX_SAFE_INTEGER
}

/**
 * The field of a record's id. Not the kit's `NumberInput`, which sends 0 once
 * it is emptied.
 *
 * A number that is too large stays in the field as it was typed or pasted,
 * with the largest id beside it, and counts as no filter: the server would
 * refuse the whole list for it. Cut short, it would name another record.
 *
 * @param props - see {@link RecordFilterProps}.
 * @returns the labelled field, and the error of a number that is too large.
 */
export function RecordIdFilter({ source }: RecordFilterProps) {
  const t = useT()
  const resource = useResourceContext()
  const { id, field } = useInput({ source, parse: idDigits })
  // Beside the form, whose filter it is not. Not an error of the form either:
  // ra-core's filter form applies no filter at all while it has one.
  const [refused, setRefused] = useState("")

  const held = String(field.value)
  if (held !== "" && refused !== "") {
    // Another id came in its place, from a link.
    setRefused("")
  }
  const text = held === "" ? refused : held
  // The address of a list can hold any number, too.
  const isTooLarge = isAboveLargestId(text)
  const errorId = `${id}-message`

  function type(typed: string) {
    const digits = idDigits(typed)
    const isRefused = isAboveLargestId(digits)
    setRefused(isRefused ? digits : "")
    const next = isRefused ? "" : digits
    // An unchanged filter is not given again: the list would go back to its
    // first page.
    if (next !== held) {
      field.onChange(next)
    }
  }

  return (
    <FormField id={id} name={field.name}>
      <FormLabel data-error={isTooLarge}>
        <FieldTitle source={source} resource={resource} />
      </FormLabel>
      <Input
        {...field}
        id={id}
        value={text}
        // Wide enough for the 16 digits of the largest id.
        className="w-44"
        inputMode="numeric"
        autoComplete="off"
        aria-invalid={isTooLarge}
        aria-describedby={isTooLarge ? errorId : undefined}
        onChange={(event) => {
          type(event.target.value)
        }}
      />
      {isTooLarge ? (
        <p id={errorId} className="text-sm text-destructive">
          {t("ra.validation.maxValue", { max: Number.MAX_SAFE_INTEGER })}
        </p>
      ) : null}
    </FormField>
  )
}
