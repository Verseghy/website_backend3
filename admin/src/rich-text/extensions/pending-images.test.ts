/**
 * The upload path of the image button and of dropped files, and the
 * placeholders of the images under way (editor.md §4.3 row 13, §5.4), on a
 * real editor over an invented request.
 */
import { Editor } from "@tiptap/core"
import { closeHistory } from "@tiptap/pm/history"
import type { EditorState } from "@tiptap/pm/state"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { keyMessage } from "@/api/error-envelope"

import type { SiteImageAttributes } from "../image-attributes"
import { loadDocument } from "../load-document"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"
import type { EditorNotice } from "./editor-notice"
import {
  createUploadFiles,
  ImageUploadError,
  imageUploadsOf,
  pendingUploadCount,
  removePendingImage,
  type UploadedImage,
  type UploadFiles,
} from "./pending-images"

const policy = CONTENT_V1_POLICY
const LOCKED = "display: block; height: auto; margin: 0 auto; max-width: 100%"

/** A request that the test answers. */
interface Request {
  readonly file: File
  readonly signal: AbortSignal
  readonly answer: (image: Partial<UploadedImage>) => Promise<void>
  readonly refuse: (error: Error) => Promise<void>
}

let editor: Editor
let requests: Request[]
let notices: EditorNotice[]
let uploadFiles: UploadFiles

/** Lets the upload path act on what a request answered. */
const settled = () => new Promise<void>((resolve) => setTimeout(resolve))

const file = (name: string, type = "image/png") =>
  new File(["x"], name, { type })
const PNG = file("udvar.png")

/** An editor with an upload path of its own over {@link requests}. */
function open(): { editor: Editor; uploadFiles: UploadFiles } {
  const notify = (notice: EditorNotice) => {
    notices.push(notice)
  }
  const path = createUploadFiles({
    policy,
    notify,
    uploadImage: (sent, signal) =>
      new Promise((resolve, reject) => {
        requests.push({
          file: sent,
          signal,
          answer: (image) => {
            resolve({
              src: `/storage/uploads/posts/7/${sent.name}`,
              width: 1400,
              height: 700,
              ...image,
            })
            return settled()
          },
          refuse: (error) => {
            reject(error)
            return settled()
          },
        })
      }),
  })
  return {
    uploadFiles: path,
    editor: new Editor({
      element: document.createElement("div"),
      extensions: siteExtensions({ policy, notify, uploadFiles: path }),
    }),
  }
}

beforeEach(() => {
  requests = []
  notices = []
  ;({ editor, uploadFiles } = open())
  loadDocument(editor, "<p>abcd</p><p>ef</p>")
})
afterEach(() => editor.destroy())

const save = () => toStoredHtml(editor.state.doc, { policy, document })
const undo = () => editor.commands.undo()
const redo = () => editor.commands.redo()
/** Ends the undo step, as a pause in the typing does. */
const pause = () => editor.view.dispatch(closeHistory(editor.state.tr))
/** Types a text at a position. */
const type = (text: string, pos: number) =>
  editor.view.dispatch(editor.state.tr.insertText(text, pos))
/** Presses Enter at a position. */
const enter = (pos: number) => editor.view.dispatch(editor.state.tr.split(pos))
/** Takes the first placeholder away with its button. */
const remove = () => removePendingImage(editor.view, images()[0].pos)

/** Sends files through the upload path to a position. */
async function upload(files: File[], pos: number, below = false) {
  uploadFiles({ view: editor.view, files, pos, below })
  await settled()
}

/** The images of the document with their positions, in order. */
function images({ doc }: EditorState = editor.state) {
  const found: (SiteImageAttributes & { pos: number })[] = []
  doc.forEach((node, pos) => {
    if (node.type.name === "siteImage") {
      found.push({ ...(node.attrs as SiteImageAttributes), pos })
    }
  })
  return found
}

/** The stored image of a file, 700 px wide and half as high. */
const stored = (name: string) =>
  `<p><img src="/storage/uploads/posts/7/${name}" width="700" height="350" style="${LOCKED}; width: 700px"></p>`

