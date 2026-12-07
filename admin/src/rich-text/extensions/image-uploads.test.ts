/** File drops, and the HTML drops beside them (editor.md §5.4). */
import { Editor } from "@tiptap/core"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import type { EditorNotice, NotifyEditor } from "./editor-notice"
import type { FileUpload, UploadFiles } from "./image-uploads"
import {
  createImageUploads,
  fileDropPosition,
  UPLOAD_FAILED,
} from "./image-uploads"
import { PASTE_NOTICES } from "./office-paste"
import { pasteEvent } from "@/test/site-schema"
import { youtubeFixture } from "@/test/youtube-fixtures"

const policy = CONTENT_V1_POLICY
const BODY = "<p>ab</p><ul><li>c</li></ul><p>d</p>"
/** In the first paragraph, and in the list item's. */
const IN_TEXT = 2
const IN_LIST = 7
const AFTER_LIST = 11
const png = new File(["x"], "kep.png", { type: "image/png" })

let editor: Editor
let uploads: FileUpload[]
let notices: EditorNotice[]

/** Makes the editor; jsdom has no layout, so drops land where a test says. */
function open(uploadFiles?: UploadFiles) {
  editor = new Editor({
    element: document.createElement("div"),
    extensions: siteExtensions({
      policy,
      notify: (notice) => notices.push(notice),
      uploadFiles,
    }),
  })
  loadDocument(editor, BODY)
}

beforeEach(() => {
  uploads = []
  notices = []
  open((upload) => uploads.push(upload))
})
afterEach(() => editor.destroy())

const save = () => toStoredHtml(editor.state.doc, { policy, document })

/** Drops data at a position; returns whether the browser was kept out of it. */
function drop(
  pos: number | null,
  data: Record<string, string>,
  files: File[] = []
): boolean {
  vi.spyOn(editor.view, "posAtCoords").mockReturnValue(
    pos === null ? null : { pos, inside: -1 }
  )
  const event = Object.assign(new Event("drop", { cancelable: true }), {
    dataTransfer: pasteEvent(data, files).clipboardData,
    clientX: 0,
    clientY: 0,
  })
  editor.view.dom.dispatchEvent(event)
  return event.defaultPrevented
}

describe("createImageUploads", () => {
  it("refuses a missing notice callback and an upload path that is no function", () => {
    expect(() => createImageUploads(undefined as never)).toThrow(
      "options.notify is required"
    )
    expect(() =>
      createImageUploads({
        notify: (() => {}) as NotifyEditor,
        uploadFiles: "x" as never,
      })
    ).toThrow("options.uploadFiles must be a function")
  })
})

it("fileDropPosition: in place, after the block, or at the end", () => {
  const { doc } = editor.state
  expect(doc.resolve(IN_LIST).parent.textContent).toBe("c")
  expect(fileDropPosition(doc, IN_TEXT)).toBe(IN_TEXT)
  expect(fileDropPosition(doc, IN_LIST)).toBe(AFTER_LIST)
  expect(doc.resolve(AFTER_LIST).nodeBefore?.type.name).toBe("bulletList")
  expect(fileDropPosition(doc, null)).toBe(doc.content.size)
})

describe("a drop of files", () => {
  it.each<[string, number | null, () => number]>([
    ["in text", IN_TEXT, () => IN_TEXT],
    ["in a list item", IN_LIST, () => AFTER_LIST],
    ["nowhere in the text", null, () => editor.state.doc.content.size],
  ])(
    "%s goes to the upload path and never to the browser",
    (_name, at, pos) => {
      // A file manager may add the file's path as text, which is no content.
      expect(drop(at, { "text/plain": "/invented/kep.png" }, [png])).toBe(true)
      expect(uploads).toEqual([{ view: editor.view, files: [png], pos: pos() }])
      expect(save()).toBe(BODY)
      expect(notices).toEqual([])
    }
  )

  it("is refused with a notice while there is no upload path", () => {
    editor.destroy()
    open()
    expect(drop(IN_TEXT, {}, [png])).toBe(true)
    expect(save()).toBe(BODY)
    expect(notices).toEqual([UPLOAD_FAILED])
  })

  it.each(["dragenter", "dragover"])(
    "is refused at %s by an editor that cannot be edited",
    (type) => {
      // A browser opens a dropped file itself unless `dragover` is cancelled,
      // which prosemirror-view does only while the editor can be edited.
      const drag = (types: string[]) => {
        // The drop cursor asks for the position too.
        vi.spyOn(editor.view, "posAtCoords").mockReturnValue(null)
        const dataTransfer = { types, dropEffect: "copy" }
        const event = Object.assign(new Event(type, { cancelable: true }), {
          dataTransfer,
        })
        editor.view.dom.dispatchEvent(event)
        return [event.defaultPrevented, dataTransfer.dropEffect]
      }
      expect(drag(["Files"])).toEqual([true, "copy"])
      editor.setEditable(false)
      expect(drag(["text/plain", "Files"])).toEqual([true, "none"])
      expect(drag(["text/plain"])).toEqual([false, "copy"])
    }
  )

  it("is consumed and ignored should it still reach a read-only editor", () => {
    editor.setEditable(false)
    expect(drop(IN_TEXT, {}, [png])).toBe(true)
    expect(uploads).toEqual([])
  })
})

