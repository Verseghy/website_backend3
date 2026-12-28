/**
 * „Törlés” of the media library (ADR 0111, ADR 0110; parity FILE-01,
 * NEW-05): of one row, and of the ticked rows of a folder, files and folders
 * alike.
 *
 * - The entries go to the media trash, „Lomtár”, a folder whole, from where
 *   they can come back; nothing is copied, and nothing is deleted for good
 *   (`./MediaTrash.tsx` shows them).
 * - Each dialog reads, when it opens, the records that name an entry, as the
 *   rename's and the move's do (`./MediaReferences.tsx`), and waits for the
 *   reads before its button acts. An entry that a Diáktoll issue or a partner
 *   banner names stays, by the server's rule: the dialog of one says so and
 *   its button stays off, and the dialog of several names those entries with
 *   their records and deletes the others. With records that only link to an
 *   entry, posts, menu items or events for example, it says so and that no
 *   link is rewritten, and the button says „Törlés így is”: pressing it is
 *   the confirmation. A read that fails says so and leaves the delete
 *   possible: the server decides.
 * - The delete of several entries asks one question with their number, reads
 *   the records of all of them in one request, and sends one request; the
 *   server takes each path on its own (ADR 0110). An entry that is gone by
 *   the time of the read has no records: the dialog says that not everything
 *   could be read, and still tells what it knows of the others. The delete's
 *   notice is the bulk delete's of every list (`DeleteSelectedButton.tsx`,
 *   ADR 0056): what moved, with one „Visszavonás”, which restores those items
 *   by their trash ids, the last one first, and each refused path with its
 *   reason, such as the Diáktoll issues' PDF folder, which stays.
 * - The server takes at most {@link MAX_DELETE_PATHS} paths, and a folder is
 *   listed whole, so with more ticked rows the toolbar says so instead of
 *   offering the button.
 * - Both are behind the `delete` gate (`manage media`); the server asks for
 *   the same permission. They are sent at once and wait for the server, never
 *   held back until the network returns (`admin/CLAUDE.md`, "One sign-out").
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { Trash } from "lucide-react"
import { useDataProvider } from "ra-core"
import { useState, type FormEvent } from "react"

import { ResourceAccessGate } from "@/auth/access-buttons"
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
import type { AdminDataProvider } from "@/data-provider/data-provider"
import type {
  MediaDeleteOutcome,
  MediaReferencesOutcome,
} from "@/data-provider/media-methods"
import { useT } from "@/i18n/keys"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { showBulkDeleteOutcome } from "@/resources/trash/DeleteSelectedButton"
import { readListsAgain } from "@/resources/trash/trash-cache"
import type { BulkTrashOutcome } from "@/resources/trash/use-bulk-trash-step"
import { usePressOnce } from "@/resources/use-press-once"

import {
  MEDIA_REFERENCES_QUERY,
  MediaReferences,
  blocked,
  blockingReferences,
  hasReferences,
  settled,
  useMediaReferences,
  useReferenceName,
  type ReferencesRead,
} from "./MediaReferences"
import { MEDIA_RESOURCE } from "./media-handlers"
import { readFoldersAgain } from "./RelocateButtons"

/**
 * The most paths that one delete takes: the server's limit of a bulk step
 * (`domain::trash::MAX_STEP_RECORDS`).
 */
export const MAX_DELETE_PATHS = 100

/** The look of a button that removes something, as the kit's delete has. */
const DESTRUCTIVE =
  "cursor-pointer hover:bg-destructive/10! text-destructive! border-destructive! focus-visible:ring-destructive/20 dark:focus-visible:ring-destructive/40"

/**
 * Splits what the server did with the paths into what moved and what was
 * refused, as the bulk delete's notice takes them.
 *
 * A moved entry is named by its former path, and restored by its trash id. A
 * refused one has no trash id; its path names it, and its place in the
 * request keeps it apart from the others in the notice.
 *
 * @param outcomes - one per path, in the request's order.
 * @returns the moved and the refused entries, each in that order.
 */
