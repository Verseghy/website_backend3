/**
 * „Átnevezés” and „Áthelyezés”: the buttons of a media library row and their
 * dialogs (ADR 0015 §5, "Rename, move"; parity FILE-01), for a file and for
 * a folder.
 *
 * - They are for an account that may edit the library (`manage media`),
 *   behind the `edit` gate; the server asks for the same permission.
 * - Each dialog reads, when it opens, the records that name the entry, and
 *   waits for that read before its button acts (`./MediaReferences.tsx`).
 *   While a Diáktoll issue or a partner banner uses it, the dialog says so
 *   and the button stays off. With records that only link to it, posts, menu
 *   items or events for example, the warning says „Ez a fájl N helyen
 *   szerepel.”, names them and says that no link is rewritten, and the button
 *   says „… így is”.
 * - The server owns the rules: a refusal (`media.name_taken`,
 *   `media.extension_changed`, `media.move_into_itself`, `media.fixed_folder`
 *   of the Diáktoll issues' PDF folder, …) is shown in the dialog, which
 *   keeps what was typed or browsed. The rename dialog names a file's
 *   extension beside its input before the request, as the server refuses
 *   another one.
 * - The move dialog browses the folders in its own state, as the picker
 *   does (`./MediaLibraryPicker.tsx`), from the entry's own folder, where its
 *   button waits: the entry is there already. A moved folder is shown, but
 *   cannot be opened: nothing may go into it.
 * - A finished rename or move closes the dialog with a notice, drops the
 *   folder reads that are not on screen and reads the others again, except
 *   those of the moved folder and the folders below it, whose paths are gone
 *   (`listsGoneFolder`): the tree drops them when their parent's list
 *   arrives.
 * - Both are sent at once and wait for the server, never held back until
 *   the network returns (`admin/CLAUDE.md`, "One sign-out").
 */
import {
  useMutation,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query"
import { Folder, FolderInput, FolderUp, PencilLine } from "lucide-react"
import { useDataProvider, useGetList, useNotify } from "ra-core"
import { useId, useState, type FormEvent, type ReactNode } from "react"

import type { UiMessage } from "@/api/error-envelope"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT, type MessageKey } from "@/i18n/keys"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { RequiredLabel } from "@/resources/RequiredLabel"

import { folderQuery } from "./folder-query"
import {
  MediaReferences,
  blocked,
  hasReferences,
  settled,
  useMediaReferences,
} from "./MediaReferences"
import { MEDIA_RESOURCE, UPLOADS } from "./media-handlers"
import { refusalMessage } from "./refusal-message"
import {
  extensionOf,
  isWithin,
  listsGoneFolder,
  parentFolder,
} from "./relocate-paths"

/** The notices of a finished rename and move. */
const RENAMED = "media.rename.done" satisfies MessageKey
const MOVED = "media.move.done" satisfies MessageKey

/**
 * Reads the folders again after a rename, a move or a delete, and the media
 * trash, whose list is a read of the same resource.
 *
 * @param queryClient - ra-core's query client.
 * @param oldPaths - the entries' paths before it.
 */
export function readFoldersAgain(
  queryClient: QueryClient,
  oldPaths: readonly string[]
): void {
  const queryKey = [MEDIA_RESOURCE]
  queryClient.removeQueries({ queryKey, type: "inactive" })
  void queryClient.invalidateQueries({
    queryKey,
    predicate: ({ queryKey: key }) =>
      !oldPaths.some((oldPath) => listsGoneFolder(key, oldPath)),
  })
}

/**
 * The rename or the move of one entry: what the dialog sends, and what it
 * does once the server has answered.
 *
 * @param entry - the entry.
 * @param done - the notice of a finished one.
 * @param send - the request.
 * @param onDone - closes the dialog.
 * @returns react-query's mutation.
 */
function useRelocation<Target>(
  entry: MediaEntryResponse,
  done: MessageKey,
  send: (dataProvider: AdminDataProvider, target: Target) => Promise<unknown>,
  onDone: () => void
) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  return useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: (target: Target) => send(dataProvider, target),
    onSuccess: () => {
      onDone()
      notify(done, { type: "success" })
      readFoldersAgain(queryClient, [entry.id])
    },
  })
}

/**
 * A refusal, shown in the dialog.
 *
 * @param props.id - the paragraph's id, for the input that it describes.
 * @param props.message - the refusal's message.
 * @returns the paragraph.
 */
