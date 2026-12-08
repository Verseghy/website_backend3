/**
 * „Feltöltés” and the drop target of the media library (ADR 0015 §5,
 * "Upload"). Both hand the chosen files to `useUploads`.
 */
import { Upload } from "lucide-react"
import { useEffect, useEffectEvent, useRef, useState } from "react"

import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"

import { UPLOAD_ACCEPT } from "./upload-rules"

/** Props of {@link UploadButton} and {@link UploadDropTarget}. */
export interface UploadSourceProps {
  /** Called with the files that the editor chose or dropped. */
  readonly onFiles: (files: readonly File[]) => void
}

/**
 * The button that opens the browser's file dialog, for one or more files.
 *
 * @param props - see {@link UploadSourceProps}.
 * @returns the button and its hidden input.
 */
export function UploadButton({ onFiles }: UploadSourceProps) {
  const t = useT()
  const input = useRef<HTMLInputElement>(null)
  return (
    <>
      <Button type="button" onClick={() => input.current?.click()}>
        <Upload aria-hidden />
        {t("media.upload.open")}
      </Button>
      <input
        ref={input}
        type="file"
        multiple
        hidden
        accept={UPLOAD_ACCEPT}
        aria-label={t("media.upload.input")}
        onChange={({ target }) => {
          onFiles([...(target.files ?? [])])
          // So that choosing the same file again is a change again.
          target.value = ""
        }}
      />
    </>
  )
}

/**
 * Takes files dropped anywhere on the page, and says so. The whole window
 * listens: a browser opens a file that is dropped beside a smaller target,
 * and so leaves the admin.
 *
 * @param props - see {@link UploadSourceProps}.
 * @returns the hint, highlighted while files are dragged over the page.
 */
export function UploadDropTarget({ onFiles }: UploadSourceProps) {
  const t = useT()
  const [dragging, setDragging] = useState(false)
  const drop = useEffectEvent(onFiles)

  useEffect(() => {
    const listeners = new AbortController()
    const { signal } = listeners
    // Text or a link dragged on the page stays the browser's.
    const ifFiles = (handle: (event: DragEvent) => void) => {
      return (event: DragEvent) => {
        if (event.dataTransfer?.types.includes("Files") === true) {
          event.preventDefault()
          handle(event)
        }
      }
    }
    window.addEventListener(
      "dragover",
      ifFiles(() => setDragging(true)),
      { signal }
    )
    window.addEventListener(
      "dragleave",
      (event) => {
        // Only when the pointer leaves the window, not one of its elements.
        if (event.relatedTarget === null) {
          setDragging(false)
        }
      },
      { signal }
    )
    window.addEventListener(
      "drop",
      ifFiles((event) => {
        setDragging(false)
        drop([...(event.dataTransfer?.files ?? [])])
      }),
      { signal }
    )
    return () => listeners.abort()
  }, [])

  return (
    <p
      data-dragging={dragging}
      className="rounded-md border border-dashed p-3 text-sm text-muted-foreground data-[dragging=true]:border-primary data-[dragging=true]:bg-accent data-[dragging=true]:text-accent-foreground"
    >
      {t(dragging ? "media.upload.drop" : "media.upload.hint")}
    </p>
  )
}
