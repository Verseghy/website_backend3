/**
 * The number of the revision that an editor loaded into an edit form,
 * „Visszaállítás erre a változatra” (ADR 0011 §4, "Revert"), as a value of
 * that form.
 *
 * Why a form value: what the form saves, keeps after a refused save and drops
 * after a stored one is then right for it too, and it reaches
 * `./write-handlers.ts` with the save. It has no input, and no `toRequest`
 * picks it.
 *
 * Why only the number: react-hook-form takes an object without an input apart,
 * and a newly read record can then leave it in the form without its empty
 * lists. What else the form's notice needs, it keeps itself
 * (`src/resources/history/LoadedRevision.tsx`).
 */

/** Its name in the form. No field has it: a field's name is `snake_case`. */
export const LOADED_REVISION = "@revert"

/**
 * The number of the revision that a form's values were loaded from, the
 * save's `revert_of`.
 *
 * @param values - the form's values, or the `data` of ra-core's save.
 * @returns the number, or `undefined` when no revision is loaded.
 */
export function loadedRevision(
  values: Readonly<Record<string, unknown>>
): number | undefined {
  return values[LOADED_REVISION] as number | undefined
}