export function deleteOutcome(
  outcomes: readonly MediaDeleteOutcome[]
): BulkTrashOutcome {
  return {
    done: outcomes.flatMap(({ path, id }) =>
      id === null
        ? []
        : [{ resource: MEDIA_RESOURCE, recordId: id, label: path }]
    ),
    refused: outcomes.flatMap(({ path, refusal }, index) =>
      refusal === null
        ? []
        : [
            {
              row: {
                resource: MEDIA_RESOURCE,
                recordId: -(index + 1),
                label: path,
              },
              refusal,
            },
          ]
    ),
  }
}

/**
 * The delete of some entries: what the dialog sends, and what it does once
 * the server has answered.
 *
 * @param paths - the entries' paths, 1 to {@link MAX_DELETE_PATHS}.
 * @param onDone - closes the dialog.
 * @returns what sends it, and whether it is under way.
 */
function useMediaDelete(paths: readonly string[], onDone: () => void) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notifyRejection = useNotifyRejection()
  const { isClosed, press } = usePressOnce()
  const { mutate } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: () => dataProvider.deleteMedia(MEDIA_RESOURCE, { paths }),
    onSuccess: ({ data }) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      if (!Array.isArray(data)) {
        return
      }
      onDone()
      const outcome = deleteOutcome(data)
      // A deleted folder's list would answer `404`: it is not read again.
      readFoldersAgain(
        queryClient,
        outcome.done.map(({ label }) => label ?? "")
      )
      // The global trash lists the items too.
      void readListsAgain(queryClient, [])
      showBulkDeleteOutcome(MEDIA_RESOURCE, outcome)
    },
    onError: (error) => {
      notifyRejection(error)
      // A request that failed half-way may have moved its first entries.
      readFoldersAgain(queryClient, paths)
      void readListsAgain(queryClient, [])
    },
  })
  return {
    isPending: isClosed,
    send: () => {
      press((end) => {
        mutate(undefined, {
          onSettled: (_answer, error) => {
            end(error)
          },
        })
      })
    },
  }
}

/**
 * An entry's share of the read of several entries.
 *
 * @param failed - whether the whole read failed.
 * @param outcomes - what it answered: one outcome per entry, `null` after a
 *   sign-out, or `undefined` while it is open or when it failed.
 * @param index - the entry's place in the question.
 * @returns the entry's own read: failed too when the server refused this
 *   entry alone, because somebody else has deleted it for example.
 */
function readOfEntry(
  failed: boolean,
  outcomes: readonly MediaReferencesOutcome[] | null | undefined,
  index: number
): ReferencesRead {
  if (outcomes === null || outcomes === undefined) {
    return { isError: failed, data: outcomes }
  }
  const { references, refusal } = outcomes[index]
  return {
    isError: failed || refusal !== null,
    data: references ?? undefined,
  }
}

/**
 * Reads the places of several entries in one request, once for each opening
 * of the dialog, as {@link useMediaReferences} reads one entry's.
 *
 * @param paths - the entries' paths, 1 to {@link MAX_DELETE_PATHS}.
 * @returns one read per path, in their order.
 */
function useManyMediaReferences(paths: readonly string[]): ReferencesRead[] {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const { isError, data } = useQuery({
    queryKey: [MEDIA_REFERENCES_QUERY, paths] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getManyMediaReferences(
        MEDIA_RESOURCE,
        { paths, signal }
      )
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return Array.isArray(data) ? data : null
    },
    // As for one entry (`useMediaReferences`).
    gcTime: 0,
    retry: false,
    networkMode: "always",
  })
  return paths.map((_path, index) => readOfEntry(isError, data, index))
}

/** Props of {@link ManyReferences}. */
interface ManyReferencesProps {
  /** The entries, in the order of their reads. */
  readonly entries: readonly MediaEntryResponse[]
  /** One read per entry. */
  readonly reads: readonly ReferencesRead[]
}

/**
 * The warning of a delete of several entries: while the places are read,
 * the entries that stay with the records that keep them, the others that
 * only links lead to with the number of places, or that a read failed. An
 * entry that stays is not counted among the others: its links go on working.
 *
 * @param props - see {@link ManyReferencesProps}.
 * @returns the warning.
 */
