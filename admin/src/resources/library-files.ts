/**
 * The paths of the media library's files as a record stores them (ADR 0015
 * §5): `uploads/` and the file's folders and name, such as a Diáktoll issue's
 * `uploads/diaktoll/2021osz.pdf`, which the server keeps as sent and checks
 * (`domain::library_refs`).
 *
 * Why a module of its own: a form that names a file of the library shows it
 * from the admin's own host, `/storage/uploads/...`, which the admin's CSP
 * allows (ADR 0015 §3), and a loaded revision brings back a path without the
 * address that the server sends beside the stored one. The checks here are
 * the ones that the picker can make before a save, so that an editor learns
 * at once why a file cannot be used; the server's are the rule.
 */
import { UPLOADS } from "./media/media-handlers"

/** The root-relative prefix of every file the admin loads from the volume. */
const STORAGE_PREFIX = "/storage/"

/**
 * The segments of a path of the library, or `undefined` for a value that
 * names no file of it: `uploads` and at least a name, no segment empty, none
 * starting with `.` (the server's `media_paths::UploadsPath` refuses more).
 *
 * @param path - the stored path.
 * @returns the segments, `uploads` first.
 */
function librarySegments(path: string): readonly string[] | undefined {
  const segments = path.split("/")
  return segments.length < 2 ||
    segments[0] !== UPLOADS ||
    segments.some((segment) => segment === "" || segment.startsWith("."))
    ? undefined
    : segments
}

/**
 * The address of a file of the media library on the admin's own host.
 *
 * @param path - the file's path in the library, such as
 *   `uploads/diaktoll/2021 ősz.pdf`.
 * @returns `/storage/` and the path with each segment percent-encoded, or
 *   `undefined` for a value that is no path below `uploads/`. The server
 *   encodes a few more characters (`domain::storage_rules::SEGMENT`); the
 *   two addresses name the same file.
 */
export function libraryFileSrc(path: string): string | undefined {
  const segments = librarySegments(path)
  return segments === undefined
    ? undefined
    : `${STORAGE_PREFIX}${segments.map(encodeURIComponent).join("/")}`
}

/**
 * Tells whether a path of the library names a PDF by its name: one that ends
 * in `.pdf`, in any case, after at least one other character. The content is
 * the server's to judge, when the record is saved.
 *
 * @param path - the stored path.
 * @returns whether it is a path of the library with such a name.
 */
export function hasPdfName(path: string): boolean {
  const name = librarySegments(path)?.at(-1)
  return name !== undefined && /^.+\.pdf$/iu.test(name)
}

/**
 * Tells whether a path of the library names a file in a folder or in one of
 * its subfolders, compared segment by segment, as the server compares it:
 * `uploads/diaktoll2/a.pdf` is not in `uploads/diaktoll`.
 *
 * @param path - the stored path.
 * @param folder - the folder's path, such as `uploads/diaktoll`, without a
 *   trailing `/`.
 * @returns whether the path is the folder's segments and at least a name.
 */
export function isInLibraryFolder(path: string, folder: string): boolean {
  const segments = librarySegments(path)
  const expected = folder.split("/")
  return (
    segments !== undefined &&
    segments.length > expected.length &&
    expected.every((segment, index) => segments[index] === segment)
  )
}
