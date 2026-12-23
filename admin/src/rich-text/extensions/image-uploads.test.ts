/** File drops, and the HTML drops beside them (editor.md §5.4). */
import { Editor } from "@tiptap/core"
import { closeHistory } from "@tiptap/pm/history"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import type { EditorNotice, NotifyEditor } from "./editor-notice"
import {
  createImageUploads,
  fileDropPosition,
  UPLOAD_FAILED,
} from "./image-uploads"
import { PASTE_NOTICES } from "./office-paste"
import type { FileUpload, UploadFiles } from "./pending-images"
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
  files: File[] = [],
  keys: Pick<DragEventInit, "altKey" | "ctrlKey"> = {}
): boolean {
  vi.spyOn(editor.view, "posAtCoords").mockReturnValue(
    pos === null ? null : { pos, inside: -1 }
  )
  const event = Object.assign(new Event("drop", { cancelable: true }), {
    dataTransfer: pasteEvent(data, files).clipboardData,
    clientX: 0,
    clientY: 0,
    ...keys,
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
  it.each<[string, number | null, () => number, boolean]>([
    ["in text", IN_TEXT, () => IN_TEXT, false],
    ["in a list item", IN_LIST, () => AFTER_LIST, true],
    ["nowhere in the text", null, () => editor.state.doc.content.size, false],
  ])(
    "%s goes to the upload path and never to the browser",
    (_name, at, pos, below) => {
      // A file manager may add the file's path as text, which is no content.
      expect(drop(at, { "text/plain": "/invented/kep.png" }, [png])).toBe(true)
      expect(uploads).toEqual([
        { view: editor.view, files: [png], pos: pos(), below },
      ])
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
    expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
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
    expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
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
  "leaves a drag of an image alone to ProseMirror, which moves the image dropped %s",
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

describe("a drag of text and an image inside the editor (§5.4, D187)", () => {
  const IMAGE =
    '<p><img src="/storage/uploads/a.jpg" alt="kép" style="display: block; height: auto; margin: 0 auto; max-width: 100%"></p>'
  const CELLS =
    '<table style="border-collapse: collapse; max-width: fit-content"><tbody style="display: table-row-group"><tr><td>%</td><td>y</td></tr></tbody></table>'
  const body = `<p>ab</p>${IMAGE}<p>cd</p>${CELLS.replace("%", "xz")}<p>e</p>`

  /** The position just before the first text `text`. */
  const find = (text: string) => {
    let found = -1
    editor.state.doc.descendants((node, pos) => {
      if (found < 0 && node.text?.includes(text)) {
        found = pos + node.text.indexOf(text)
      }
    })
    return found
  }

  /**
   * Drags „b”, the image and „c” of `html` to just before `target`; `copy`
   * holds down the key that copies.
   */
  const drag = (target: string, copy = false, html = body) => {
    loadDocument(editor, html)
    editor.view.dispatch(closeHistory(editor.state.tr))
    editor.commands.setTextSelection({ from: find("b"), to: find("d") })
    editor.view.dragging = {
      slice: editor.state.selection.content(),
      move: true,
    }
    // prosemirror-view reads Alt on macOS and Ctrl elsewhere.
    return drop(find(target), {}, [png], { ctrlKey: copy, altKey: copy })
  }

  it.each([
    ["moves", false, "<p>ad</p>"],
    ["copies", true, `<p>ab</p>${IMAGE}<p>cd</p>`],
  ])(
    "%s the text into the cell and the image below the table, with the notice",
    (_name, copy, rest) => {
      expect(drag("z", copy)).toBe(true)
      expect(save()).toBe(
        `${rest}${CELLS.replace("%", "<p>xb</p><p>cz</p>")}${IMAGE}<p>e</p>`
      )
      expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
      expect(editor.storage.officePaste.report?.moved.media).toEqual([
        { media: "image", from: "td" },
      ])
      expect(uploads).toEqual([])
      editor.commands.undo()
      expect(save()).toBe(body)
    }
  )

  it("is ProseMirror's in a top-level paragraph, and says nothing", () => {
    expect(drag("e")).toBe(true)
    expect(save()).toBe(
      `<p>ad</p>${CELLS.replace("%", "xz")}<p>b</p>${IMAGE}<p>ce</p>`
    )
    expect(notices).toEqual([])
  })

  // Taking the selection out joins the rest of the paragraph to the block in
  // which the selection starts.
  describe("to further along the paragraph it ends in", () => {
    const rest = `${IMAGE}<p>cdxz</p><p>e</p>`

    it("from a cell: the image goes below the table, where ProseMirror throws", () => {
      const cells = (last: string) =>
        CELLS.replace("%", "q").replace(">y<", () => `>${last}<`)
      const before = cells("ab") + rest
      expect(drag("z", false, before)).toBe(true)
      const part = CELLS.replace("<td>%</td><td>y</td>", "<td>b</td>")
      expect(save()).toBe(
        `${cells(`<p>adx</p>${part}<p>cz</p>`)}${IMAGE}<p>e</p>`
      )
      expect(notices).toEqual([PASTE_NOTICES.mediaBelow])
      editor.commands.undo()
      expect(save()).toBe(before)
    })

    it("from a list: ProseMirror keeps the image between the texts", () => {
      expect(drag("z", false, `<ul><li>ab</li></ul>${rest}`)).toBe(true)
      expect(save()).toBe(`<ul><li>adxb</li></ul>${IMAGE}<p>cz</p><p>e</p>`)
      expect(notices).toEqual([])
    })
  })

  it("changes nothing when it is dropped on itself", () => {
    expect(drag("c")).toBe(true)
    expect(save()).toBe(body)
    expect(notices).toEqual([])
  })
})
