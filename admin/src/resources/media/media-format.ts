/**
 * How the media library writes sizes (ADR 0021 §5) and folder links.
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
