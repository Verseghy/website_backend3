/**
 * The text cell of every resource list (parity SHR-05): a value longer than
 * 40 characters is cut there, and the edit page shows it in full.
 *
 * A list column takes it as its `field`:
 * `<DataTable.Col source="name" field={TruncatedTextField} />`. The whole
 * value of a cut cell is its tooltip, so it can be read without opening the
 * record. A cell whose text the screen writes from the record, such as a
 * label that `recordLabel` formats, renders `TruncatedText` with that text.
 */
import { useFieldValue } from "ra-core"

import { truncateText } from "./truncate-text"

/** Props of {@link TruncatedTextField}. */
export interface TruncatedTextFieldProps {
  /** The record's field, as `DataTable.Col` passes it. */
  readonly source: string
}

/** Props of {@link TruncatedText}. */
export interface TruncatedTextProps {
  /** The text, as the cell shows it when it is short enough. */
  readonly text: string
}

/**
 * Renders a text as escaped text, cut to 40 characters.
 *
 * @param props - see {@link TruncatedTextProps}.
 * @returns the text, with the whole of it as the tooltip when it was cut.
 */
export function TruncatedText({ text }: TruncatedTextProps) {
  const shown = truncateText(text)
  return <span title={shown === text ? undefined : text}>{shown}</span>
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
  return <TruncatedText text={String(value)} />
}
