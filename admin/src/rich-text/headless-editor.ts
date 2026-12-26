/**
 * editor.md's `J` (§6, §13.4): the site's editor without a page around it,
 * which loads a body with `loadDocument` and saves it with `toStoredHtml`,
 * the two functions that the admin's body editor uses (`use-site-editor.ts`).
 *
 * It is one module because two callers must mean the same by `J`: the unit
 * tests over the committed fixtures (`src/test/stored-html.ts`) and the check
 * over the site's own bodies (`scripts/editor-corpus/`). It runs in jsdom and
 * in a browser alike; the DOM's globals (`window`, `document`, ...) must exist
 * before this module is imported, because prosemirror-view looks at them as it
 * loads.
 */
import { Editor } from "@tiptap/core"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"

import { loadDocument } from "./load-document"
import { CONTENT_V1_POLICY } from "./policy"
import { toStoredHtml } from "./serialize/to-stored-html"
import { siteExtensions } from "./site-extensions"

/** A headless editor that loads and saves bodies. */
export interface HeadlessEditor {
  /** The editor, for a caller that edits the loaded document (a paste). */
  readonly editor: Editor
  /** Loads a body into the editor and returns its document. */
  load(html: string): ProseMirrorNode
  /** The stored HTML of a document. */
  save(doc: ProseMirrorNode): string
  /** `J(html)`: load, then save. */
  J(html: string): string
  /** Destroys the editor. */
  destroy(): void
}

/**
 * A headless editor with the site schema and the content-v1 policy.
 *
 * @param document - the DOM document that the editor's element and the saved
 *   nodes are made with, the one of the global `window`.
 * @returns the editor; call `destroy` when it is no longer needed.
 */
export function headlessEditor(document: Document): HeadlessEditor {
  const editor = new Editor({
    element: document.createElement("div"),
    extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
  })
  const save = (doc: ProseMirrorNode) =>
    toStoredHtml(doc, { policy: CONTENT_V1_POLICY, document })
  const load = (html: string) => {
    loadDocument(editor, html)
    return editor.state.doc
  }
  return {
    editor,
    load,
    save,
    J: (html) => save(load(html)),
    destroy: () => editor.destroy(),
  }
}
