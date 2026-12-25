/**
 * The rows of a list input, such as the phones of the site settings: the kit's
 * `SimpleFormIterator` in rows that stay the same while a save is answered.
 *
 * Why it exists: the kit keys a row by the id that react-hook-form gives it,
 * and react-hook-form gives every row a new one whenever the list is set as a
 * whole. The answer to a save that stays on the page does that, twice:
 * `showSavedValues` (`saved-values.ts`) fills the form with the stored record,
 * and ra-core fills it once more for the changed one. So React threw every row
 * away and built it anew, and the editor who went on typing in a phone's number
 * lost the focus, the selection and the cursor, with the text kept.
 *
 * {@link ListRows} gives the kit the same list with keys that stay
 * ({@link keepRows}):
 *
 * - A row that was added, moved or taken out changes nothing for the others.
 *   react-hook-form keeps their ids then, and a key follows its row. The row's
 *   place alone would be the wrong key: with the second of three rows taken
 *   out, the inputs of the second would show the third one's text, and the
 *   cursor in the third would be gone.
 * - A list that was set as a whole has only new ids, and nothing that says
 *   which row was which. There the place is all there is to go by, and it is
 *   right for the answer to a save: the form's list is the one on the screen,
 *   with the rows that were added, moved or taken out meanwhile, or the list
 *   that was sent, as the server stored it.
 *
 * The inputs take their text from the form, never from their row, so a list
 * that is set to other rows, as by „Visszaállítás erre a változatra” of the
 * history, shows those.
 *
 * `resource-forms-usage.test.ts` fails on a screen under `src/resources/` that
 * imports the kit's `SimpleFormIterator`.
 */
import { ArrayInputContext, useArrayInput } from "ra-core"
import { useState } from "react"

import {
  SimpleFormIterator,
  type SimpleFormIteratorProps,
} from "@/components/admin"

import { keepRows, type KeptRow } from "./kept-rows"

/** The rows before the first render: none. */
const NO_ROWS: readonly KeptRow[] = []

/**
 * The list of the surrounding `ArrayInput`, with keys that stay.
 *
 * @returns what `useArrayInput` returns, where the `id` of a row is its key
 *   ({@link keepRows}). react-hook-form takes no id back: its methods name a
 *   row by its place.
 */
function useKeptRows(): ReturnType<typeof useArrayInput> {
  const list = useArrayInput()
  // The rows of the last render, set while rendering, as React's "storing
  // information from previous renders" does: an effect would come after the
  // rows were built anew.
  const [before, setBefore] = useState(NO_ROWS)
  const rows = keepRows(
    before,
    list.fields.map(({ id }) => id)
  )
  if (rows !== before) {
    setBefore(rows)
  }
  return {
    ...list,
    fields: list.fields.map((field, index) => ({
      ...field,
      id: rows[index]?.key ?? field.id,
    })),
  }
}

/**
 * Renders the rows of the surrounding `ArrayInput` with their buttons.
 *
 * @param props - the kit's `SimpleFormIterator`'s, with the inputs of one row
 *   as its `children`.
 * @returns the rows.
 */
export function ListRows(props: SimpleFormIteratorProps) {
  const list = useKeptRows()
  return (
    <ArrayInputContext.Provider value={list}>
      <SimpleFormIterator {...props} />
    </ArrayInputContext.Provider>
  )
}