function Refusal({
  id,
  message,
}: {
  readonly id?: string
  readonly message: UiMessage
}) {
  const t = useT()
  return (
    <p id={id} role="alert" className="text-sm break-words text-destructive">
      {message.kind === "key" ? t(message.key, message.values) : message.text}
    </p>
  )
}

/** Props of the two forms. */
interface RelocateFormProps {
  /** The entry. */
  readonly entry: MediaEntryResponse
  /** Closes the dialog once the server has answered. */
  readonly onDone: () => void
}

/**
 * The rename dialog's form, mounted anew at each opening.
 *
 * @param props - see {@link RelocateFormProps}.
 * @returns the form.
 */
function RenameForm({ entry, onDone }: RelocateFormProps) {
  const t = useT()
  const id = useId()
  const [name, setName] = useState(entry.name)
  const references = useMediaReferences(entry.id)
  const rename = useRelocation(
    entry,
    RENAMED,
    (dataProvider, newName: string) =>
      dataProvider.renameMedia(MEDIA_RESOURCE, {
        data: { path: entry.id, name: newName },
      }),
    onDone
  )
  const refusal = rename.error ? refusalMessage(rename.error) : undefined
  const extension = entry.kind === "folder" ? null : extensionOf(entry.name)
  const hintId = `${id}-hint`
  const errorId = `${id}-error`
  const describedBy = [
    extension === null ? undefined : hintId,
    refusal === undefined ? undefined : errorId,
  ]
    .filter((part) => part !== undefined)
    .join(" ")

  function submit(event: FormEvent) {
    event.preventDefault()
    rename.mutate(name)
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <div className="grid gap-2">
        <RequiredLabel htmlFor={id}>{t("media.rename.name")}</RequiredLabel>
        <Input
          id={id}
          value={name}
          autoFocus
          autoComplete="off"
          aria-required
          aria-invalid={refusal !== undefined}
          aria-describedby={describedBy === "" ? undefined : describedBy}
          onChange={(event) => setName(event.target.value)}
        />
        {extension === null ? null : (
          <p id={hintId} className="text-sm text-muted-foreground">
            {extension === undefined
              ? t("media.rename.no_extension")
              : t("media.rename.keeps_extension", { extension })}
          </p>
        )}
        {refusal === undefined ? null : (
          <Refusal id={errorId} message={refusal} />
        )}
      </div>
      <MediaReferences read={references} folder={entry.kind === "folder"} />
      <DialogFooter>
        <Button
          type="submit"
          disabled={
            rename.isPending ||
            !settled(references) ||
            blocked(references) ||
            name === entry.name
          }
        >
          {t(
            hasReferences(references) && !blocked(references)
              ? "media.rename.submit_anyway"
              : "media.rename.submit"
          )}
        </Button>
      </DialogFooter>
    </form>
  )
}

/**
 * The subfolders of the folder that the move dialog shows.
 *
 * @param props.folder - the folder shown.
 * @param props.moved - the moved entry, which cannot be opened.
 * @param props.onOpen - opens a subfolder.
 * @returns the list, with „Vissza a szülőmappába” below `uploads`.
 */
function FolderBrowser({
  folder,
  moved,
  onOpen,
}: {
  readonly folder: string
  readonly moved: MediaEntryResponse
  readonly onOpen: (folder: string) => void
}) {
  const t = useT()
  // No retry, as the folder tree reads it (FolderTree.tsx).
  const { data, error } = useGetList<MediaEntryResponse>(
    MEDIA_RESOURCE,
    folderQuery(folder),
    { retry: false }
  )
  const folders = data?.filter(({ kind }) => kind === "folder")
  const refusal = error ? refusalMessage(error) : undefined
  return (
    <div className="grid gap-2">
      {refusal === undefined ? null : <Refusal message={refusal} />}
      <ul className="max-h-[40vh] overflow-y-auto">
        {folder === UPLOADS ? null : (
          <li>
            <Button
              type="button"
              variant="ghost"
              className="w-full justify-start"
              onClick={() => onOpen(parentFolder(folder))}
            >
              <FolderUp aria-hidden />
              {t("media.move.up")}
            </Button>
          </li>
        )}
        {folders?.map(({ id, name }) => (
          <li key={id}>
            <Button
              type="button"
              variant="ghost"
              className="h-auto min-h-8 w-full justify-start text-left wrap-anywhere whitespace-normal"
              disabled={isWithin(id, moved.id)}
              onClick={() => onOpen(id)}
            >
              <Folder aria-hidden />
              {name}
            </Button>
          </li>
        ))}
      </ul>
      {folders?.length === 0 ? (
        <p className="text-sm text-muted-foreground">{t("media.move.empty")}</p>
      ) : null}
    </div>
  )
}

