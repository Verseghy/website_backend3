/**
 * Which file of the media library a Diáktoll issue can take as its PDF
 * (parity NEW-04; ADR 0019 §5): a file whose name ends in `.pdf`, in the
 * folder `uploads/diaktoll` or one of its subfolders, as the server's
 * `domain::diaktoll` and `domain::library_refs` check it at the save.
 *
 * The picker shows every PDF of the folder it is in, and the editor may walk
 * up to `uploads`, so the issue form judges the picked file with
 * {@link diaktollPdfRefusal} and says at once why one cannot be used; the
 * server's check is the rule. Whether the file holds a PDF is the server's
 * to tell, because only it reads the content.
 */
import type { MessageKey } from "@/i18n/keys"
import { hasPdfName, isInLibraryFolder } from "@/resources/library-files"

/** The folder of the media library that holds the issues' PDFs. */
export const DIAKTOLL_FOLDER = "uploads/diaktoll"

/** Why a picked file cannot be an issue's PDF: a message of `hu.ts`. */
export interface PdfRefusal {
  /** The message's key, the server's error code for the same refusal. */
  readonly key: MessageKey
  /** The message's values. */
  readonly values?: Readonly<Record<string, string>>
}

/**
 * Judges a file of the media library as an issue's PDF.
 *
 * @param path - the file's path in the library, the picked entry's `id`.
 * @returns `undefined` for a PDF's name in {@link DIAKTOLL_FOLDER} or a
 *   subfolder; otherwise the refusal that the server would give: no PDF's
 *   name first (`field_invalid_library_pdf`), then a PDF outside the folder
 *   (`field_outside_library_folder`, with the folder).
 */
export function diaktollPdfRefusal(path: string): PdfRefusal | undefined {
  if (!hasPdfName(path)) {
    return { key: "errors.field_invalid_library_pdf" }
  }
  if (!isInLibraryFolder(path, DIAKTOLL_FOLDER)) {
    return {
      key: "errors.field_outside_library_folder",
      values: { folder: DIAKTOLL_FOLDER },
    }
  }
  return undefined
}
