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
 * `SiteImage` without alternative text, whose badge then asks for it, and
 * both put it after selected text, which stays. An image of the library whose
 * address the image rule refuses (a `.jfif`) is not inserted: the dialog says
 * why and offers a link to the file instead. The video and Padlet buttons open
 * the dialogs of `src/rich-text/dialogs/`.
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
import { changeEvenIfClosed } from "@/rich-text/extensions/closed-document"
import type { NotifyEditor } from "@/rich-text/extensions/editor-notice"
import type { UploadFiles } from "@/rich-text/extensions/pending-images"
import { imageSrc } from "@/rich-text/media-src"
import { padletRules } from "@/rich-text/padlet-input"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { youtubeRules } from "@/rich-text/youtube-input"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"

import { measureImage, type MeasureImage } from "./body-image"
import { ImageDialog } from "./ImageDialog"
import { applyLink, linkedText } from "./LinkPopover"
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
 * Links a library file as the toolbar's link form does (`applyLink`):
 * selected text becomes the link, a link that the cursor stands in gets the
 * file's address, and elsewhere the file's name goes in, linked. Where the
 * link form is closed, because the selection has no text to link (a selected
 * image or embed), the name goes into a paragraph after the selection.
 *
 * @param editor - the editor.
 * @param href - the file's address.
 * @param name - the file's name.
 * @returns whether the document took it.
 */
export function insertFileLink(
  editor: Editor,
  href: string,
  name: string
): boolean {
  // The question that opens the toolbar's link button (`SiteToolbar.tsx`).
  return editor.can().setLink({ href })
    ? applyLink(editor, href, name)
    : editor
        .chain()
        .focus()
        .insertContentAt(editor.state.selection.to, {
          type: "paragraph",
          content: [linkedText(name, href)],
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
  /**
   * Inserts what a dialog gave, or says why it did not go in. The body may
   * have become read only since the dialog opened, while another version of
   * it is read; and the form may have been left while an image was measured,
   * which needs no word.
   */
  const insert = (command: () => boolean) => {
    if (editor.isDestroyed) {
      return
    }
    if (!editor.isEditable) {
      onNotice("editor.media.read_only")
    } else if (!command()) {
      onNotice("editor.media.not_here")
    }
  }
  const upload = (file: File) => {
    setDialog(null)
    insert(() => {
      const { selection } = editor.state
      if (!canPlaceMedia(selection)) {
        return false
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
      return true
    })
  }
  const pick = ({ src }: MediaEntryResponse) => {
    setDialog(null)
    if (src === null) {
      return
    }
    void measure(src, editor.view.dom.ownerDocument).then(
      ({ width, height }) =>
        // Chosen before the form was closed, if it was closed meanwhile: a
        // refused save must not have cost the image.
        insert(() =>
          changeEvenIfClosed(editor, () =>
            editor
              .chain()
              .focus()
              .insertSiteImage({ src, alt: null, width, height })
              .run()
          )
        ),
      () => {
        if (!editor.isDestroyed) {
          onNotice("editor.media.unreadable")
        }
      }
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
          refuse={({ src, name }) =>
            src !== null && imageSrc(src, CONTENT_V1_POLICY.urls) === null ? (
              <div className="grid gap-2">
                <p className="text-destructive">
                  {t("editor.media.not_an_image")}
                </p>
                <Button
                  type="button"
                  variant="outline"
                  onClick={() => {
                    setDialog(null)
                    insert(() => insertFileLink(editor, src, name))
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
          insert(() =>
            editor.chain().focus().insertYoutubeEmbed(attributes).run()
          )
        }}
      />
      <PadletEmbedDialog
        open={dialog === "padlet"}
        onOpenChange={close}
        rules={PADLET_RULES}
        onInsert={(attributes) => {
          setDialog(null)
          insert(() =>
            editor.chain().focus().insertPadletEmbed(attributes).run()
          )
        }}
      />
    </>
  )
}
