/**
 * Links to what one revision changed: the address of a record's edit page
 * with the revision's number, as in `/admin/labels/7?revision=3`. The history
 * panel then opens by itself with that revision beside the one before it
 * (ADR 0011 §8: the activity log links an entry to the revision diff).
 */
import type { RevisionPair } from "./compare-revisions"

/** The query parameter of the revision's number. */
const REVISION_PARAM = "revision"

/**
 * The query string of an edit page's address that opens a revision.
 *
 * @param revisionNo - the revision's number, from 2: the first one changed
 *   nothing.
 * @returns the query string, with its `?`.
 */
export function revisionSearch(revisionNo: number): string {
  return `?${new URLSearchParams({ [REVISION_PARAM]: String(revisionNo) }).toString()}`
}

/**
 * The revisions that an address asks to compare.
 *
 * @param search - the address's query.
 * @returns the revision and the one before it, or `undefined` when the
 *   address names none that has one before it.
 */
export function linkedPair(search: URLSearchParams): RevisionPair | undefined {
  const text = search.get(REVISION_PARAM) ?? ""
  const after = /^[1-9]\d{0,9}$/.test(text) ? Number(text) : 0
  return after > 1 ? { before: after - 1, after } : undefined
}