function ManyReferences({ entries, reads }: ManyReferencesProps) {
  const t = useT()
  const nameOf = useReferenceName()
  const kept = entries.flatMap((entry, index) => {
    const records = blockingReferences(reads[index])
    return records.length > 0
      ? [{ entry, records: records.map(nameOf).join("; ") }]
      : []
  })
  const named = entries.flatMap((entry, index) => {
    const count = blocked(reads[index]) ? 0 : (reads[index].data?.length ?? 0)
    return count > 0 ? [{ entry, count }] : []
  })
  const failed = reads.some(({ isError }) => isError)
  return (
    // Always there, so that a screen reader announces the answer.
    <div role="status" className="grid gap-2 text-sm">
      {!reads.every(settled) ? (
        <p className="text-muted-foreground">{t("media.references.loading")}</p>
      ) : (
        <>
          {failed ? <p>{t("media.delete.references_failed")}</p> : null}
          {kept.length === 0 ? null : (
            <>
              <p className="font-medium">{t("media.delete.kept")}</p>
              <ul className="max-h-40 list-disc overflow-y-auto pl-5 wrap-anywhere in-data-scrolls:max-h-none">
                {kept.map(({ entry, records }) => (
                  <li key={entry.id}>
                    {t("media.delete.kept_entry", { path: entry.id, records })}
                  </li>
                ))}
              </ul>
              <p>{t("media.references.blocked_hint")}</p>
            </>
          )}
          {named.length === 0 ? (
            failed || kept.length > 0 ? null : (
              <p>{t("media.delete.references_none")}</p>
            )
          ) : (
            <>
              <p className="font-medium">{t("media.delete.references")}</p>
              <ul className="max-h-40 list-disc overflow-y-auto pl-5 wrap-anywhere in-data-scrolls:max-h-none">
                {named.map(({ entry, count }) => (
                  <li key={entry.id}>
                    {t("media.delete.references_entry", {
                      path: entry.id,
                      count,
                    })}
                  </li>
                ))}
              </ul>
              <p>{t("media.references.not_rewritten")}</p>
            </>
          )}
        </>
      )}
    </div>
  )
}

/** Props of the dialogs' forms. */
interface DeleteFormProps {
  /** The entries, one or more. */
  readonly entries: readonly MediaEntryResponse[]
  /** Closes the dialog once the server has answered. */
  readonly onDone: () => void
}

/**
 * The form of one entry's delete, mounted anew at each opening.
 *
 * @param props - see {@link DeleteFormProps}, with one entry.
 * @returns the form.
 */
function DeleteOneForm({ entries, onDone }: DeleteFormProps) {
  const t = useT()
  const [entry] = entries
  const folder = entry.kind === "folder"
  const references = useMediaReferences(entry.id)
  const remove = useMediaDelete([entry.id], onDone)

  function submit(event: FormEvent) {
    event.preventDefault()
    remove.send()
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <p className="text-sm">
        {t(
          folder
            ? "media.delete.consequence_folder"
            : "media.delete.consequence_file"
        )}
      </p>
      <MediaReferences read={references} folder={folder} />
      <DialogFooter>
        <Button
          type="submit"
          variant="destructive"
          disabled={
            remove.isPending || !settled(references) || blocked(references)
          }
        >
          <Trash aria-hidden />
          {t(
            hasReferences(references) && !blocked(references)
              ? "media.delete.submit_anyway"
              : "media.delete.submit"
          )}
        </Button>
      </DialogFooter>
    </form>
  )
}

/**
 * The form of the ticked entries' delete, mounted anew at each opening.
 *
 * @param props - see {@link DeleteFormProps}.
 * @returns the form.
 */
