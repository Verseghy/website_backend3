/**
 * `ClosedDocument`: while the form around a body editor is closed, its
 * document changes no more (`src/resources/SaveOnce.tsx`; editor.md §4.5).
 *
 * Why it exists: a form closes at the press of a save that leads to another
 * page, because whatever is typed after it goes away with the form. The form's
 * inputs only stop listening (`ClosableFields`), which keeps the keys, the
 * clipboard, the toolbar and a drop from the editor. But the editor also reads
 * its text back from the page: a letter that an input method composes cannot be
 * refused before it is written there, and the editor would take it into the
 * document. So the document refuses every change itself, whoever makes it, and
 * the editor puts the text back as it was.
 *
 * It does not make the editor read only (`setEditable`), which would take the
 * focus out of the text and close the toolbar's buttons, also for a save that
 * is refused a moment later. The cursor still moves, and text can be selected
 * and copied.
 *
 * Two changes are none that somebody makes in the closed form, and go in
 * through {@link changeEvenIfClosed}: a body that the editor loads, such as the
 * one that the save stored, and an image of the media library that was chosen
 * before the press and is inserted once it is measured. A refused save keeps
 * that image.
 */
import { Extension, type Editor } from "@tiptap/core"
import { Plugin } from "@tiptap/pm/state"

/** The extension's name. */
export const CLOSED_DOCUMENT_EXTENSION = "closedDocument"

/** What the extension keeps for its editor. */
export interface ClosedDocumentStorage {
  /** Whether the form around the editor is closed. */
  closed: boolean
  /** Whether {@link changeEvenIfClosed} is making a change. */
  passes: boolean
}

declare module "@tiptap/core" {
  interface Storage {
    // Not in an editor without the extension.
    closedDocument?: ClosedDocumentStorage
  }
}

/** The extension that keeps the document of a closed form as it is. */
export const ClosedDocument = Extension.create<object, ClosedDocumentStorage>({
  name: CLOSED_DOCUMENT_EXTENSION,

  // Called for each editor, which starts open.
  addStorage() {
    return { closed: false, passes: false }
  },

  addProseMirrorPlugins() {
    const { storage } = this
    return [
      new Plugin({
        filterTransaction: (tr) =>
          !tr.docChanged || !storage.closed || storage.passes,
      }),
    ]
  },
})

/**
 * Closes the document of an editor, or opens it again.
 *
 * @param editor - the editor; one without the extension stays open.
 * @param closed - whether the form around it is closed.
 */
export function setDocumentClosed(editor: Editor, closed: boolean): void {
  const storage = editor.storage[CLOSED_DOCUMENT_EXTENSION]
  if (storage !== undefined) {
    storage.closed = closed
  }
}

/**
 * Makes a change that a closed document takes too, with whatever the editor's
 * extensions add to it.
 *
 * @param editor - the editor, with or without the extension.
 * @param change - makes the change before it returns.
 * @returns what `change` returns.
 */
export function changeEvenIfClosed<T>(editor: Editor, change: () => T): T {
  const storage = editor.storage[CLOSED_DOCUMENT_EXTENSION]
  if (storage === undefined) {
    return change()
  }
  storage.passes = true
  try {
    return change()
  } finally {
    storage.passes = false
  }
}
