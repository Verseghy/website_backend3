/**
 * The images whose files are on their way to the server (editor.md §4.3 row
 * 13, §5.4; ADR 0013 §4): the upload path of the image button and of files
 * dropped from disk, and what happens to their nodes meanwhile.
 *
 * A file becomes a `SiteImage` without an address at once, so the staff
 * member sees where it will be, and gets its address and size when the server
 * has stored it. Until then, and after a failure, the node is a placeholder
 * of the editor: `toStoredHtml` leaves out every image without an address, so
 * a running, failed or cancelled upload is never in the form or in the
 * database, and the editor input holds back a save while one is running
 * (`noPendingUploads`).
 *
 * **The uploads are kept apart from the document**, under each node's
 * `localKey`, in the storage of the `ImageUploads` extension
 * ({@link ImageUploadMap}). The document cannot hold how an upload ended: the
 * change that writes it is no edit of the staff member, so it is not in the
 * undo history, and an undo or a redo can bring back the node as it was
 * before. {@link settlePendingImages} then writes the end into it again.
 *
 * **An upload ends with its node.** Whatever takes the node out of the
 * document (the placeholder's own button, a deletion, an undo, another body
 * loaded over it) ends the request, and so does the end of the editor.
 * Nothing asks the server to delete a file that it had stored by then
 * (ADR 0015 §5: the file is in the media library, whose users delete it).
 *
 * **A placeholder may cut a paragraph in two**, and the staff member may write
 * on, or move it, before it is taken away. So the two sides of the cut are
 * positions that follow every change ({@link ImageCut}), in the state of the
 * extension's plugin, and its removal joins only what it had cut.
 *
 * The files go one after another: the server optimises one image at a time
 * (ADR 0015 §7), so sending them together would only keep more of them open.
 */
import type { Node as ProseMirrorNode } from "@tiptap/pm/model"
import type { EditorState, Transaction } from "@tiptap/pm/state"
import { PluginKey } from "@tiptap/pm/state"
import { canJoin } from "@tiptap/pm/transform"
import type { EditorView } from "@tiptap/pm/view"

import { keyMessage, type UiMessage } from "@/api/error-envelope"

import type { SiteImageAttributes } from "../image-attributes"
import { naturalSizeAttributes, SITE_IMAGE_NODE } from "../image-attributes"
import { isImageFile } from "../image-file"
import { imageSrc } from "../media-src"
import type { RichTextPolicy } from "../policy"
import type { NotifyEditor } from "./editor-notice"

/** An image that the server stored. */
export interface UploadedImage {
  /** The address that the body names, as the server answered it. */
  readonly src: string
  /** The width in px at which a browser shows the file by itself. */
  readonly width: number
  /** The height in px at which a browser shows the file by itself. */
  readonly height: number
}

/**
 * Sends one image file to the server.
 *
 * @param file - the file, whose name and declared type fit an image.
 * @param signal - fires when the upload is cancelled.
 * @returns the stored image; rejects with an {@link ImageUploadError} whose
 *   message the placeholder shows. Any other rejection is shown as
 *   `editor.image.upload_failed`.
 */
export type UploadImage = (
  file: File,
  signal: AbortSignal
) => Promise<UploadedImage>

/** Why an image was not stored, in the words that the staff member reads. */
export class ImageUploadError extends Error {
  /** The message for the placeholder. */
  readonly reason: UiMessage

  /**
   * @param reason - the message for the placeholder, such as the server's
   *   refusal.
   * @param options - the `cause`, for the console.
   */
  constructor(reason: UiMessage, options?: ErrorOptions) {
    super(reason.kind === "key" ? reason.key : reason.text, options)
    this.name = "ImageUploadError"
    this.reason = reason
  }
}

/** How an upload ended. */
export type UploadEnd =
  | { readonly kind: "stored"; readonly image: UploadedImage }
  | { readonly kind: "failed"; readonly message: UiMessage }

/** One upload of an editor. */
export interface ImageUpload {
  /** The file's name, which the placeholder shows. */
  readonly name: string
  /** Ends the request. */
  readonly controller: AbortController
  /** How it ended; `undefined` while the file waits or is sent. */
  end?: UploadEnd
}

/** The uploads of one editor, by the `localKey` of their nodes. */
export type ImageUploadMap = Map<string, ImageUpload>