function DeleteManyForm({ entries, onDone }: DeleteFormProps) {
  const t = useT()
  const paths = entries.map(({ id }) => id)
  const reads = useManyMediaReferences(paths)
  const remove = useMediaDelete(paths, onDone)
  const anyNamed = reads.some((read) => hasReferences(read) && !blocked(read))

  function submit(event: FormEvent) {
    event.preventDefault()
    remove.send()
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <p className="text-sm">{t("media.delete.consequence_many")}</p>
      <ul className="max-h-32 list-disc overflow-y-auto pl-5 text-sm wrap-anywhere in-data-scrolls:max-h-none">
        {entries.map(({ id }) => (
          <li key={id}>{id}</li>
        ))}
      </ul>
      <ManyReferences entries={entries} reads={reads} />
      <DialogFooter>
        <Button
          type="submit"
          variant="destructive"
          disabled={
            remove.isPending || !reads.every(settled) || reads.every(blocked)
          }
        >
          <Trash aria-hidden />
          {t(anyNamed ? "media.delete.submit_anyway" : "media.delete.submit")}
        </Button>
      </DialogFooter>
    </form>
  )
}

/** Props of {@link DeleteMediaButton}. */
export interface DeleteMediaButtonProps {
  /** The row's entry. */
  readonly entry: MediaEntryResponse
}

/**
 * „Törlés” of one row: the button and its dialog. The caller puts it behind
 * the `delete` gate.
 *
 * @param props - see {@link DeleteMediaButtonProps}.
 * @returns the button and the dialog.
 */
export function DeleteMediaButton({ entry }: DeleteMediaButtonProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <>
      <Button
        type="button"
        variant="outline"
        size="sm"
        className={DESTRUCTIVE}
        aria-label={t("media.delete.open_for", { name: entry.name })}
        onClick={() => setOpen(true)}
      >
        <Trash aria-hidden />
        {t("media.delete.open")}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("media.delete.open")}</DialogTitle>
            <DialogDescription className="break-all">
              {t("media.delete.description", { path: entry.id })}
            </DialogDescription>
          </DialogHeader>
          {open ? (
            <DeleteOneForm entries={[entry]} onDone={() => setOpen(false)} />
          ) : null}
        </DialogContent>
      </Dialog>
    </>
  )
}

/** Props of {@link DeleteSelectedMediaButton}. */
export interface DeleteSelectedMediaButtonProps {
  /** The ticked entries of the folder on screen, at least one. */
  readonly entries: readonly MediaEntryResponse[]
}

/**
 * The toolbar's „Törlés” for the ticked entries, for an account that may
 * delete them.
 *
 * @param props - see {@link DeleteSelectedMediaButtonProps}.
 * @returns the button and its dialog, or, for more entries than one delete
 *   takes, the sentence that says so.
 */
function DeleteSelected({ entries }: DeleteSelectedMediaButtonProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  if (entries.length > MAX_DELETE_PATHS) {
    return (
      <p className="text-sm">
        {t("media.delete.too_many", { max: MAX_DELETE_PATHS })}
      </p>
    )
  }
  const isOne = entries.length === 1
  return (
    <>
      <Button
        type="button"
        variant="outline"
        className={DESTRUCTIVE}
        onClick={() => setOpen(true)}
      >
        <Trash aria-hidden />
        {t("media.delete.open")}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("media.delete.open")}</DialogTitle>
            <DialogDescription className="break-all">
              {isOne
                ? t("media.delete.description", { path: entries[0].id })
                : t("media.delete.description_many", {
                    count: entries.length,
                  })}
            </DialogDescription>
          </DialogHeader>
          {open ? (
            isOne ? (
              <DeleteOneForm entries={entries} onDone={() => setOpen(false)} />
            ) : (
              <DeleteManyForm entries={entries} onDone={() => setOpen(false)} />
            )
          ) : null}
        </DialogContent>
      </Dialog>
    </>
  )
}

/**
 * „Törlés” in the toolbar of the ticked rows (ADR 0110).
 *
 * @param props - see {@link DeleteSelectedMediaButtonProps}.
 * @returns the button, or nothing for an account that may not delete media
 *   library entries.
 */
export function DeleteSelectedMediaButton(
  props: DeleteSelectedMediaButtonProps
) {
  return (
    <ResourceAccessGate action="delete" resource={MEDIA_RESOURCE}>
      <DeleteSelected {...props} />
    </ResourceAccessGate>
  )
}
