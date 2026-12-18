/**
 * The site settings' phone numbers as text, for the history panel's
 * before/after table (`src/resources/history/HistoryPanel.tsx`), which would
 * otherwise write the JSON of each phone.
 */
import { parseSitePhone } from "./site-settings-handlers"

/**
 * Writes a revision's list of phones as one text per phone.
 *
 * @param value - the `phones` value of a revision, as the server sent it.
 * @returns for a list of phones, each phone's number, followed by its label
 *   in brackets when it has one (`56/514-953 (Titkárság)`), in the list's
 *   order; any other value unchanged, so that a value of a shape that this
 *   build does not know is shown as stored.
 */
export function phoneTexts(value: unknown): unknown {
  if (!Array.isArray(value)) {
    return value
  }
  const texts: string[] = []
  for (const item of value) {
    const phone = parseSitePhone(item)
    if (phone === undefined) {
      return value
    }
    const { number, label } = phone
    texts.push(label === null ? number : `${number} (${label})`)
  }
  return texts
}