/** Where the insertion of placeholders cut a paragraph in two. */
export interface ImageCut {
  /** The end of the text before the cut, inside its paragraph. */
  readonly before: number
  /** The start of the text after the cut, inside its paragraph. */
  readonly after: number
}

/** The state of the plugin of `ImageUploads`. */
export interface ImageUploadsState {
  /** The editor's uploads, the same object for the editor's whole life. */
  readonly uploads: ImageUploadMap
  /**
   * The cuts that the insertions made, by the `localKey` of their nodes, at
   * their places in this state's document; an insertion beside a paragraph has
   * none. Unlike the uploads it is never changed in place: ProseMirror also
   * applies transactions that no editor then shows.
   */
  readonly cuts: ReadonlyMap<string, ImageCut>
}

/** What the insertion of placeholders tells the plugin with its transaction. */
interface InsertedPlaceholders {
  /** The nodes' `localKey`s. */
  readonly keys: readonly string[]
  /** The cut, in the document after the insertion. */
  readonly cut: ImageCut
}

/** Files for the image button's upload path. */
export interface FileUpload {
  /** The editor that shows the images. */
  readonly view: EditorView
  /** The files, of any type: the upload path checks them. */
  readonly files: readonly File[]
  /** Where their images go, a place for media (`isMediaPlace`). */
  readonly pos: number
  /**
   * Whether `pos` is after the block that the files were dropped into,
   * because media cannot go into that block.
   */
  readonly below: boolean
}

/**
 * The image button's upload path.
 *
 * @param upload - the files and where their images go.
 */
export type UploadFiles = (upload: FileUpload) => void

/** What {@link createUploadFiles} is built from. */
export interface UploadFilesOptions {
  /** The content-v1 policy, whose image rule the files must fit. */
  readonly policy: RichTextPolicy
  /** Shows a notice of the editor to the staff member. */
  readonly notify: NotifyEditor
  /** Sends one file. */
  readonly uploadImage: UploadImage
}

/** The plugin of `ImageUploads`, with its {@link ImageUploadsState}. */
export const IMAGE_UPLOADS_KEY = new PluginKey<ImageUploadsState>(
  "imageUploads"
)

/** The number in the last `localKey` made in this page. */
let lastKey = 0

/**
 * The uploads of the editor that a state belongs to.
 *
 * @param state - the editor's state.
 * @returns the map, or an empty one for a schema without `ImageUploads`.
 */
export function imageUploadsOf(state: EditorState): ImageUploadMap {
  return IMAGE_UPLOADS_KEY.getState(state)?.uploads ?? new Map()
}

/**
 * The cuts after a transaction.
 *
 * Each side stays with the text that it ended or began: a paragraph that is
 * written at the cut comes between the side and the placeholder.
 *
 * @param cuts - the cuts before it.
 * @param tr - the transaction.
 * @returns the cuts at their new places, with the one that the transaction
 *   itself made.
 */
export function mapImageCuts(
  cuts: ImageUploadsState["cuts"],
  tr: Transaction
): ImageUploadsState["cuts"] {
  const inserted = tr.getMeta(IMAGE_UPLOADS_KEY) as
    InsertedPlaceholders | undefined
  if (inserted === undefined && (cuts.size === 0 || !tr.docChanged)) {
    return cuts
  }
  const mapped = new Map<string, ImageCut>()
  for (const [key, { before, after }] of cuts) {
    mapped.set(key, {
      before: tr.mapping.map(before, -1),
      after: tr.mapping.map(after, 1),
    })
  }
  for (const key of inserted?.keys ?? []) {
    mapped.set(key, inserted!.cut)
  }
  return mapped
}

/**
 * How many uploads of an editor are waiting or being sent. Each has its node
 * in the document, since an upload ends with its node.
 *
 * @param state - the editor's state.
 * @returns the number.
 */
export function pendingUploadCount(state: EditorState): number {
  return [...imageUploadsOf(state).values()].filter(
    ({ end }) => end === undefined
  ).length
}

/** The image nodes with a `localKey`; media are at the top level only. */
function keyedImages(
  doc: ProseMirrorNode
): { pos: number; key: string; attributes: SiteImageAttributes }[] {
  const found: ReturnType<typeof keyedImages> = []
  doc.forEach((node, pos) => {
    const attributes = node.attrs as SiteImageAttributes
    if (node.type.name === SITE_IMAGE_NODE && attributes.localKey !== null) {
      found.push({ pos, key: attributes.localKey, attributes })
    }
  })
  return found
}

