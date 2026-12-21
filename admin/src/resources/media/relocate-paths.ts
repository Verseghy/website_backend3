/**
 * The paths of a rename or a move in the media library (ADR 0015 §5,
 * "Rename, move"), as the dialogs need them before the request and the
 * screen after it.
 *
 * The server checks every rule (`domain::media_paths`): these helpers only
 * say what a dialog shows (the folder an entry is in, the extension a file
 * keeps) and which folder reads the screen leaves alone once the entry's old
 * path is gone. They split paths at `/` only, as the server's paths are
 * written: `uploads/docs/terv.pdf`.
 */

/**
 * The folder that holds an entry.
 *
 * @param path - the entry's path, such as `uploads/docs/terv.pdf`.
 * @returns its folder, `uploads/docs`; a path without a slash is its own.
 */
export function parentFolder(path: string): string {
  const slash = path.lastIndexOf("/")
  return slash === -1 ? path : path.slice(0, slash)
}

/**
 * Whether a path is a folder or lies below it, compared by whole segments:
 * `uploads/docs2` is not within `uploads/docs`.
 *
 * @param path - any path.
 * @param folder - a folder's path.
 * @returns `true` for the folder itself and every path below it.
 */
export function isWithin(path: string, folder: string): boolean {
  return path === folder || path.startsWith(`${folder}/`)
}

/**
 * A file name's extension with its dot, as the server compares it: what
 * follows the last dot (`extension_of` of `domain::media_paths`).
 *
 * @param name - a file's name.
 * @returns for example `.pdf`, or `undefined` for a name without a dot.
 */
export function extensionOf(name: string): string | undefined {
  const dot = name.lastIndexOf(".")
  return dot === -1 ? undefined : name.slice(dot)
}

/**
 * The folder that one of ra-core's reads of the media resource lists.
 *
 * ra-core keys a list read as `[resource, "getList", params]`, and the
 * folder is the `path` of its filter (`folderQuery` of `./folder-query.ts`).
 *
 * @param queryKey - a react-query key of the media resource.
 * @returns the folder's path, or `undefined` for a key of another form.
 */
export function listedFolder(queryKey: readonly unknown[]): string | undefined {
  const params: unknown = queryKey[2]
  if (typeof params !== "object" || params === null) {
    return undefined
  }
  const filter: unknown = (params as { filter?: unknown }).filter
  if (typeof filter !== "object" || filter === null) {
    return undefined
  }
  const path: unknown = (filter as { path?: unknown }).path
  return typeof path === "string" ? path : undefined
}

/**
 * Whether a read of the media resource lists a folder that a rename or a
 * move took away: the moved folder or one below it. Read again, it would
 * answer `404`, so the screen reads only the others again, and the tree
 * drops these nodes when their parent's list arrives.
 *
 * @param queryKey - a react-query key of the media resource.
 * @param oldPath - the moved entry's path before the move.
 * @returns `true` for a list of a folder that is gone.
 */
export function listsGoneFolder(
  queryKey: readonly unknown[],
  oldPath: string
): boolean {
  const folder = listedFolder(queryKey)
  return folder !== undefined && isWithin(folder, oldPath)
}
