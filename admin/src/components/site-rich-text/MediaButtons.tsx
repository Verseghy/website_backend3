/**
 * The toolbar's media buttons (editor.md §4.5): the image, the YouTube video
 * and the Padlet board.
 *
 * The kit's image button uploads a file as base64 into the body, which
 * content-v1 never stores (editor.md §5.4, R8). This one opens a dialog with
 * two tabs (`ImageDialog.tsx`): a file from the disk goes to the editor's
 * upload path, the one of the files dropped into the text
 * (`src/rich-text/extensions/pending-images.ts`), and a file of the media
 * library is measured and inserted with its own address. Both give a
 * `SiteImage` without alternative text, whose badge then asks for it. An
 * image of the library whose address the image rule refuses (a `.jfif`) is
 * not inserted: the dialog says why and offers a link to the file instead.
 * The video and Padlet buttons open the dialogs of `src/rich-text/dialogs/`.
 */
import type { Editor } from "@tiptap/core"
import { Image, Presentation, SquarePlay } from "lucide-react"
import { useCanAccess } from "ra-core"
import { useState } from "react"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { PadletEmbedDialog } from "@/rich-text/dialogs/PadletEmbedDialog"
import { YoutubeEmbedDialog } from "@/rich-text/dialogs/YoutubeEmbedDialog"
import { canPlaceMedia } from "@/rich-text/extensions/embed-frame"
import type { NotifyEditor } from "@/rich-text/extensions/editor-notice"
import type { UploadFiles } from "@/rich-text/extensions/pending-images"
import { imageSrc } from "@/rich-text/media-src"
import { padletRules } from "@/rich-text/padlet-input"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { youtubeRules } from "@/rich-text/youtube-input"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"

import { measureImage, type MeasureImage } from "./body-image"
import { ImageDialog } from "./ImageDialog"
import { ToolbarButton } from "./toolbar-button"

/** The props of {@link MediaButtons}. */
export interface MediaButtonsProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the buttons are closed to the editor. */
  readonly disabled: boolean
  /** Reads an image's natural size; `measureImage` by default. */
  readonly measure?: MeasureImage
  /**
   * The editor's upload path, the one its extensions have; left out for a
   * record that was never saved.
   */
  readonly uploadFiles?: UploadFiles
  /** Shows a notice by its `editor.*` key, such as an image that did not load. */
  readonly onNotice: NotifyEditor
}

/** The policy's YouTube and Padlet rules, read once. */
const YOUTUBE_RULES = youtubeRules(CONTENT_V1_POLICY)
const PADLET_RULES = padletRules(CONTENT_V1_POLICY)

/**
 * Inserts a link to a library file in place of the selection: the file's
 * name, linked to its address.
 *
 * @param editor - the editor.
 * @param file - the library entry.
 */
export function insertFileLink(editor: Editor, file: MediaEntryResponse): void {
  editor
    .chain()
    .focus()
    .insertContent({
      type: "text",
      text: file.name,
      marks: [{ type: "link", attrs: { href: file.src ?? "" } }],
    })
    .run()
}

/**
 * The three buttons and their dialogs.
 *
 * @param props - see {@link MediaButtonsProps}.
 * @returns the buttons.
 */
export function MediaButtons({
  editor,
  disabled,
  measure = measureImage,
  uploadFiles,
  onNotice,
}: MediaButtonsProps) {
  const t = useT()
  const [dialog, setDialog] = useState<"image" | "video" | "padlet" | null>(
    null
  )
  // The library is listed only for `manage media` (ADR 0019 §5), which an
  // upload asks for too (editor.md §10.1); without it the image button is
  // not offered, as `LibraryFileInput` offers no picker.
  const { canAccess: mayPick } = useCanAccess({
    resource: MEDIA_RESOURCE,
    action: "list",
  })
  // Media go only into a block of their own (editor.md §4.2), so
  // the buttons are closed in a cell, a list item, a quote or a heading.
  const closed = disabled || !canPlaceMedia(editor.state.selection)
  const close = (open: boolean) => {
    if (!open) {
      setDialog(null)
    }
  }
  const upload = (file: File) => {
    setDialog(null)
    const { selection } = editor.state
    if (!canPlaceMedia(selection)) {
      onNotice("editor.media.not_here")
      return
    }
    editor.commands.focus()
    // After selected text, not in its place: a failed upload must not have
    // cost any.
    uploadFiles?.({
      view: editor.view,
      files: [file],
      pos: selection.to,
      below: false,
    })
  }
  const pick = (file: MediaEntryResponse) => {
    setDialog(null)
    const src = file.src
    if (src === null) {
      return
    }
    void measure(src, editor.view.dom.ownerDocument).then(
      ({ width, height }) => {
        const inserted =
          !editor.isDestroyed &&
          editor
            .chain()
            .focus()
            .insertSiteImage({ src, alt: null, width, height })
            .run()
        if (!inserted) {
          onNotice("editor.media.not_here")
        }
      },
      () => onNotice("editor.media.unreadable")
    )
  }
  return (
    <>
      {mayPick === true ? (
        <ToolbarButton
          label={t("editor.toolbar.image")}
          disabled={closed}
          onClick={() => setDialog("image")}
        >
          <Image />
        </ToolbarButton>
      ) : null}
      <ToolbarButton
        label={t("editor.toolbar.video")}
        disabled={closed}
        onClick={() => setDialog("video")}
      >
        <SquarePlay />
      </ToolbarButton>
      <ToolbarButton
        label={t("editor.toolbar.padlet")}
        disabled={closed}
        onClick={() => setDialog("padlet")}
      >
        <Presentation />
      </ToolbarButton>
      {mayPick === true ? (
        <ImageDialog
          open={dialog === "image"}
          onOpenChange={close}
          onUpload={uploadFiles === undefined ? undefined : upload}
          onPick={pick}
          refuse={(file) =>
            file.src === null ||
            imageSrc(file.src, CONTENT_V1_POLICY.urls) === null ? (
              <div className="grid gap-2">
                <p className="text-destructive">
                  {t("editor.media.not_an_image")}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    setDialog(null)
                    insertFileLink(editor, file)
                  }}
                >
                  {t("editor.media.insert_link")}
                </Button>
              </div>
            ) : undefined
          }
        />
      ) : null}
      <YoutubeEmbedDialog
        open={dialog === "video"}
        onOpenChange={close}
        rules={YOUTUBE_RULES}
        onInsert={(attributes) => {
          setDialog(null)
          if (!editor.chain().focus().insertYoutubeEmbed(attributes).run()) {
            onNotice("editor.media.not_here")
          }
        }}
      />
      <PadletEmbedDialog
        open={dialog === "padlet"}
        onOpenChange={close}
        rules={PADLET_RULES}
        onInsert={(attributes) => {
          setDialog(null)
          if (!editor.chain().focus().insertPadletEmbed(attributes).run()) {
            onNotice("editor.media.not_here")
          }
        }}
      />
    </>
  )
}
