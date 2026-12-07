/**
 * The text cell of every resource list (parity SHR-05): a value longer than
 * 40 characters is cut there, and the edit page shows it in full.
 *
 * A list column takes it as its `field`:
 * `<DataTable.Col source="name" field={TruncatedTextField} />`. The whole
 * value of a cut cell is its tooltip, so it can be read without opening the
 * record.
 */
import { useFieldValue } from "ra-core"

import { truncateText } from "./truncate-text"

/** Props of {@link TruncatedTextField}. */
export interface TruncatedTextFieldProps {
  /** The record's field, as `DataTable.Col` passes it. */
  readonly source: string
}

/**
 * Renders a field of the record in context as escaped text, cut to 40
 * characters.
 *
 * @param props - see {@link TruncatedTextFieldProps}.
 * @returns the text, or nothing for an empty (`null`) value.
 */
export function TruncatedTextField({ source }: TruncatedTextFieldProps) {
  const value: unknown = useFieldValue({ source })
  if (value === null || value === undefined) {
    return null
  }
  const text = String(value)
  const shown = truncateText(text)
  return <span title={shown === text ? undefined : text}>{shown}</span>
}
