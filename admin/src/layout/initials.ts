/**
 * The letters of the user menu's avatar: the account's initials, made in the
 * browser from the name alone. Nothing is requested for them, so the admin
 * sends no address to an avatar service and its CSP keeps
 * `img-src 'self' blob:` (ADR 0006 §7, ADR 0023 §6; the maintainer's answer
 * "Initials" of 2026-10-25, research: DECISIONS R9 (D11)).
 */

/** The first letter or digit of a word, with its accents. */
const FIRST_LETTER = /[\p{L}\p{N}]\p{M}*/u

/**
 * The initials of a person's name.
 *
 * @param name - the name as stored.
 * @returns the upper-case first letters of the first and the last word that
 *   has a letter or a digit; one letter for a name of one word, and an empty
 *   string for a name without any.
 */
export function initials(name: string): string {
  const letters = name
    .normalize("NFC")
    .split(/\s+/u)
    .flatMap((word) => FIRST_LETTER.exec(word)?.[0] ?? [])
  return [...letters.slice(0, 1), ...letters.slice(1).slice(-1)]
    .join("")
    .toLocaleUpperCase("hu")
}