/**
 * The move dialog's form, mounted anew at each opening.
 *
 * @param props - see {@link RelocateFormProps}.
 * @returns the form.
 */
function MoveForm({ entry, onDone }: RelocateFormProps) {
  const t = useT()
  const current = parentFolder(entry.id)
  const [folder, setFolder] = useState(current)
  const references = useMediaReferences(entry.id)
  const move = useRelocation(
    entry,
    MOVED,
    (dataProvider, target: string) =>
      dataProvider.moveMedia(MEDIA_RESOURCE, {
        data: { path: entry.id, folder: target },
      }),
    onDone
  )
  const refusal = move.error ? refusalMessage(move.error) : undefined
  const here = folder === current

  function open(next: string) {
    setFolder(next)
    move.reset()
  }

  function submit(event: FormEvent) {
    event.preventDefault()
    move.mutate(folder)
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <p className="text-sm font-medium break-all" aria-live="polite">
        {t("media.move.folder", { path: folder })}
      </p>
      <FolderBrowser folder={folder} moved={entry} onOpen={open} />
      {here ? (
        <p className="text-sm text-muted-foreground">
          {t("media.move.same_folder")}
        </p>
      ) : null}
      {refusal === undefined ? null : <Refusal message={refusal} />}
      <MediaReferences read={references} folder={entry.kind === "folder"} />
      <DialogFooter>
        <Button
          type="submit"
          disabled={
            move.isPending ||
            !settled(references) ||
            blocked(references) ||
            here
          }
        >
          {t(
            hasReferences(references) && !blocked(references)
              ? "media.move.submit_anyway"
              : "media.move.submit"
          )}
        </Button>
      </DialogFooter>
    </form>
  )
}

/**
 * One row button and its dialog.
 *
 * @param props.entry - the row's entry.
 * @param props.icon - the button's icon.
 * @param props.label - the button's text and the dialog's title.
 * @param props.labelFor - the button's name for a screen reader.
 * @param props.description - the dialog's description, with `%{path}`.
 * @param props.Form - the dialog's form.
 * @returns the button and the dialog.
 */
function RelocateButton({
  entry,
  icon,
  label,
  labelFor,
  description,
  Form,
}: {
  readonly entry: MediaEntryResponse
  readonly icon: ReactNode
  readonly label: MessageKey
  readonly labelFor: MessageKey
  readonly description: MessageKey
  readonly Form: (props: RelocateFormProps) => ReactNode
}) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button
        type="button"
        variant="outline"
        size="sm"
        aria-label={t(labelFor, { name: entry.name })}
        onClick={() => setOpen(true)}
      >
        {icon}
        {t(label)}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t(label)}</DialogTitle>
            <DialogDescription className="break-all">
              {t(description, { path: entry.id })}
            </DialogDescription>
          </DialogHeader>
          {open ? <Form entry={entry} onDone={() => setOpen(false)} /> : null}
        </DialogContent>
      </Dialog>
    </>
  )
}

/** Props of {@link RelocateButtons}. */
export interface RelocateButtonsProps {
  /** The row's entry. */
  readonly entry: MediaEntryResponse
}

/**
 * „Átnevezés” and „Áthelyezés” of one row. The caller puts them behind the
 * `edit` gate.
 *
 * @param props - see {@link RelocateButtonsProps}.
 * @returns the two buttons.
 */
export function RelocateButtons({ entry }: RelocateButtonsProps) {
  return (
    <div className="flex flex-wrap justify-end gap-2">
      <RelocateButton
        entry={entry}
        icon={<PencilLine aria-hidden />}
        label="media.rename.open"
        labelFor="media.rename.open_for"
        description="media.rename.description"
        Form={RenameForm}
      />
      <RelocateButton
        entry={entry}
        icon={<FolderInput aria-hidden />}
        label="media.move.open"
        labelFor="media.move.open_for"
        description="media.move.description"
        Form={MoveForm}
      />
    </div>
  )
}
