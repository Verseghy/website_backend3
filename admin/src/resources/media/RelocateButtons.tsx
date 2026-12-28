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
 *   keeps what was typed or browsed. A refused name or folder looks refused
 *   only while the dialog holds it (`use-refusal.ts`). The rename dialog names
 *   a file's extension beside its input before the request, as the server
 *   refuses another one. A dialog that was closed before the answer still
 *   tells it in a notice.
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
 *   the network returns (`admin/CLAUDE.md`, "One sign-out"), and once for one
 *   press (`src/resources/use-press-once.ts`): the server refuses a second one,
 *   because the entry has left its path.
 */
import {
  useMutation,
  useQueryClient,
  type QueryClient,
} from "@tanstack/react-query"
import { Folder, FolderInput, FolderUp, PencilLine } from "lucide-react"
import { useDataProvider, useGetList, useNotify } from "ra-core"
import { useId, useRef, useState, type FormEvent, type ReactNode } from "react"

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
import { usePressOnce } from "@/resources/use-press-once"

import { folderQuery } from "./folder-query"
import {
  MediaReferences,
  blocked,
  hasReferences,
  settled,
  useMediaReferences,
} from "./MediaReferences"
import { MEDIA_RESOURCE, UPLOADS } from "./media-handlers"
import { Refusal } from "./Refusal"
import { refusalMessage } from "./refusal-message"
import {
  extensionOf,
  isWithin,
  listsGoneFolder,
  parentFolder,
} from "./relocate-paths"
import { useRefusal } from "./use-refusal"

/** The notices of a finished rename and move. */
const RENAMED = "media.rename.done" satisfies MessageKey
const MOVED = "media.move.done" satisfies MessageKey

/**
 * Reads the folders again after a rename, a move, a delete or a new folder, and
 * the media trash, whose list is a read of the same resource.
 *
 * @param queryClient - ra-core's query client.
 * @param oldPaths - the paths that entries had before it and may have left.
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

/** What a press sends. */
interface Sent {
  /** The new name or folder. */
  readonly target: string
  /** What a refusal calls it if it was changed since. */
  readonly label: string
}

/** What {@link useRelocation} needs to know. */
interface Relocation {
  /** The entry. */
  readonly entry: MediaEntryResponse
  /** The request's member that the dialog asks for. */
  readonly field: "name" | "folder"
  /** What the dialog holds for it now. */
  readonly target: string
  /** What a refusal calls the target if it was changed since. */
  readonly label: string
  /** The notice of a finished one. */
  readonly done: MessageKey
  /** The request with the new name or folder. */
  readonly request: (
    dataProvider: AdminDataProvider,
    target: string
  ) => Promise<{ readonly data: Partial<MediaEntryResponse> }>
  /** Closes the dialog. */
  readonly onDone: () => void
}

/**
 * The rename or the move of one entry: what the dialog sends, and what it
 * does once the server has answered.
 *
 * @param relocation - see {@link Relocation}.
 * @returns what sends the target, whether one is under way, and where the
 *   refusal of the last one is shown (`use-refusal.ts`).
 */
function useRelocation({
  entry,
  field,
  target,
  label,
  done,
  request,
  onDone,
}: Relocation) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const { isClosed, press } = usePressOnce()
  const { atInput, above, forget, take } = useRefusal(field, target)
  const { mutate } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: ({ target: sent }: Sent) => request(dataProvider, sent),
    onSuccess: ({ data }) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      if (data.id === undefined) {
        return
      }
      onDone()
      notify(done, { type: "success" })
      readFoldersAgain(queryClient, [entry.id])
    },
    // Not in the call of `mutate`, whose callbacks react-query drops with the
    // dialog.
    onError: (error, sent) => {
      take(error, sent.target, sent.label)
    },
  })
  return {
    isPending: isClosed,
    atInput,
    above,
    send: () => {
      press((end) => {
        forget()
        mutate(
          { target, label },
          {
            onSettled: (_answer, error) => {
              end(error)
            },
          }
        )
      })
    },
  }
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
  const { isPending, atInput, above, send } = useRelocation({
    entry,
    field: "name",
    target: name,
    label: t("media.rename.name"),
    done: RENAMED,
    request: (dataProvider, newName) =>
      dataProvider.renameMedia(MEDIA_RESOURCE, {
        data: { path: entry.id, name: newName },
      }),
    onDone,
  })
  const extension = entry.kind === "folder" ? null : extensionOf(entry.name)
  const hintId = `${id}-hint`
  const errorId = `${id}-error`
  const describedBy = [
    extension === null ? undefined : hintId,
    atInput === undefined ? undefined : errorId,
  ]
    .filter((part) => part !== undefined)
    .join(" ")

  function submit(event: FormEvent) {
    event.preventDefault()
    send()
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <Refusal message={above} />
      <div className="grid gap-2">
        <RequiredLabel htmlFor={id}>{t("media.rename.name")}</RequiredLabel>
        <Input
          id={id}
          value={name}
          autoFocus
          autoComplete="off"
          aria-required
          aria-invalid={atInput !== undefined}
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
        <Refusal id={errorId} message={atInput} />
      </div>
      <MediaReferences read={references} folder={entry.kind === "folder"} />
      <DialogFooter>
        <Button
          type="submit"
          disabled={
            isPending ||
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
      <Refusal message={refusal} />
      <ul className="max-h-[40vh] overflow-y-auto in-data-scrolls:max-h-none">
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
  const pathLine = useRef<HTMLParagraphElement>(null)
  const references = useMediaReferences(entry.id)
  const { isPending, atInput, above, send } = useRelocation({
    entry,
    field: "folder",
    target: folder,
    // By its path: no input has a name here, and a reason that says „this
    // folder” comes while the dialog shows another one.
    label: folder,
    done: MOVED,
    request: (dataProvider, newFolder) =>
      dataProvider.moveMedia(MEDIA_RESOURCE, {
        data: { path: entry.id, folder: newFolder },
      }),
    onDone,
  })
  const here = folder === current

  function openFolder(next: string) {
    setFolder(next)
    // In a low window the whole dialog scrolls: the new folder starts here.
    pathLine.current?.scrollIntoView({ block: "nearest" })
  }

  function submit(event: FormEvent) {
    event.preventDefault()
    send()
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <p
        ref={pathLine}
        className="text-sm font-medium break-all"
        aria-live="polite"
      >
        {t("media.move.folder", { path: folder })}
      </p>
      <FolderBrowser folder={folder} moved={entry} onOpen={openFolder} />
      {here ? (
        <p className="text-sm text-muted-foreground">
          {t("media.move.same_folder")}
        </p>
      ) : null}
      {/* One place for both: there is no input here to blame. */}
      <Refusal message={atInput ?? above} />
      <MediaReferences read={references} folder={entry.kind === "folder"} />
      <DialogFooter>
        <Button
          type="submit"
          disabled={
            isPending || !settled(references) || blocked(references) || here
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