describe("an upload", () => {
  it("shows a placeholder at once and stores the image only once it has an address", async () => {
    await upload([PNG], 3)
    expect(images()).toMatchObject([
      { src: null, alt: null, uploadState: "pending" },
    ])
    expect(pendingUploadCount(editor.state)).toBe(1)
    expect(requests.map((request) => request.file)).toEqual([PNG])
    expect(save()).toBe("<p>ab</p><p>cd</p><p>ef</p>")

    await requests[0].answer({})
    expect(images()).toMatchObject([
      { displayWidth: 700, ratio: 0.5, uploadState: null, localKey: null },
    ])
    expect(pendingUploadCount(editor.state)).toBe(0)
    expect(save()).toBe(`<p>ab</p>${stored("udvar.png")}<p>cd</p><p>ef</p>`)
    expect(notices).toEqual([])
  })

  it("goes beside a paragraph at its end, and in place of an empty one", async () => {
    await upload([PNG], 5)
    await requests[0].answer({})
    expect(save()).toBe(`<p>abcd</p>${stored("udvar.png")}<p>ef</p>`)

    loadDocument(editor, "<p>ab</p><p></p>")
    await upload([PNG], 5)
    await requests[1].answer({})
    expect(save()).toBe(`<p>ab</p>${stored("udvar.png")}`)
  })

  it("keeps the alt text and the width chosen meanwhile, and the selection", async () => {
    await upload([PNG], 0)
    editor.commands.setNodeSelection(0)
    editor.commands.updateAttributes("siteImage", {
      alt: "Az udvar",
      displayWidth: 350,
    })
    editor.commands.setNodeSelection(0)
    await requests[0].answer({})
    expect(save()).toMatch(
      /^<p><img src="[^"]*udvar\.png" alt="Az udvar" width="350" height="175"/
    )
    expect(editor.isActive("siteImage")).toBe(true)
  })

  it("of a small image shows it at its own width", async () => {
    await upload([PNG], 0)
    await requests[0].answer({ width: 120, height: 90 })
    expect(images()).toMatchObject([{ displayWidth: 120, ratio: 0.75 }])
  })
})

