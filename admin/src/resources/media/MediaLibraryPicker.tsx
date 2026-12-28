/**
 * The media library as a dialog that picks one file (ADR 0015 §5; parity
 * FILE-02), for the rich-text editor, the partner banners and the Diáktoll
 * issues.
 *
 * The caller says which kinds can be picked and gets the whole entry: content
 * links to its `src`, the root-relative `/storage/uploads/…`. The dialog
 * browses in its own state, so the page's address stays the caller's. It
 * reads folders with the same query as the „Médiatár” screen, and needs the
 * same permission, `manage media`.
 */
import { FileText, Folder, FolderUp } from "lucide-react"
import { useGetList } from "ra-core"
import { useRef, useState, type ReactElement } from "react"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaKind } from "@/bindings/MediaKind"
import { repeatsEnter } from "@/components/popup-focus/popup-focus"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { useT } from "@/i18n/keys"

import { folderQuery } from "./folder-query"
import { formatSize } from "./media-format"
import { MEDIA_RESOURCE, UPLOADS } from "./media-handlers"
import { refusalMessage } from "./refusal-message"

/** Props of {@link MediaLibraryPicker}. */
export interface MediaLibraryPickerProps {
  /** Whether the dialog is open. */
  readonly open: boolean
  /** Called with `false` when the dialog closes, also after a pick. */
  readonly onOpenChange: (open: boolean) => void
  /** The kinds of file that can be picked; the others are not shown. */
  readonly kinds: readonly Exclude<MediaKind, "folder">[]
  /** Called with the picked file. */
  readonly onPick: (file: MediaEntryResponse) => void
  /**
   * Judges a chosen file, for a caller that cannot take every file of its
   * kinds: the editor shows no `.jfif` as an image and offers a link instead
   * (editor.md §5.4). What it returns is shown in the dialog, which stays
   * open, in place of the pick; `undefined` lets the file be picked.
   */
  readonly refuse?: (file: MediaEntryResponse) => ReactElement | undefined
  /** The folder it opens on; by default `uploads`. */
  readonly initialFolder?: string
}

/**
 * The library inside a dialog: one folder's content, for the picker and for
 * the dialog of the body editor's image button, where it is one of two tabs
 * (`src/components/site-rich-text/ImageDialog.tsx`). Mounted anew at each
 * opening, so it starts at `initialFolder`.
 *
 * @param props - the picker's, without those of the dialog.
 * @returns the current folder's path, subfolders and files of `kinds`.
 */
export function MediaLibraryBrowser({
  kinds,
  onPick,
  refuse,
  initialFolder = UPLOADS,
}: Omit<MediaLibraryPickerProps, "open" | "onOpenChange">) {
  const t = useT()
  const [path, setPath] = useState(initialFolder)
  const [refused, setRefused] = useState<ReactElement>()
  const pathLine = useRef<HTMLParagraphElement>(null)
  const openFolder = (folder: string) => {
    setPath(folder)
    setRefused(undefined)
    // In a low window the whole dialog scrolls: the new folder starts here.
    pathLine.current?.scrollIntoView({ block: "nearest" })
  }
  const choose = (file: MediaEntryResponse) => {
    const reason = refuse?.(file)
    setRefused(reason)
    if (reason === undefined) {
      onPick(file)
    }
  }
  // No retry, as the folder tree reads it (FolderTree.tsx).
  const { data, error } = useGetList<MediaEntryResponse>(
    MEDIA_RESOURCE,
    folderQuery(path),
    { retry: false }
  )
  const shown: readonly MediaKind[] = ["folder", ...kinds]
  const entries = data?.filter(({ kind }) => shown.includes(kind))
  const refusal = error ? refusalMessage(error) : undefined
  return (
    <>
      <DialogDescription ref={pathLine} className="break-all">
        {t("media.picker.folder", { path })}
      </DialogDescription>
      {refusal === undefined ? null : (
        <p role="alert" className="text-destructive">
          {refusal.kind === "key"
            ? t(refusal.key, refusal.values)
            : refusal.text}
        </p>
      )}
      {refused === undefined ? null : <div role="alert">{refused}</div>}
      <ul className="max-h-[60vh] overflow-y-auto in-data-scrolls:max-h-none">
        {path === UPLOADS ? null : (
          <li>
            <Button
              type="button"
              variant="ghost"
              className="w-full justify-start"
              onClick={() => openFolder(path.slice(0, path.lastIndexOf("/")))}
            >
              <FolderUp aria-hidden />
              {t("media.picker.up")}
            </Button>
          </li>
        )}
        {entries?.map((entry) => (
          <li key={entry.id}>
            <Button
              type="button"
              variant="ghost"
              className="h-auto min-h-8 w-full justify-start text-left wrap-anywhere whitespace-normal"
              onClick={() =>
                entry.kind === "folder" ? openFolder(entry.id) : choose(entry)
              }
            >
              {entry.kind === "folder" ? (
                <Folder aria-hidden />
              ) : entry.kind === "image" && entry.src !== null ? (
                // The name beside it says what it is.
                <img
                  src={entry.src}
                  alt=""
                  loading="lazy"
                  className="size-10 shrink-0 rounded-sm border object-cover"
                />
              ) : (
                <FileText aria-hidden />
              )}
              <span className="grow">{entry.name}</span>
              {entry.size === null ? null : (
                <span className="shrink-0 text-muted-foreground">
                  {formatSize(entry.size)}
                </span>
              )}
            </Button>
          </li>
        ))}
      </ul>
      {entries?.length === 0 ? (
        <p className="text-muted-foreground">{t("media.picker.empty")}</p>
      ) : null}
    </>
  )
}

/**
 * The dialog.
 *
 * @param props - see {@link MediaLibraryPickerProps}.
 * @returns the dialog, which closes itself after a pick.
 */
export function MediaLibraryPicker({
  open,
  onOpenChange,
  onPick,
  ...body
}: MediaLibraryPickerProps) {
  const t = useT()
  return (
    <Dialog open={open} onOpenChange={(next) => onOpenChange(next)}>
      <DialogContent
        className="sm:max-w-xl"
        onKeyDown={(event) => {
          // The Enter that opened the dialog is still down: it picks nothing.
          if (repeatsEnter(event)) {
            event.preventDefault()
          }
        }}
      >
        <DialogHeader>
          <DialogTitle>{t("media.picker.title")}</DialogTitle>
        </DialogHeader>
        {open ? (
          <MediaLibraryBrowser
            {...body}
            onPick={(file) => {
              onOpenChange(false)
              onPick(file)
            }}
          />
        ) : null}
      </DialogContent>
    </Dialog>
  )
}
