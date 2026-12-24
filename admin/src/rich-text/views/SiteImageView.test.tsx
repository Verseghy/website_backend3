import { act, screen, waitFor, within } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import type { Editor } from "@tiptap/react"
import { EditorContent, useEditor } from "@tiptap/react"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { renderHungarian } from "@/test/render"

import { keyMessage } from "@/api/error-envelope"

import {
  createUploadFiles,
  ImageUploadError,
  type UploadImage,
} from "../extensions/pending-images"
import type { SiteImageAttributes } from "../image-attributes"
import { CONTENT_V1_POLICY } from "../policy"
import { toStoredHtml } from "../serialize/to-stored-html"
import { siteExtensions } from "../site-extensions"

const T = hu.editor.image
const LOCKED = "display: block; height: auto; margin: 0 auto; max-width: 100%"

/** An editor with the site schema, shown with its node views. */
function renderEditor(content: string, editable = true) {
  let editor: Editor | null = null
  function EditorUnderTest() {
    editor = useEditor({
      extensions: siteExtensions({ policy: CONTENT_V1_POLICY }),
      content,
      editable,
    })
    return <EditorContent editor={editor} />
  }
  renderHungarian(<EditorUnderTest />)
  return {
    attributes: () =>
      editor!.state.doc.firstChild!.attrs as SiteImageAttributes,
    stored: () =>
      toStoredHtml(editor!.state.doc, { policy: CONTENT_V1_POLICY, document }),
    editor: () => editor!,
  }
}

const IMAGE = `<p><img src="/storage/uploads/a.jpg" alt="kép" width="350" height="175" style="${LOCKED}; width: 350px"></p>`
const NO_ALT = `<p><img src="/storage/uploads/a.jpg" width="350" height="175" style="${LOCKED}; width: 350px"></p>`

