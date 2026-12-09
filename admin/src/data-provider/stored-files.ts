/**
 * The chosen files that the server stored already, and where (parity POS-F02,
 * POS-H13; ADR 0015 §6).
 *
 * Why it exists: a form holds each chosen `File` until its save succeeds. The
 * write handlers (`./write-handlers.ts`) upload every new file in a request
 * of its own before they send the record's other values, and each upload is a
 * save on the server: the record has the file at once, its history too. So a
 * save that is refused after an upload, or that stops on a lost connection,
 * leaves files in the form that the record already has. The handlers note
 * each stored file here. Their next save of the same record sends the noted
 * address instead of uploading the file again, and the image inputs
 * (`src/resources/ImageInput.tsx`, `src/resources/GalleryInput.tsx`) tell the
 * editor that the file is saved, which „Mégse” does not take back.
 *
 * Why one table for the whole admin, and not one for each set of handlers:
 * the inputs read it while they render, and they cannot reach the handlers.
 * Its keys are the `File` objects themselves, and each comes from one choice
 * in one input, so an entry is never about another form; it goes away with
 * its file (`WeakMap`). A test that saves the same `File` object twice for the
 * same record therefore uploads it once, also across test cases: each case
 * makes its own files.
 *
 * A sign-in on the sign-in page need not empty it (admin/CLAUDE.md, "One
 * sign-out"): only code that holds a `File` can read its entry, and the forms
 * that held the old account's files went with its pages.
 */

/** Where the server stored a chosen file. */
export interface StoredFile {
  /**
   * The path of the record's resource below the API's base, as the
   * resource's write handlers have it, `/posts` for example.
   */
  readonly path: string
  /** The id of the record that has the file. */
  readonly id: number
  /**
   * The file's address in the record, as the upload's answer gave it: the
   * value of the record's image member, or the last of its list of images.
   */
  readonly address: unknown
}

/** Every noted file, for as long as something holds the `File`. */
const stored = new WeakMap<File, StoredFile>()

/**
 * Notes that the server stored a file. A later note for the same file
 * replaces the earlier one.
 *
 * @param file - the chosen file, as the form holds it.
 * @param where - the record that has it, and its address there.
 * @throws {TypeError} when `id` is no positive whole number or `path` does
 *   not start with `/`: such an entry could never match a record.
 */
export function noteStoredFile(file: File, where: StoredFile): void {
  if (!Number.isSafeInteger(where.id) || where.id < 1) {
    throw new TypeError(
      `noteStoredFile expects the stored record's id as a positive whole number; got ${String(where.id)}.`
    )
  }
  if (!where.path.startsWith("/")) {
    throw new TypeError(
      `noteStoredFile expects the resource's path below the API's base, starting with "/"; got ${JSON.stringify(where.path)}.`
    )
  }
  stored.set(file, { ...where })
}

/**
 * Where the server stored a file, if a save noted it.
 *
 * @param file - the chosen file, as the form holds it.
 * @returns the last {@link StoredFile} noted for it, or `undefined`.
 */
export function storedFile(file: File): StoredFile | undefined {
  return stored.get(file)
}

/**
 * Whether the server stored a file for a record, for an input that shows the
 * file in that record's form.
 *
 * @param file - the chosen file, as the form holds it.
 * @param id - the id of the form's record, `undefined` on a create page,
 *   whose record does not exist yet.
 * @returns `true` when a save noted the file for a record with that id. The
 *   resource is not compared: an input has only its record, and a `File` is
 *   in one form only.
 */
export function isStoredFor(file: File, id: unknown): boolean {
  const where = stored.get(file)
  return where !== undefined && where.id === id
}
