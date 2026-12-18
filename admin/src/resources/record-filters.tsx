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

import { FormField, FormLabel, SelectInput } from "@/components/admin"
import { Input } from "@/components/ui/input"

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
 * The field of a record's id. Not the kit's `NumberInput`, which sends 0 once
 * it is emptied.
 *
 * @param props - see {@link RecordFilterProps}.
 * @returns the labelled field.
 */
export function RecordIdFilter({ source }: RecordFilterProps) {
  const resource = useResourceContext()
  const { id, field } = useInput({ source, parse: idDigits })
  return (
    <FormField id={id} name={field.name}>
      <FormLabel>
        <FieldTitle source={source} resource={resource} />
      </FormLabel>
      <Input
        {...field}
        id={id}
        className="w-32"
        inputMode="numeric"
        autoComplete="off"
        // Any 15 digits are below the largest id, 2^53 - 1.
        maxLength={15}
      />
    </FormField>
  )
}
