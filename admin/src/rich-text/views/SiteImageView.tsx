/**
 * The image in the editor (editor.md §4.3 row 8): the SiteImage node's
 * React node view.
 *
 * The node view's own element is a `p` (`ReactNodeViewRenderer(…, { as:
 * "p" })`), so it renders phrasing content only: a `span` wrapper, the
 * image, and the chrome of spans and buttons; the alt dialog is portalled
 * out. The chrome carries `data-vfg-ui`, which the editor stylesheet keeps
 * apart from the content's styles (§11.2), and is not editable text. The
 * content around it stays white under the admin's dark theme, so the chrome
 * has the theme's own ground, text and font, for which its buttons are made.
 * It shows:
 *
 * - the red „Alt szöveg hiányzik” badge while the alt text is missing or
 *   blank (POS-C03); the badge and the alt button open the alt dialog;
 * - the width presets 175, 350, 525 and 700 px; the pressed one is the
 *   image's width;
 * - the state of an upload that is still running or failed (§4.3 row 13),
 *   with the file's name, and a button that cancels it or takes the failed
 *   placeholder away. Such an image has no address, so there is no picture
 *   and no width to choose yet; its alt text can be written while the file is
 *   on its way.
 *
 * The image itself is shown with the stored shape's box: block, centred,
 * at most the column's width, at its display width, and with the height of its
 * ratio before the file has loaded, as a browser gives it from the stored
 * `width` and `height`. It and the wrapper are content to the editor
 * stylesheet, whose reset takes the utility classes and those two attributes'
 * effect off them, so both are styled inline.
 */
import { useState } from "react"
import type { ReactNodeViewProps } from "@tiptap/react"
import { NodeViewWrapper } from "@tiptap/react"

import { keyMessage } from "@/api/error-envelope"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"

import { ImageAltDialog } from "../dialogs/ImageAltDialog"
import {
  imageUploadsOf,
  removePendingImage,
} from "../extensions/pending-images"
import type { SiteImageAttributes } from "../image-attributes"
import { IMAGE_WIDTH_PRESETS, isAltMissing } from "../image-attributes"

/**
 * The image's node view.
 *
 * @param props - TipTap's node view props: the node, whose attributes are
 *   {@link SiteImageAttributes}, `updateAttributes`, which the presets and
 *   the alt dialog call, and the editor and `getPos`, for the upload of an
 *   image without an address.
 */
export function SiteImageView({
  node,
  updateAttributes,
  editor,
  getPos,
}: ReactNodeViewProps) {
  const t = useT()
  const [altOpen, setAltOpen] = useState(false)
  const attributes = node.attrs as SiteImageAttributes
  const missingAlt = isAltMissing(attributes.alt)
  const { uploadState } = attributes
  const upload = imageUploadsOf(editor.state).get(attributes.localKey ?? "")
  const failure =
    upload?.end?.kind === "failed"
      ? upload.end.message
      : keyMessage("editor.image.upload_failed")
  return (
    <NodeViewWrapper as="span" style={{ display: "block" }}>
      {attributes.src === null ? null : (
        <img
          src={attributes.src}
          alt={attributes.alt ?? ""}
          data-drag-handle=""
          style={{
            display: "block",
            height: "auto",
            margin: "0 auto",
            maxWidth: "100%",
            width:
              attributes.displayWidth === null
                ? undefined
                : `${attributes.displayWidth}px`,
            aspectRatio:
              attributes.ratio === null
                ? undefined
                : `auto 1 / ${attributes.ratio}`,
          }}
        />
      )}
      <span
        data-vfg-ui=""
        contentEditable={false}
        className={cn(
          "mt-1 flex flex-wrap items-center justify-center gap-1 rounded-md bg-background p-1 font-sans text-sm text-foreground not-italic",
          uploadState === "pending" && "border border-dashed p-3",
          uploadState === "failed" && "border border-destructive p-3"
        )}
      >
        {uploadState === null || upload === undefined ? null : (
          <span className="font-medium break-all">{upload.name}</span>
        )}
        {uploadState === "pending" ? (
          <span role="status">{t("editor.image.uploading")}</span>
        ) : null}
        {uploadState === "failed" ? (
          <span role="alert" className="text-destructive">
            {failure.kind === "key"
              ? t(failure.key, failure.values)
              : failure.text}
          </span>
        ) : (
          <>
            {missingAlt ? (
              <Button
                type="button"
                size="xs"
                variant="destructive"
                onClick={() => setAltOpen(true)}
              >
                {t("editor.image.alt_missing")}
              </Button>
            ) : null}
            <Button
              type="button"
              size="xs"
              variant="outline"
              onClick={() => setAltOpen(true)}
            >
              {t("editor.image.alt_edit")}
            </Button>
          </>
        )}
        {attributes.src === null ? null : (
          <span
            role="group"
            aria-label={t("editor.image.sizes")}
            className="inline-flex gap-1"
          >
            {IMAGE_WIDTH_PRESETS.map((width) => (
              <Button
                key={width}
                type="button"
                size="xs"
                variant={
                  attributes.displayWidth === width ? "secondary" : "ghost"
                }
                aria-pressed={attributes.displayWidth === width}
                onClick={() => updateAttributes({ displayWidth: width })}
              >
                {t("editor.image.size_preset", { width })}
              </Button>
            ))}
          </span>
        )}
        {uploadState === null ? null : (
          <Button
            type="button"
            size="xs"
            variant="outline"
            onClick={() => {
              const pos = getPos()
              if (pos !== undefined) {
                removePendingImage(editor.view, pos)
              }
            }}
          >
            {t(
              uploadState === "pending"
                ? "editor.image.upload_cancel"
                : "editor.image.upload_remove"
            )}
          </Button>
        )}
      </span>
      <ImageAltDialog
        open={altOpen}
        onOpenChange={setAltOpen}
        alt={attributes.alt}
        onSave={(alt) => updateAttributes({ alt })}
      />
    </NodeViewWrapper>
  )
}
