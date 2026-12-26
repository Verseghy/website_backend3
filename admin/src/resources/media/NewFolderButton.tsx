/**
 * „Új mappa”: the button and dialog that create a folder in the current one
 * (ADR 0015 §5, "Create folder").
 *
 * The server owns the name rules, so the dialog checks nothing itself, and the
 * typed name stays after a refusal. One of the name (`media.name_taken`,
 * `media.invalid_name`, …) is shown at the input while that holds the refused
 * name, and any other above the form (`use-refusal.ts`). ra-core's `useCreate`
 * sends the request at once (it is pessimistic by default) and re-reads every
 * folder on screen after it.
 */
import { FolderPlus } from "lucide-react"
import { useCreate, useNotify } from "ra-core"
import { useId, useState, type FormEvent } from "react"

import { ResourceAccessGate } from "@/auth/access-buttons"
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
import { useT, type MessageKey } from "@/i18n/keys"
import { RequiredLabel } from "@/resources/RequiredLabel"
import { usePressOnce } from "@/resources/use-press-once"

import { MEDIA_RESOURCE } from "./media-handlers"
import { Refusal } from "./Refusal"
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
 * @param props - the parent folder, and what to do once the folder exists.
 * @returns the form.
 */
function NewFolderForm({
  parent,
  onCreated,
}: NewFolderButtonProps & { readonly onCreated: () => void }) {
  const t = useT()
  const id = useId()
  const [name, setName] = useState("")
  const [create] = useCreate()
  const { isClosed, press } = usePressOnce()
  const { atInput, above, forget, take } = useRefusal("name", name)
  const errorId = `${id}-error`

  function submit(event: FormEvent) {
    event.preventDefault()
    const data: MediaFolderRequest = { parent, name }
    press((end) => {
      forget()
      void create(
        MEDIA_RESOURCE,
        { data },
        {
          onSuccess: () => {
            onCreated()
            end(null)
          },
          // Not `onSettled`: one that is passed here takes the place of
          // ra-core's own, which reads the folders again.
          onError: (error) => {
            take(error, name, t("media.new_folder.name"))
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
  const notify = useNotify()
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
              onCreated={() => {
                setOpen(false)
                notify(CREATED, { type: "success" })
              }}
            />
          ) : null}
        </DialogContent>
      </Dialog>
    </ResourceAccessGate>
  )
}
