/**
 * How the media library writes sizes and numbers of files (ADR 0021 §5), and
 * folder links.
 */

/** The size units; each is 1,024 of the one before, as Windows counts. */
const UNITS = ["B", "kB", "MB", "GB", "TB"] as const

const SIZE = new Intl.NumberFormat("hu-HU", { maximumFractionDigits: 1 })

/**
 * A file size in the largest unit that keeps it at 1 or more.
 *
 * @param bytes - the size in bytes, 0 or more.
 * @returns for example „12,4 MB”.
 */
export function formatSize(bytes: number): string {
  let value = bytes
  let unit = 0
  // From 1023.95 on, one decimal would round up to „1024”.
  while (value >= 1023.95 && unit < UNITS.length - 1) {
    value /= 1024
    unit += 1
  }
  return `${SIZE.format(value)} ${UNITS[unit]}`
}

const COUNT = new Intl.NumberFormat("hu-HU")

/**
 * A number of files, with its thousands apart from 10,000 on. A phrase gets it
 * as a text of its own: `smart_count` would write the bare digits.
 *
 * @param count - the number, 0 or more.
 * @returns for example „12 345”, with a space that breaks no line, or „1234”.
 */
export function formatCount(count: number): string {
  return COUNT.format(count)
}

/**
 * The search part of a folder's address, to link to it from the media
 * library. A `/` needs no encoding in a query, so it stays readable:
 * `/admin/media?path=uploads/posts`.
 *
 * @param path - the folder's path.
 * @returns the search, with its `?`.
 */
export function folderSearch(path: string): string {
  return `?path=${encodeURIComponent(path).replaceAll("%2F", "/")}`
}