/**
 * Writes the ends of the uploads into the nodes that do not show them yet:
 * the address and the size of a stored image, or the failure. The alternative
 * text and a width chosen meanwhile stay.
 *
 * It sets attributes instead of replacing the nodes, so that a selected
 * placeholder stays selected, and stays out of the undo history.
 *
 * @param state - the editor's state.
 * @param uploads - its uploads.
 * @returns the transaction, or `null` when every node shows how its upload
 *   stands.
 */
export function settlePendingImages(
  state: EditorState,
  uploads: ImageUploadMap
): Transaction | null {
  const tr = state.tr.setMeta("addToHistory", false)
  for (const { pos, key, attributes } of keyedImages(state.doc)) {
    const end = uploads.get(key)?.end
    if (end === undefined || attributes.uploadState !== "pending") {
      continue
    }
    if (end.kind === "failed") {
      tr.setNodeAttribute(pos, "uploadState", "failed")
      continue
    }
    const { displayWidth, ratio } = naturalSizeAttributes(end.image)
    const settled: Partial<SiteImageAttributes> = {
      src: end.image.src,
      displayWidth: attributes.displayWidth ?? displayWidth,
      ratio,
      uploadState: null,
      localKey: null,
    }
    for (const [name, value] of Object.entries(settled)) {
      tr.setNodeAttribute(pos, name, value)
    }
  }
  return tr.docChanged ? tr : null
}

/** Ends an upload that is not over. */
function cancel(upload: ImageUpload): void {
  upload.end ??= {
    kind: "failed",
    message: keyMessage("editor.image.upload_cancelled"),
  }
  upload.controller.abort()
}

/**
 * Ends the uploads that have no node in the document any more.
 *
 * @param doc - the document; left out, every upload ends.
 * @param uploads - the editor's uploads.
 */
export function cancelUploads(
  uploads: ImageUploadMap,
  doc?: ProseMirrorNode
): void {
  const kept = new Set(
    doc === undefined ? [] : keyedImages(doc).map(({ key }) => key)
  )
  for (const [key, upload] of uploads) {
    if (upload.end === undefined && !kept.has(key)) {
      cancel(upload)
    }
  }
}

/** Whether `pos` to `end` is all that stands between the sides of a cut. */
function fillsCut(
  doc: ProseMirrorNode,
  { before, after }: ImageCut,
  pos: number,
  end: number
): boolean {
  const $before = doc.resolve(before)
  const $after = doc.resolve(after)
  // Depth 1: a side whose paragraph is gone has no block of its own (0), and
  // one that was put into a list or a quote is deeper.
  return (
    $before.depth === 1 &&
    $before.after() === pos &&
    $after.depth === 1 &&
    $after.before() === end
  )
}

/**
 * Takes a placeholder out of the document, which ends its upload. When it
 * still stands between the two halves of the paragraph that its insertion had
 * cut, and nothing else does, they are one paragraph again, so that a
 * cancelled or failed upload leaves the text as it was. What was written
 * between them meanwhile stays a paragraph of its own, and so do the
 * paragraphs around a placeholder that was moved.
 *
 * It is no undo step: an undo would only bring back a placeholder whose upload
 * is over. The steps before it stay in the history, the insertion too, whose
 * undo then has no placeholder left to take out.
 *
 * @param view - the editor.
 * @param pos - the placeholder's position.
 */
export function removePendingImage(view: EditorView, pos: number): void {
  const { state } = view
  const node = state.doc.nodeAt(pos)
  if (node?.type.name !== SITE_IMAGE_NODE) {
    return
  }
  const { localKey } = node.attrs as SiteImageAttributes
  const end = pos + node.nodeSize
  const cut = IMAGE_UPLOADS_KEY.getState(state)?.cuts.get(localKey ?? "")
  const tr = state.tr.delete(pos, end).setMeta("addToHistory", false)
  const { nodeBefore, nodeAfter } = tr.doc.resolve(pos)
  if (
    cut !== undefined &&
    fillsCut(state.doc, cut, pos, end) &&
    nodeBefore?.type.name === "paragraph" &&
    nodeAfter?.hasMarkup(nodeBefore.type, nodeBefore.attrs) === true &&
    canJoin(tr.doc, pos)
  ) {
    tr.join(pos)
  }
  view.dispatch(tr)
}

