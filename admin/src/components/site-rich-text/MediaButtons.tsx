/**
 * The toolbar's media buttons (editor.md §4.5): the image from the media
 * library, the YouTube video and the Padlet board.
 *
 * The kit's image button uploads a file as base64 into the body, which
 * content-v1 never stores (editor.md §5.4, R8); this one picks a file of the
 * media library (`MediaLibraryPicker`, editor.md §5.4 "Médiatár"), measures
 * its natural size and inserts a `SiteImage` without alternative text, whose
 * badge then asks for it. The upload tab is a later unit's. The video and
 * Padlet buttons open the dialogs of `src/rich-text/dialogs/`. An image whose
 * address the image rule refuses (a `.jfif`, editor.md §5.4) is not
 * inserted: the picker says why and offers a link to the file instead.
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
import { imageSrc } from "@/rich-text/media-src"
import { padletRules } from "@/rich-text/padlet-input"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { youtubeRules } from "@/rich-text/youtube-input"
import { MediaLibraryPicker } from "@/resources/media/MediaLibraryPicker"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"

import { ToolbarButton } from "./toolbar-button"

/** The natural size of an image. */
export interface ImageSize {
  readonly width: number
  readonly height: number
}

/**
 * Reads the natural size of an image file.
 *
 * @param src - the file's address.
 * @param document - the editor's document, which makes the probe image.
 * @returns the size; rejects when the file does not load as an image.
 */
export type MeasureImage = (
  src: string,
  document: Document
) => Promise<ImageSize>

/**
 * The browser's measure: an `img` of the editor's document that loads the
 * file. The media library sends no size (`MediaEntryResponse`).
 *
 * @param src - the file's address.
 * @param document - the document that makes the probe image.
 * @returns the natural size once the image loaded.
 */
export const measureImage: MeasureImage = (src, document) =>
  new Promise((resolve, reject) => {
    const probe = document.createElement("img")
    probe.onload = () =>
      resolve({ width: probe.naturalWidth, height: probe.naturalHeight })
    probe.onerror = () => reject(new Error(`The image ${src} did not load.`))
    probe.src = src
  })

/** The props of {@link MediaButtons}. */
export interface MediaButtonsProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the buttons are closed to the editor. */
  readonly disabled: boolean
  /** Reads an image's natural size; {@link measureImage} by default. */
  readonly measure?: MeasureImage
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
  onNotice,
}: MediaButtonsProps) {
  const t = useT()
  const [dialog, setDialog] = useState<"image" | "video" | "padlet" | null>(
    null
  )
  // The library is listed only for `manage media` (ADR 0019 §5); without it
  // the image button is not offered, as `LibraryFileInput` offers no picker.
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
        <MediaLibraryPicker
          open={dialog === "image"}
          onOpenChange={close}
          kinds={["image"]}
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
