/**
 * Whether a form holds a value that the editor typed, which decides the
 * version that its save is based on (ADR 0064): the record's newest reading
 * while nothing was typed, and the reading that the form showed at the first
 * keystroke once something was.
 *
 * Why not react-hook-form's `isDirty`: the forms keep what was typed when the
 * record is read again (`resetOptions: { keepDirtyValues: true }`), and
 * react-hook-form 7's reset with those options keeps the typed values and
 * their `dirtyFields` but sets `isDirty` to `false`. Read after a new reading,
 * `isDirty` would say that nothing was typed, and the next save would be based
 * on a version whose values the form does not show. `dirtyFields` is what the
 * reset keeps, so the answer is read from it.
 */

/**
 * Tells whether react-hook-form's `dirtyFields` mark any field as typed.
 *
 * @param dirtyFields - the form state's `dirtyFields`: `true` for a typed
 *   field, and an object or an array of the same for a field with parts, such
 *   as a list of ids. Anything else counts as nothing typed.
 * @returns whether any field, at any depth, is marked `true`.
 */
export function hasTypedValue(dirtyFields: unknown): boolean {
  if (dirtyFields === true) {
    return true
  }
  if (Array.isArray(dirtyFields)) {
    return dirtyFields.some(hasTypedValue)
  }
  if (typeof dirtyFields === "object" && dirtyFields !== null) {
    return Object.values(dirtyFields).some(hasTypedValue)
  }
  return false
}
