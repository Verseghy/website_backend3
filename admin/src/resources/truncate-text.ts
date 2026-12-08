/**
 * The cut of a long list cell (parity SHR-05: "Long values are truncated in
 * the list and shown in full on the edit page").
 */

/** How many characters of a value a list cell shows. */
export const LIST_CELL_MAX_CHARACTERS = 40

/** What stands for the rest of a cut value. */
const ELLIPSIS = "…"

/**
 * Splits text into what a reader sees as characters. Cutting by UTF-16 unit
 * or code point could split an emoji, or leave a letter without its accent.
 */
const CHARACTERS = new Intl.Segmenter("hu", { granularity: "grapheme" })

/**
 * Cuts `text` to its first {@link LIST_CELL_MAX_CHARACTERS} characters.
 *
 * @param text - the whole value.
 * @returns `text` itself when it is short enough, otherwise its first 40
 *   characters and an ellipsis.
 */
export function truncateText(text: string): string {
  // A character is at least one UTF-16 unit, so most cells end here.
  if (text.length <= LIST_CELL_MAX_CHARACTERS) {
    return text
  }
  let count = 0
  for (const { index } of CHARACTERS.segment(text)) {
    if (count === LIST_CELL_MAX_CHARACTERS) {
      // `index` is where the 41st character starts.
      return `${text.slice(0, index)}${ELLIPSIS}`
    }
    count += 1
  }
  return text
}
