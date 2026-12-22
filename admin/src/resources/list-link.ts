/**
 * Links to a list with filters already set: ra-core reads them from the
 * address.
 */

/**
 * The query string of a list's address that sets its filters.
 *
 * It also names them as filters that the filter button added
 * (`displayedFilters`). Without that, the field of a filter that is not
 * `alwaysOn` is there only while it has a value, so it would vanish half a
 * second after it is emptied to type another one.
 *
 * @param filter - the filters, by the names that the list's server takes.
 * @returns the query string, with its `?`.
 */
export function filterSearch(
  filter: Readonly<Record<string, string | number | boolean>>
): string {
  const displayed = Object.keys(filter).map((name) => [name, true] as const)
  const params = new URLSearchParams({
    filter: JSON.stringify(filter),
    displayedFilters: JSON.stringify(Object.fromEntries(displayed)),
  })
  return `?${params.toString()}`
}
