/**
 * The dialog of the toolbar's image button (editor.md §4.5, §5.4): the tab
 * „Feltöltés” takes an image from the disk, and the tab „Médiatár” one that
 * the media library has already (`MediaLibraryBrowser`; ADR 0015 §5).
 *
 * A file that is no JPEG, PNG, GIF or WebP image, or is too large, is refused
 * here and never sent; the dialog stays open and says why. An accepted one
 * closes the dialog, and its placeholder in the text shows how the upload
 * goes, so the staff member can write on meanwhile.
 *
 * An upload needs a folder, which is named after the record, so without a
 * saved record (`onUpload` left out) the tab only says when it opens. The
 * media library works at once. Each tab describes the dialog with its own
 * text.
 */
import { Tabs } from "@base-ui/react/tabs"
import { Upload } from "lucide-react"
import { useRef, useState, type ReactElement } from "react"

import { keyMessage, type UiMessage } from "@/api/error-envelope"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { useT } from "@/i18n/keys"
import { MediaLibraryBrowser } from "@/resources/media/MediaLibraryPicker"

import { BODY_IMAGE_ACCEPT, bodyImageProblem } from "./body-image"

/** The props of {@link ImageDialog}. */
export interface ImageDialogProps {
  /** Whether the dialog is open. */
  readonly open: boolean
  /** Called with `false` when the staff member closes the dialog. */
  readonly onOpenChange: (open: boolean) => void
  /**
   * Called with a file that passed the checks; left out for a record that was
   * never saved, whose images have no folder yet.
   */
  readonly onUpload?: (file: File) => void
  /** Called with the picked file of the media library. */
  readonly onPick: (file: MediaEntryResponse) => void
  /** Judges a file of the library; see `MediaLibraryPickerProps.refuse`. */
  readonly refuse: (file: MediaEntryResponse) => ReactElement | undefined
}

/**
 * The upload tab of a saved record.
 *
 * @param props - `onUpload`: called with a file that passed the checks.
 * @returns the button that opens the browser's file dialog, and why the last
 *   chosen file was refused.
 */
function UploadTab({ onUpload }: { readonly onUpload: (file: File) => void }) {
  const t = useT()
  const input = useRef<HTMLInputElement>(null)
  const [problem, setProblem] = useState<UiMessage>()
  const take = async (file: File) => {
    setProblem(undefined)
    const refused = await bodyImageProblem(file).catch(() =>
      // The browser could not read it: the file has gone, or is a folder.
      keyMessage("editor.image.upload_failed")
    )
    if (refused === undefined) {
      onUpload(file)
    } else {
      setProblem(refused)
    }
  }
  return (
    <>
      <DialogDescription>{t("editor.image.upload_hint")}</DialogDescription>
      <Button
        type="button"
        className="justify-self-start"
        onClick={() => input.current?.click()}
      >
        <Upload aria-hidden />
        {t("editor.image.choose_file")}
      </Button>
      <input
        ref={input}
        type="file"
        hidden
        accept={BODY_IMAGE_ACCEPT}
        aria-label={t("editor.image.choose_file")}
        onChange={({ target }) => {
          const file = target.files?.[0]
          // So that choosing the same file again is a change again.
          target.value = ""
          if (file !== undefined) {
            void take(file)
          }
        }}
      />
      {problem === undefined ? null : (
        <p role="alert" className="text-destructive">
          {problem.kind === "key"
            ? t(problem.key, problem.values)
            : problem.text}
        </p>
      )}
    </>
  )
}

/** The look of a tab, as in `src/resources/FormTabs.tsx`. */
const TAB_CLASS =
  "-mb-px border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 data-active:border-primary data-active:text-foreground"

/**
 * The dialog.
 *
 * @param props - see {@link ImageDialogProps}.
 * @returns the dialog; its caller closes it after an upload or a pick.
 */
export function ImageDialog({
  open,
  onOpenChange,
  onUpload,
  onPick,
  refuse,
}: ImageDialogProps) {
  const t = useT()
  return (
    <Dialog open={open} onOpenChange={(next) => onOpenChange(next)}>
      <DialogContent className="sm:max-w-xl">
        <DialogHeader>
          <DialogTitle>{t("editor.image.dialog_title")}</DialogTitle>
        </DialogHeader>
        <Tabs.Root
          defaultValue={onUpload === undefined ? "library" : "upload"}
          className="grid min-w-0 gap-4"
        >
          <Tabs.List
            aria-label={t("editor.image.dialog_title")}
            className="flex gap-1 border-b"
          >
            <Tabs.Tab value="upload" className={TAB_CLASS}>
              {t("editor.image.tab_upload")}
            </Tabs.Tab>
            <Tabs.Tab value="library" className={TAB_CLASS}>
              {t("editor.image.tab_library")}
            </Tabs.Tab>
          </Tabs.List>
          <Tabs.Panel value="upload" className="grid gap-3 outline-none">
            {onUpload === undefined ? (
              <DialogDescription>
                {t("editor.image.after_first_save")}
              </DialogDescription>
            ) : (
              <UploadTab onUpload={onUpload} />
            )}
          </Tabs.Panel>
          <Tabs.Panel value="library" className="grid gap-4 outline-none">
            <MediaLibraryBrowser
              kinds={["image"]}
              onPick={onPick}
              refuse={refuse}
            />
          </Tabs.Panel>
        </Tabs.Root>
      </DialogContent>
    </Dialog>
  )
}
