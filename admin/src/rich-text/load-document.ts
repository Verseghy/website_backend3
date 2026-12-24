/**
 * Loading a stored body into the editor (editor.md §4.5 "Loading", §6 `J`).
 *
 * `loadDocument` is the one way a body enters an editor. It is TipTap's
 * `setContent` with the default whitespace handling: the kit's
 * `preserveWhitespace: "full"` turns legacy source indentation into empty
 * paragraphs (post 532: 12 to 24 `<p>`, ADR 0013). The transaction also
 * carries three flags:
 *
 * - `preventAutolink`, so the Link mark's autolink, which runs on every
 *   document change, does not turn a URL at the end of a body's first
 *   paragraph into a link: autolink is for typing only (ADR 0013 §2);
 * - `addToHistory: false`, so the first undo after loading does not empty
 *   the editor;
 * - `preventClearDocument`, which TipTap 3.32's core keymap reads: when a
 *   change leaves a document without text while the old selection covered
 *   the whole old document, its `clearDocument` plugin turns the first
 *   block into a plain paragraph, as for deleting everything. A load is no
 *   deletion, and the selection of a document that is one horizontal rule
 *   covers it whole, so without the flag a body such as `<h3></h3>` loaded
 *   after one came back as `<p></p>`, and a body would not load the same
 *   whatever the editor showed before (editor.md §6, P-fix).
 *
 * Two more things belong to a load, for the person who then types:
 *
 * - **A cursor, never a selection.** ProseMirror puts the selection at the
 *   end of the new document, and where that is an image, an embed or a rule
 *   it selects the whole node: the toolbar's text buttons are closed until a
 *   click, and the first key replaces the image. A selection of everything
 *   stays one, so that a key would replace the whole new body, and a gap
 *   cursor stays one where it can, beside an image and with the text buttons
 *   closed. So anything but a text cursor becomes a cursor at the end of the
 *   last text, or, in a body without any text, the gap cursor after its last
 *   node.
 * - **An undo history of its own.** ProseMirror's history maps the steps of
 *   the old document into the new one, and those at its ends survive: an undo
 *   after a load could put a picture back that the loaded body does not have,
 *   such as one that the server took out of a saved body (the drift canary,
 *   editor.md §7.7). An undo therefore never reaches behind a load.
 */
import type { Editor } from "@tiptap/core"
import { GapCursor } from "@tiptap/pm/gapcursor"
import { redoDepth, undoDepth } from "@tiptap/pm/history"
import { Selection, TextSelection, type Transaction } from "@tiptap/pm/state"

/** The name of prosemirror-history's plugin key, which TipTap finds it by. */
const HISTORY_PLUGIN = "history"

/**
 * Drops the editor's undo and redo steps, by taking the history plugin out
 * and putting it back at its place: a plugin starts afresh when it joins a
 * state, and prosemirror-history has no other way to forget. The state of the
 * other plugins stays. Does nothing while there is no step.
 *
 * @param editor - a live editor.
 */
function forgetUndoSteps(editor: Editor): void {
  if (undoDepth(editor.state) === 0 && redoDepth(editor.state) === 0) {
    return
  }
  const plugins = [...editor.state.plugins]
  const without = editor.unregisterPlugin(HISTORY_PLUGIN)
  const history = plugins.find(
    (plugin) => without?.plugins.includes(plugin) === false
  )
  if (history !== undefined) {
    editor.registerPlugin(history, () => plugins)
  }
}

/**
 * Turns whatever is selected into a cursor (see the module documentation); a
 * cursor in a text stays where it is.
 *
 * @param tr - the transaction that has just replaced the document.
 */
function placeCursor(tr: Transaction): void {
  if (tr.selection instanceof TextSelection && tr.selection.empty) {
    return
  }
  const end = tr.doc.resolve(tr.doc.content.size)
  // `true`: text only, never another image further up.
  tr.setSelection(Selection.findFrom(end, -1, true) ?? new GapCursor(end))
}

/**
 * Replaces the editor's document with a stored body, with a cursor in it and
 * without the undo steps of the document before.
 *
 * @param editor - the editor, built with `siteExtensions` and not destroyed.
 * @param html - the body, content-v1 HTML as `serve_content` returns it; `""`
 *   gives an empty paragraph.
 * @throws {TypeError} when `html` is not a string or the editor is destroyed.
 */
export function loadDocument(editor: Editor, html: string): void {
  if (typeof html !== "string") {
    throw new TypeError(
      `loadDocument: html must be the stored body as a string, not ${typeof html}.`
    )
  }
  if (editor.isDestroyed) {
    throw new TypeError(
      "loadDocument: the editor is destroyed; load into a live editor."
    )
  }
  // Before the load, whose transaction then tells the toolbar.
  forgetUndoSteps(editor)
  editor
    .chain()
    .setMeta("preventAutolink", true)
    .setMeta("addToHistory", false)
    .setMeta("preventClearDocument", true)
    .setContent(html)
    .command(({ tr }) => {
      placeCursor(tr)
      return true
    })
    .run()
}