/**
 * Puts the placeholders into the document, in order, in one undo step, and
 * tells the plugin where they cut a paragraph in two.
 */
function insertPlaceholders(
  state: EditorState,
  pos: number,
  keys: readonly string[]
): Transaction {
  const placeholder = (localKey: string) =>
    state.schema.nodes[SITE_IMAGE_NODE].create({
      src: null,
      alt: null,
      displayWidth: null,
      ratio: null,
      uploadState: "pending",
      localKey,
    } satisfies SiteImageAttributes)
  const [first, ...others] = keys
  // Beside a paragraph when the place is at its start or end, in place of an
  // empty one, and between the two halves otherwise.
  const tr = state.tr.replaceRangeWith(pos, pos, placeholder(first))
  const at = keyedImages(tr.doc).find(({ key }) => key === first)?.pos
  if (at === undefined) {
    return tr
  }
  // One block became three.
  const cuts = tr.doc.childCount > state.doc.childCount + 1
  if (others.length > 0) {
    tr.insert(at + 1, others.map(placeholder))
  }
  if (cuts) {
    // An image is one position wide, and a paragraph's content begins and ends
    // one position inside it.
    const cut: ImageCut = { before: at - 1, after: at + keys.length + 1 }
    tr.setMeta(IMAGE_UPLOADS_KEY, { keys, cut } satisfies InsertedPlaceholders)
  }
  return tr
}

/**
 * Sends one file and says how its upload ended; never rejects, so that a
 * failed upload does not hold up the ones after it.
 */
async function sendFile(
  file: File,
  signal: AbortSignal,
  { policy, uploadImage }: UploadFilesOptions
): Promise<UploadEnd> {
  try {
    const { src, width, height } = await uploadImage(file, signal)
    const sized = [width, height].every(
      (value) => Number.isSafeInteger(value) && value > 0
    )
    // An image that the server would take out of the body again is no image
    // of the editor either (`insertSiteImage` checks the same).
    if (sized && imageSrc(src, policy.urls) === src) {
      return { kind: "stored", image: { src, width, height } }
    }
    console.error("The server answered an image that no body can show.", src)
  } catch (error) {
    if (error instanceof ImageUploadError) {
      return { kind: "failed", message: error.reason }
    }
    if (!signal.aborted) {
      console.error("An image could not be uploaded.", error)
    }
  }
  return { kind: "failed", message: keyMessage("editor.image.upload_failed") }
}

/**
 * The upload path of the image button and of the files dropped from disk
 * (editor.md §5.4).
 *
 * A file that is no image of the four types, by its name and its declared
 * type, is refused with a notice and never sent. Every other one gets its
 * placeholder at once, all in one undo step, and is sent when the ones before
 * it are done.
 *
 * @param options - the policy, the notice callback and the request
 *   ({@link UploadFilesOptions}).
 * @returns the upload path, for `siteExtensions` and the image button of the
 *   same editor.
 */
export function createUploadFiles(options: UploadFilesOptions): UploadFiles {
  const { policy, notify } = options
  let last = Promise.resolve()

  const send = async (view: EditorView, upload: ImageUpload, file: File) => {
    if (upload.end !== undefined) {
      // Cancelled while it waited.
      return
    }
    const end = await sendFile(file, upload.controller.signal, options)
    // A cancelled upload has its end, whatever became of the request.
    upload.end ??= end
    if (!view.isDestroyed) {
      const tr = settlePendingImages(view.state, imageUploadsOf(view.state))
      if (tr !== null) {
        view.dispatch(tr)
      }
    }
  }

  return ({ view, files, pos, below }) => {
    const images = files.filter((file) => isImageFile(file, policy))
    if (images.length < files.length) {
      notify("errors.image_not_allowed")
    }
    if (images.length === 0) {
      return
    }
    const keys = images.map(() => `upload-${(lastKey += 1)}`)
    const tr = insertPlaceholders(view.state, pos, keys)
    const uploads = imageUploadsOf(view.state)
    images.forEach((file, index) => {
      const upload: ImageUpload = {
        name: file.name,
        controller: new AbortController(),
      }
      uploads.set(keys[index], upload)
      last = last.then(() => send(view, upload, file))
    })
    view.dispatch(tr)
    if (below) {
      notify("editor.paste.media_below")
    }
  }
}
