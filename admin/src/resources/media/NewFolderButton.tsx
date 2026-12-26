/**
 * „Új mappa”: the button and dialog that create a folder in the current one
 * (ADR 0015 §5, "Create folder").
 *
 * The server owns the name rules, so the dialog checks nothing itself, and the
 * typed name stays after a refusal. One of the name (`media.name_taken`,
 * `media.invalid_name`, …) is shown at the input while that holds the refused
 * name, and any other above the form (`use-refusal.ts`). Every folder on screen
 * is read again after the answer, a refusal too: another person may have made
 * the folder.
 *
 * Closed before the answer, the dialog still tells it in a notice, the folder
 * that was made as well as a refusal.
 *
 * Why not ra-core's `useCreate`: it takes the empty answer to a request that
 * ended in a sign-out for a fault of the data provider, and rejects with an
 * English message for developers, which that notice would show.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import { FolderPlus } from "lucide-react"
import { useDataProvider, useIsMounted, useNotify } from "ra-core"
import { useId, useState, type FormEvent } from "react"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaFolderRequest } from "@/bindings/MediaFolderRequest"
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

import { MEDIA_RESOURCE } from "./media-handlers"
import { Refusal } from "./Refusal"
import { readFoldersAgain } from "./RelocateButtons"
import { useRefusal } from "./use-refusal"

/** What the dialog says once the folder exists. */
const CREATED = "media.new_folder.created" satisfies MessageKey

/** Props of {@link NewFolderButton}. */
export interface NewFolderButtonProps {
  /** The path of the folder that gets the new one. */
  readonly parent: string
}

/**
 * The dialog's form, mounted anew at each opening.
 *
 * @param props - the parent folder, and what closes the dialog once the folder
 *   exists.
 * @returns the form.
 */
function NewFolderForm({
  parent,
  onDone,
}: NewFolderButtonProps & { readonly onDone: () => void }) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const isOpen = useIsMounted()
  const id = useId()
  const [name, setName] = useState("")
  const { isClosed, press } = usePressOnce()
  const { atInput, above, forget, take } = useRefusal("name", name)
  const errorId = `${id}-error`

  const { mutate } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: (data: MediaFolderRequest) =>
      dataProvider.create<MediaEntryResponse>(MEDIA_RESOURCE, { data }),
    // Both here, not in the call of `mutate`, whose callbacks react-query drops
    // with the dialog.
    onSuccess: ({ data }: { data: Partial<MediaEntryResponse> }) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      if (data.id === undefined) {
        return
      }
      // Closed meanwhile, it may be open again for another folder.
      if (isOpen.current) {
        onDone()
      }
      notify(CREATED, { type: "success" })
      readFoldersAgain(queryClient, [])
    },
    onError: (error, sent) => {
      take(error, sent.name, t("media.new_folder.name"))
      readFoldersAgain(queryClient, [])
    },
  })

  function submit(event: FormEvent) {
    event.preventDefault()
    press((end) => {
      forget()
      mutate(
        { parent, name },
        {
          onSettled: (_answer, error) => {
            end(error)
          },
        }
      )
    })
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <Refusal message={above} />
      <div className="grid gap-2">
        <RequiredLabel htmlFor={id}>{t("media.new_folder.name")}</RequiredLabel>
        <Input
          id={id}
          value={name}
          autoFocus
          autoComplete="off"
          aria-required
          aria-invalid={atInput !== undefined}
          aria-describedby={atInput === undefined ? undefined : errorId}
          onChange={(event) => setName(event.target.value)}
        />
        <Refusal id={errorId} message={atInput} />
      </div>
      <DialogFooter>
        <Button type="submit" disabled={isClosed}>
          {t("media.new_folder.submit")}
        </Button>
      </DialogFooter>
    </form>
  )
}

/**
 * The button, shown only to an account that may create (ADR 0007 §7), and
 * its dialog.
 *
 * @param props - see {@link NewFolderButtonProps}.
 * @returns the button, or nothing.
 */
export function NewFolderButton({ parent }: NewFolderButtonProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <ResourceAccessGate action="create">
      <Button type="button" variant="outline" onClick={() => setOpen(true)}>
        <FolderPlus aria-hidden />
        {t("media.new_folder.open")}
      </Button>
      <Dialog open={open} onOpenChange={setOpen}>
        <DialogContent>
          <DialogHeader>
            <DialogTitle>{t("media.new_folder.open")}</DialogTitle>
            <DialogDescription className="break-all">
              {t("media.new_folder.description", { path: parent })}
            </DialogDescription>
          </DialogHeader>
          {open ? (
            <NewFolderForm
              parent={parent}
              onDone={() => {
                setOpen(false)
              }}
            />
          ) : null}
        </DialogContent>
      </Dialog>
    </ResourceAccessGate>
  )
}