describe("SiteImageView", () => {
  it("shows the image in a paragraph, at its display width", async () => {
    renderEditor(IMAGE)
    const image = await screen.findByRole("img", { name: "kép" })
    expect(image).toHaveAttribute("src", "/storage/uploads/a.jpg")
    expect(image.style.width).toBe("350px")
    expect(image.closest("p")).not.toBeNull()
    expect(screen.queryByText(T.alt_missing)).not.toBeInTheDocument()
  })

  it("shows the red badge while the alt text is missing (POS-C03)", async () => {
    renderEditor(NO_ALT)
    expect(
      await screen.findByRole("button", { name: T.alt_missing })
    ).toBeInTheDocument()
  })

  it("sets the alt text from the dialog, which removes the badge", async () => {
    const view = renderEditor(NO_ALT)
    await userEvent.click(
      await screen.findByRole("button", { name: T.alt_missing })
    )
    await userEvent.type(screen.getByLabelText(T.alt_label), "Az udvar")
    await userEvent.click(
      screen.getByRole("button", { name: hu.ra.action.save })
    )
    expect(view.attributes().alt).toBe("Az udvar")
    expect(screen.queryByText(T.alt_missing)).not.toBeInTheDocument()
    expect(view.stored()).toBe(
      `<p><img src="/storage/uploads/a.jpg" alt="Az udvar" width="350" height="175" style="${LOCKED}; width: 350px"></p>`
    )
  })

  it("opens the dialog from the badge with the keyboard, and gives the focus back", async () => {
    const view = renderEditor(NO_ALT)
    const badge = await screen.findByRole("button", { name: T.alt_missing })
    act(() => badge.focus())
    await userEvent.keyboard("{Enter}")
    expect(await screen.findByLabelText(T.alt_label)).toHaveFocus()
    // Left without a text, the badge is there to go back to.
    await userEvent.keyboard("{Escape}")
    await waitFor(() => expect(badge).toHaveFocus())

    await userEvent.keyboard("{Enter}")
    await userEvent.type(await screen.findByLabelText(T.alt_label), "Az udvar")
    await userEvent.tab()
    expect(
      screen.getByRole("button", { name: hu.ra.action.save })
    ).toHaveFocus()
    await userEvent.keyboard("{Enter}")
    // The badge has gone with the text.
    await waitFor(() =>
      expect(screen.getByRole("button", { name: T.alt_edit })).toHaveFocus()
    )
    expect(view.attributes().alt).toBe("Az udvar")
  })

  it("keeps the focus beside the image when the badge goes with it", async () => {
    // By a change that is not the dialog's, such as a redo.
    const view = renderEditor(`${NO_ALT}${NO_ALT}`)
    const badgeOf = async (number: number) =>
      within(
        await screen.findByRole("group", { name: `${number}. kép` })
      ).getByRole("button", { name: T.alt_missing })
    const first = await badgeOf(1)
    const second = await badgeOf(2)
    const giveText = (pos: number) =>
      act(() => {
        view.editor().commands.command(({ tr }) => {
          tr.setNodeAttribute(pos, "alt", "Az udvar")
          return true
        })
      })
    act(() => first.focus())
    giveText(0)
    await waitFor(() => expect(first).not.toBeInTheDocument())
    expect(
      within(screen.getByRole("group", { name: "1. kép" })).getByRole(
        "button",
        { name: T.alt_edit }
      )
    ).toHaveFocus()

    // Not from anywhere else: the text has the focus here.
    act(() => second.focus())
    act(() => view.editor().view.focus())
    giveText(1)
    await waitFor(() => expect(second).not.toBeInTheDocument())
    expect(view.editor().view.dom).toHaveFocus()
  })

  it("names the image and its buttons by the image's number, which follows the images before it", async () => {
    const view = renderEditor(`${IMAGE}<p>a</p>${NO_ALT}`)
    const second = await screen.findByRole("group", { name: "2. kép" })
    expect(
      within(second).getByRole("button", { name: T.alt_missing })
    ).toBeVisible()
    const first = screen.getByRole("group", { name: "1. kép" })
    expect(within(first).getByRole("img", { name: "kép" })).toBeVisible()
    expect(within(first).queryByText(T.alt_missing)).toBeNull()

    act(() => {
      view.editor().commands.deleteRange({ from: 0, to: 1 })
    })
    expect(second).toHaveAccessibleName("1. kép")
    act(() => {
      view.editor().commands.undo()
    })
    expect(second).toHaveAccessibleName("2. kép")
  })

  it("closes the buttons that would change an image of a read-only editor", async () => {
    const view = renderEditor(NO_ALT, false)
    const badge = await screen.findByRole("button", { name: T.alt_missing })
    expect(badge).toBeDisabled()
    expect(screen.getByRole("button", { name: T.alt_edit })).toBeDisabled()
    const sizes = within(screen.getByRole("group", { name: T.sizes }))
    for (const preset of sizes.getAllByRole("button")) {
      expect(preset).toBeDisabled()
    }
    await userEvent.click(sizes.getByRole("button", { name: "700 px" }))
    expect(view.stored()).toBe(NO_ALT)
  })

  it("offers the four width presets, the image's own pressed", async () => {
    const view = renderEditor(IMAGE)
    const group = await screen.findByRole("group", { name: T.sizes })
    const presets = within(group).getAllByRole("button")
    expect(presets.map((button) => button.textContent)).toEqual([
      "175 px",
      "350 px",
      "525 px",
      "700 px",
    ])
    expect(
      within(group).getByRole("button", { name: "350 px" })
    ).toHaveAttribute("aria-pressed", "true")
    await userEvent.click(within(group).getByRole("button", { name: "700 px" }))
    expect(view.attributes().displayWidth).toBe(700)
    expect(view.stored()).toBe(
      `<p><img src="/storage/uploads/a.jpg" alt="kép" width="700" height="350" style="${LOCKED}; width: 700px"></p>`
    )
  })

  it("shows an upload that is running or failed", async () => {
    const view = renderEditor(IMAGE)
    await screen.findByRole("img", { name: "kép" })
    act(() => {
      view.editor().commands.command(({ tr }) => {
        tr.setNodeAttribute(0, "uploadState", "pending")
        return true
      })
    })
    expect(await screen.findByRole("status")).toHaveTextContent(T.uploading)
    act(() => {
      view.editor().commands.command(({ tr }) => {
        tr.setNodeAttribute(0, "uploadState", "failed")
        return true
      })
    })
    expect(await screen.findByRole("alert")).toHaveTextContent(T.upload_failed)
    // Neither is stored.
    expect(view.stored()).toBe(IMAGE)
  })

  describe("of an image without an address yet", () => {
    /** Uploads „Az udvar.png” into a new editor's text. */
    function upload(uploadImage: UploadImage) {
      const view = renderEditor("<p>ab</p>")
      act(() =>
        createUploadFiles({
          policy: CONTENT_V1_POLICY,
          notify: () => {},
          uploadImage,
        })({
          view: view.editor().view,
          files: [new File(["x"], "Az udvar.png", { type: "image/png" })],
          pos: 2,
          below: false,
        })
      )
      return view
    }

    it("names the file, takes an alt text and offers to cancel", async () => {
      const signals: AbortSignal[] = []
      const view = upload((_file, signal) => {
        signals.push(signal)
        return new Promise(() => {})
      })
      expect(await screen.findByRole("status")).toHaveTextContent(T.uploading)
      expect(screen.getByText("Az udvar.png")).toBeInTheDocument()
      // No broken picture, and no width to choose.
      expect(screen.queryByRole("img")).toBeNull()
      expect(screen.queryByRole("group", { name: T.sizes })).toBeNull()
      expect(
        screen.getByRole("button", { name: T.alt_missing })
      ).toBeInTheDocument()
      // No number yet either: no save sends it.
      expect(screen.queryByText("1. kép")).toBeNull()

      await userEvent.click(
        screen.getByRole("button", { name: T.upload_cancel })
      )
      expect(signals.map(({ aborted }) => aborted)).toEqual([true])
      // The image has gone with the button that had the focus.
      expect(view.editor().view.dom).toHaveFocus()
      expect(screen.queryByText("Az udvar.png")).toBeNull()
      expect(view.stored()).toBe("<p>ab</p>")
    })

    it("gets its number once it is stored, and moves the one after it on", async () => {
      let store: () => void = () => {}
      const view = upload(
        () =>
          new Promise((resolve) => {
            store = () =>
              resolve({ src: "/storage/uploads/b.jpg", width: 10, height: 10 })
          })
      )
      await screen.findByRole("status")
      act(() => {
        const { size } = view.editor().state.doc.content
        view.editor().commands.insertContentAt(size, NO_ALT)
      })
      const after = await screen.findByRole("group", { name: "1. kép" })
      act(() => screen.getByRole("button", { name: T.upload_cancel }).focus())
      await act(async () => store())
      await waitFor(() => expect(after).toHaveAccessibleName("2. kép"))
      const stored = screen.getByRole("group", { name: "1. kép" })
      expect(stored).toBeVisible()
      // „Feltöltés megszakítása” has gone with the upload; the focus stays
      // with the image.
      expect(
        within(stored).getByRole("button", { name: T.alt_missing })
      ).toHaveFocus()
    })

    it("says why it failed, and goes with its button", async () => {
      const view = upload(() =>
        Promise.reject(
          new ImageUploadError(
            keyMessage("errors.image_corrupt", { format: "PNG" })
          )
        )
      )
      expect(await screen.findByRole("alert")).toHaveTextContent(
        hu.errors.image_corrupt.replace("%{format}", "PNG")
      )
      expect(screen.getByText("Az udvar.png")).toBeInTheDocument()
      expect(screen.queryByRole("button", { name: T.alt_missing })).toBeNull()

      await userEvent.click(
        screen.getByRole("button", { name: T.upload_remove })
      )
      expect(screen.queryByRole("alert")).toBeNull()
      expect(view.stored()).toBe("<p>ab</p>")
      expect(view.editor().state.doc.childCount).toBe(1)
    })
  })
})