describe("a drop with HTML", () => {
  it("goes through the paste filter, also with the picture's file", () => {
    const html = 'x<img src="https://example.org/a.jpg">'
    expect(drop(IN_TEXT, { "text/html": html }, [png])).toBe(true)
    expect(save()).toBe(BODY.replace("ab", "axb"))
    expect(notices).toEqual([PASTE_NOTICES.pictures])
    expect(uploads).toEqual([])
  })

  it("and a file is consumed where the editor has no position for it", () => {
    expect(drop(null, { "text/html": "x" }, [png])).toBe(true)
    expect(save()).toBe(BODY)
    expect(uploads).toEqual([])
  })

  it("keeps an image of another editor tab, after the block it is dropped in", () => {
    const image =
      '<p data-pm-slice="0 0 []"><img src="/storage/uploads/a.jpg" alt="kép"></p>'
    drop(IN_LIST, { "text/html": image })
    expect(save()).toMatch(
      /^<p>ab<\/p><ul><li>c<\/li><\/ul><p><img src="\/storage\/uploads\/a\.jpg" alt="kép"[^>]*><\/p><p>d<\/p>$/
    )
    expect(notices).toEqual([])
  })
})

describe("a drop of embed code as text (§5.5)", () => {
  const code = youtubeFixture("youtube-embed-dialog-default")
  const moved = () => editor.storage.officePaste.report?.moved.media

  it("in a list item places the embed after the list", () => {
    editor.commands.setTextSelection(IN_TEXT)
    expect(drop(IN_LIST, { "text/plain": code })).toBe(true)
    expect(save()).toMatch(
      /^<p>ab<\/p><ul><li>c<\/li><\/ul><p data-youtube-video="">.*<\/p><p>d<\/p>$/
    )
    expect(moved()).toEqual([{ media: "youtube", from: "li" }])
    expect(notices).toEqual([])
  })

  it("in a top-level paragraph places it beside that, though the selection is in a list", () => {
    editor.commands.setTextSelection(IN_LIST)
    expect(drop(IN_TEXT, { "text/plain": code })).toBe(true)
    expect(save()).toMatch(
      /^<p data-youtube-video="">.*<\/p><p>ab<\/p><ul><li>c<\/li><\/ul><p>d<\/p>$/
    )
    expect(moved()).toEqual([])
    expect(notices).toEqual([])
  })
})

it.each<[string, (list: number) => number, RegExp]>([
  [
    "at the end",
    () => editor.state.doc.content.size,
    /^<p>ab<\/p><ul><li>c<\/li><\/ul><p>d<\/p><p><img [^>]*><\/p>$/,
  ],
  // Once: placed like an outside drop, it would go after the list and the
  // original would stay.
  [
    "in a list item",
    (list) => list,
    /^<p>ab<\/p><p><img [^>]*><\/p><ul><li>c<\/li><\/ul><p>d<\/p>$/,
  ],
])(
  "leaves a drag inside the editor to ProseMirror, which moves the image dropped %s",
  (_name, at, expected) => {
    const image = '<p><img src="/storage/uploads/a.jpg" alt="kép"></p>'
    loadDocument(editor, `${image}${BODY}`)
    editor.commands.setNodeSelection(0)
    const { selection } = editor.state
    editor.view.dragging = { slice: selection.content(), move: true }
    // Browsers add the dragged image's file. The image takes one position.
    expect(drop(at(IN_LIST + 1), {}, [png])).toBe(true)
    expect(save()).toMatch(expected)
    expect(save().match(/<img /g)).toHaveLength(1)
    expect(uploads).toEqual([])
    expect(notices).toEqual([])
  }
)