describe("several files", () => {
  const files = [
    file("a.png"),
    file("b.gif", "image/gif"),
    file("c.webp", "image/webp"),
  ]

  it("keep their order, go one after another and are one undo step", async () => {
    await upload(files, 3)
    expect(images()).toHaveLength(3)
    expect(requests.map((request) => request.file.name)).toEqual(["a.png"])
    await requests[0].answer({})
    expect(requests.map((request) => request.file.name)).toEqual([
      "a.png",
      "b.gif",
    ])
    // A failure does not hold up the next one.
    const warn = vi.spyOn(console, "error").mockReturnValue()
    await requests[1].refuse(new Error("invented"))
    expect(warn).toHaveBeenCalledOnce()
    await requests[2].answer({})
    expect(images().map(({ uploadState }) => uploadState)).toEqual([
      null,
      "failed",
      null,
    ])
    expect(save()).toBe(
      `<p>ab</p>${stored("a.png")}${stored("c.webp")}<p>cd</p><p>ef</p>`
    )
    undo()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("that are no images are refused with one notice and never sent", async () => {
    await upload(
      [file("rajz.svg", "image/svg+xml"), file("oldal.html", "text/html"), PNG],
      0
    )
    expect(notices).toEqual(["errors.image_not_allowed"])
    expect(images()).toHaveLength(1)
    expect(requests.map((request) => request.file)).toEqual([PNG])

    await upload([file("Meghívó.pdf", "application/pdf")], 0, true)
    // No image was placed below anything.
    expect(notices).toEqual([
      "errors.image_not_allowed",
      "errors.image_not_allowed",
    ])
    expect(images()).toHaveLength(1)
  })

  it("dropped where no image can be say that their images went below", async () => {
    await upload([PNG, file("b.png")], 6, true)
    expect(notices).toEqual(["editor.paste.media_below"])
    expect(images().map(({ pos }) => pos)).toEqual([6, 7])
  })
})

describe("a failed upload", () => {
  const refused = new ImageUploadError(
    keyMessage("errors.image_corrupt", { format: "PNG" })
  )

  it("leaves a placeholder with the reason, and nothing in the stored text", async () => {
    await upload([PNG], 3)
    await requests[0].refuse(refused)
    const [image] = images()
    expect(image).toMatchObject({ src: null, uploadState: "failed" })
    expect(imageUploadsOf(editor.state).get(image.localKey!)?.end).toEqual({
      kind: "failed",
      message: refused.reason,
    })
    expect(pendingUploadCount(editor.state)).toBe(0)
    expect(save()).not.toContain("img")

    // Taking it away joins the paragraph that it had cut.
    removePendingImage(editor.view, image.pos)
    expect(images()).toEqual([])
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("joins nothing that was apart before", async () => {
    await upload([PNG], 6)
    await requests[0].refuse(refused)
    removePendingImage(editor.view, 6)
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
    expect(editor.state.doc.childCount).toBe(2)
  })

  it("joins the two halves only when the last placeholder between them goes", async () => {
    await upload([PNG, file("b.png")], 3)
    removePendingImage(editor.view, images()[0].pos)
    expect(save()).toBe("<p>ab</p><p>cd</p><p>ef</p>")
    removePendingImage(editor.view, images()[0].pos)
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("is stored as an empty body when the text holds nothing else", async () => {
    loadDocument(editor, "<p></p>")
    await upload([PNG], 1)
    await requests[0].refuse(refused)
    expect(editor.state.doc.childCount).toBe(1)
    expect(save()).toBe("<p></p>")
    removePendingImage(editor.view, 0)
    expect(save()).toBe("<p></p>")
  })

  it.each([
    ["an address outside the uploads", { src: "https://example.org/a.png" }],
    [
      "an address that a body spells otherwise",
      { src: "/storage/uploads/á.png" },
    ],
    ["no width", { width: 0 }],
    ["a height that is no whole number", { height: 1.5 }],
  ])("is what an answer with %s is", async (_name, answer) => {
    const error = vi.spyOn(console, "error").mockReturnValue()
    await upload([PNG], 0)
    await requests[0].answer(answer)
    expect(images()).toMatchObject([{ src: null, uploadState: "failed" }])
    expect(error).toHaveBeenCalledOnce()
  })
})

describe("a placeholder that is taken away from a cut paragraph", () => {
  // `<p>ab</p>`, the placeholder at 4, `<p>cd</p>` at 5 and `<p>ef</p>`.
  beforeEach(() => upload([PNG], 3))

  it("joins the halves with what was typed into them", () => {
    type("X", 3)
    type("Y", 7)
    remove()
    expect(save()).toBe("<p>abXYcd</p><p>ef</p>")
  })

  it("leaves a paragraph that was written before it alone", () => {
    enter(3)
    type("Új", 5)
    expect(save()).toBe("<p>ab</p><p>Új</p><p>cd</p><p>ef</p>")
    remove()
    expect(save()).toBe("<p>ab</p><p>Új</p><p>cd</p><p>ef</p>")
  })

  it("leaves a paragraph that was written after it alone", () => {
    enter(6)
    type("Új", 6)
    remove()
    expect(save()).toBe("<p>ab</p><p>Új</p><p>cd</p><p>ef</p>")
  })

  it("joins the text beside it when a half was cut further away from it", () => {
    enter(2)
    remove()
    expect(save()).toBe("<p>a</p><p>bcd</p><p>ef</p>")
  })

  it("joins no paragraphs that it was moved between", () => {
    const { schema, tr } = editor.state
    const placeholder = editor.state.doc.nodeAt(4)!
    const moved = schema.nodes.paragraph.create(null, schema.text("gh"))
    // Behind `ef`, with another paragraph after it.
    tr.insert(13, [placeholder, moved]).delete(4, 5)
    editor.view.dispatch(tr)
    expect(images()).toMatchObject([{ pos: 12, uploadState: "pending" }])
    remove()
    expect(images()).toEqual([])
    expect(save()).toBe("<p>ab</p><p>cd</p><p>ef</p><p>gh</p>")
  })

  it("joins no paragraph with one that took the place of a half", () => {
    // `cd` goes, so `ef` stands behind the placeholder.
    editor.view.dispatch(editor.state.tr.delete(5, 9))
    remove()
    expect(save()).toBe("<p>ab</p><p>ef</p>")
  })

  it("joins the halves again after an undo and a redo of its insertion", () => {
    undo()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
    redo()
    expect(images()).toMatchObject([{ pos: 4, uploadState: "failed" }])
    remove()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("follows no transaction that the editor did not take", () => {
    // As TipTap's `can()` and a filtered transaction do.
    const { state } = editor
    state.apply(state.tr.insertText("Más", 1))
    remove()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("knows its own cut beside another one", async () => {
    // A second image into `cd`.
    await upload([file("b.png")], 7)
    expect(images().map(({ pos }) => pos)).toEqual([4, 8])
    remove()
    expect(save()).toBe("<p>abc</p><p>d</p><p>ef</p>")
    remove()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })
})

describe("a cancelled upload", () => {
  it.each<[string, () => void]>([
    ["its button", () => removePendingImage(editor.view, images()[0].pos)],
    ["an undo of its insertion", () => void undo()],
    [
      "another body loaded over it",
      () => loadDocument(editor, "<p>abcd</p><p>ef</p>"),
    ],
  ])("by %s ends the request and leaves nothing", async (_name, cancel) => {
    await upload([PNG, file("b.png")].slice(0, 1), 3)
    expect(requests[0].signal.aborted).toBe(false)
    cancel()
    expect(requests[0].signal.aborted).toBe(true)
    expect(pendingUploadCount(editor.state)).toBe(0)
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
    // An answer that was on its way changes nothing any more.
    await requests[0].answer({})
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("is never sent when it was still waiting", async () => {
    await upload([PNG, file("b.png")], 0)
    removePendingImage(editor.view, images()[1].pos)
    await requests[0].answer({})
    expect(requests).toHaveLength(1)
    expect(save()).toContain("udvar.png")
  })

  it.each<[string, () => Promise<void> | void]>([
    ["whose request is still open", () => {}],
    [
      "whose request ended with an error",
      () =>
        requests[0].refuse(new DOMException("invented", "AbortError") as Error),
    ],
    ["whose answer was on its way", () => requests[0].answer({})],
  ])("%s comes back from a redo as a failed one", async (_name, end) => {
    await upload([PNG], 0)
    undo()
    await end()
    redo()
    const [image] = images()
    expect(image.uploadState).toBe("failed")
    expect(imageUploadsOf(editor.state).get(image.localKey!)?.end).toEqual({
      kind: "failed",
      message: keyMessage("editor.image.upload_cancelled"),
    })
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
  })

  it("is every one that runs when the editor goes away", async () => {
    await upload([PNG], 0)
    editor.destroy()
    expect(requests[0].signal.aborted).toBe(true)
    await requests[0].answer({})
  })

  it("is no other editor's", async () => {
    const other = open()
    loadDocument(other.editor, "<p>x</p>")
    await upload([PNG], 0)
    other.editor.destroy()
    expect(requests[0].signal.aborted).toBe(false)
    expect(pendingUploadCount(editor.state)).toBe(1)
  })
})

describe("the undo history", () => {
  it("takes a finished image away and brings it back finished", async () => {
    await upload([PNG], 3)
    await requests[0].answer({})
    const withImage = save()
    undo()
    expect(save()).toBe("<p>abcd</p><p>ef</p>")
    redo()
    expect(save()).toBe(withImage)
    expect(images()).toMatchObject([{ uploadState: null, localKey: null }])
  })

  it("never brings back a placeholder that was taken away", async () => {
    type("X", 1)
    pause()
    await upload([PNG], 4)
    pause()
    type("Y", 9)
    remove()
    expect(save()).toBe("<p>XabcdY</p><p>ef</p>")
    // The typing, the insertion, of which nothing is left, and the typing
    // before it.
    for (const body of ["<p>Xabcd</p>", "<p>Xabcd</p>", "<p>abcd</p>"]) {
      undo()
      expect(images()).toEqual([])
      expect(save()).toBe(`${body}<p>ef</p>`)
    }
    for (const body of ["<p>Xabcd</p>", "<p>Xabcd</p>", "<p>XabcdY</p>"]) {
      redo()
      expect(images()).toEqual([])
      expect(save()).toBe(`${body}<p>ef</p>`)
    }
  })

  it("brings back the empty paragraph whose place the placeholder took", async () => {
    loadDocument(editor, "<p>ab</p><p></p>")
    pause()
    await upload([PNG], 5)
    expect(editor.state.doc.childCount).toBe(2)
    remove()
    expect(save()).toBe("<p>ab</p>")
    undo()
    expect(images()).toEqual([])
    expect(save()).toBe("<p>ab</p><p></p>")
  })

  it("never brings back a placeholder of an upload that has ended", async () => {
    await upload([PNG], 0)
    pause()
    editor.commands.setNodeSelection(0)
    editor.commands.updateAttributes("siteImage", { alt: "Az udvar" })
    await requests[0].answer({})
    expect(images()).toMatchObject([{ alt: "Az udvar", uploadState: null }])
    // The step before the alt text had the image without its address.
    undo()
    expect(images()).toMatchObject([
      {
        src: "/storage/uploads/posts/7/udvar.png",
        alt: null,
        uploadState: null,
      },
    ])
  })
})

it("imageUploadsOf gives an empty map for a schema without uploads", () => {
  const plain = new Editor({
    element: document.createElement("div"),
    extensions: siteExtensions({ policy }).filter(
      ({ name }) => name !== "imageUploads"
    ),
  })
  expect(imageUploadsOf(plain.state).size).toBe(0)
  plain.destroy()
})
