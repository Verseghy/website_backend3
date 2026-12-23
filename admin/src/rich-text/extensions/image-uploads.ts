/**
 * `ImageUploads`, the file drops and the image uploads of the site schema
 * (editor.md §4.3 rows 12 and 13, §5.4; ADR 0013 §4).
 *
 * A file dropped from disk is an upload like one chosen with the image
 * button (research: DECISIONS 15f). The browser's own reaction to a dropped
 * file is to leave the page for it, with whatever was not saved, so a drop
 * that carries files is always consumed. §5.4 classifies a drop in this
 * order:
 *
 * 1. a drag that started in this editor is never an upload: ProseMirror
 *    moves the content, or `OfficePaste` when it holds text and media;
 * 2. a drop with `text/html` takes the paste filter's path (`OfficePaste`).
 *    An image dragged from a web page usually carries its HTML and a file,
 *    so it is refused like any outside picture;
 * 3. the files of any other drop go to the image button's upload path, with
 *    the place for their images: the drop position, or after the top-level
 *    block around it when that position is in a cell, list item, quote or
 *    heading.
 *
 * It listens to the DOM event, not to ProseMirror's `handleDrop`, which
 * prosemirror-view does not call for a drop it finds no position for
 * (prosemirror-view@1.42.7:src/input.ts, `handleDrop`): such a drop would
 * reach the browser.
 *
 * A browser sends a `drop` only where the drag's `dragover` was cancelled,
 * and otherwise opens the file itself. ProseMirror cancels it in an editor
 * that can be edited only, so this extension does in a read-only one, and
 * refuses the files there.
 *
 * **The upload path** is the option `uploadFiles`, which
 * `createUploadFiles` of `pending-images.ts` makes for the image button and
 * the drops of one editor. An editor that passes none refuses a dropped file
 * with `editor.image.upload_failed`. Nothing from a paste ever gets here.
 *
 * The extension keeps the editor's uploads in its storage and looks after
 * their nodes (`pending-images.ts`): it writes how an upload ended into a node
 * that an undo or a redo brought back, ends an upload whose node is gone, or
 * whose editor is, and follows the places where an insertion cut a paragraph.
 */
import { Extension } from "@tiptap/core"
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import { Plugin } from "@tiptap/pm/state"
import type { EditorView } from "@tiptap/pm/view"

import type { EditorNotice, NotifyEditor } from "./editor-notice"
import { isMediaPlace } from "./embed-frame"
import { afterTopLevelBlock } from "./media-after-block"
import {
  cancelUploads,
  IMAGE_UPLOADS_KEY,
  mapImageCuts,
  settlePendingImages,
  type ImageUploadMap,
  type ImageUploadsState,
  type UploadFiles,
} from "./pending-images"

/** The extension's name. */
export const IMAGE_UPLOADS_EXTENSION = "imageUploads"

/** The notice of a dropped file that cannot be uploaded. */
export const UPLOAD_FAILED: EditorNotice = "editor.image.upload_failed"

/** What the extension keeps for its editor. */
export interface ImageUploadsStorage {
  /** The editor's uploads, running and ended. */
  readonly uploads: ImageUploadMap
}

declare module "@tiptap/core" {
  interface Storage {
    imageUploads: ImageUploadsStorage
  }
}

/** What {@link createImageUploads} is built from. */
export interface ImageUploadsOptions {
  /** Shows a notice of the editor to the staff member. */
  readonly notify: NotifyEditor
  /** The upload path. Default: every file is refused with a notice. */
  readonly uploadFiles?: UploadFiles
}

/**
 * Where the images of dropped files go (editor.md §5.4).
 *
 * @param doc - the document.
 * @param pos - the drop's position, or `null` when the editor has none for
 *   it.
 * @returns `pos`, or the position after the top-level block around it when
 *   media cannot go there, or the document's end.
 */
export function fileDropPosition(
  doc: ProseMirrorNode,
  pos: number | null
): number {
  if (pos === null) {
    return doc.content.size
  }
  const $pos = doc.resolve(pos)
  return isMediaPlace($pos) ? pos : afterTopLevelBlock($pos)
}

/**
 * The file-drop extension.
 *
 * @param options - the notice callback and the upload path
 *   ({@link ImageUploadsOptions}).
 * @returns the extension.
 * @throws {TypeError} when the notice callback is missing, or the upload
 *   path is not a function.
 */
export function createImageUploads(options: ImageUploadsOptions) {
  if (typeof options?.notify !== "function") {
    throw new TypeError(
      "createImageUploads: options.notify is required; siteExtensions passes it."
    )
  }
  const {
    notify,
    uploadFiles = () => {
      notify(UPLOAD_FAILED)
    },
  } = options
  if (typeof uploadFiles !== "function") {
    throw new TypeError(
      "createImageUploads: options.uploadFiles must be a function that takes the dropped files, or left out."
    )
  }

  const drop = (view: EditorView, event: DragEvent): boolean => {
    const transfer = event.dataTransfer
    if (
      view.dragging !== null ||
      transfer === null ||
      transfer.files.length === 0
    ) {
      return false
    }
    const place = view.posAtCoords({ left: event.clientX, top: event.clientY })
    const hasHtml = transfer.getData("text/html") !== ""
    if (hasHtml && place !== null && view.editable) {
      return false
    }
    event.preventDefault()
    if (!hasHtml && view.editable) {
      const pos = fileDropPosition(view.state.doc, place?.pos ?? null)
      uploadFiles({
        view,
        // A copy: the browser empties the transfer when the event ends.
        files: [...transfer.files],
        pos,
        below: place !== null && place.pos !== pos,
      })
    }
    return true
  }

  /** Keeps the browser from opening a file dragged over a read-only editor. */
  const refuseWhenReadOnly = (view: EditorView, event: DragEvent): boolean => {
    const transfer = event.dataTransfer
    if (view.editable || !transfer?.types.includes("Files")) {
      return false
    }
    event.preventDefault()
    // The pointer shows that nothing can be dropped here.
    transfer.dropEffect = "none"
    return true
  }

  return Extension.create<object, ImageUploadsStorage>({
    name: IMAGE_UPLOADS_EXTENSION,

    // Called for each editor, so two editors never share their uploads.
    addStorage() {
      return { uploads: new Map() }
    },

    onDestroy() {
      cancelUploads(this.storage.uploads)
    },

    addProseMirrorPlugins() {
      const { uploads } = this.storage
      return [
        new Plugin<ImageUploadsState>({
          key: IMAGE_UPLOADS_KEY,
          state: {
            init: () => ({ uploads, cuts: new Map() }),
            apply: (tr, { cuts }) => ({
              uploads,
              cuts: mapImageCuts(cuts, tr),
            }),
          },
          appendTransaction: (_transactions, _before, state) =>
            settlePendingImages(state, uploads),
          view: () => ({
            update: ({ state }, before) => {
              if (state.doc !== before.doc) {
                cancelUploads(uploads, state.doc)
              }
            },
          }),
          props: {
            handleDOMEvents: {
              dragenter: refuseWhenReadOnly,
              dragover: refuseWhenReadOnly,
              drop,
            },
          },
        }),
      ]
    },
  })
}
