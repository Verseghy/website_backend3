/**
 * „Új mappa”: the button and dialog that create a folder in the current one
 * (ADR 0015 §5, "Create folder").
 *
 * The server owns the name rules, so the dialog checks nothing itself: a
 * refusal (`media.name_taken`, `media.invalid_name`, …) is shown at the input
 * and the typed name stays. ra-core's `useCreate` sends the request at once
 * (it is pessimistic by default) and re-reads every folder on screen after
 * it.
 */
import { FolderPlus } from "lucide-react"
import { useCreate, useNotify } from "ra-core"
import { useId, useState, type FormEvent } from "react"

import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  envelopeMessage,
  keyMessage,
  parseErrorEnvelope,
} from "@/api/error-envelope"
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
import { Label } from "@/components/ui/label"
import { useT, type MessageKey } from "@/i18n/keys"

import { MEDIA_RESOURCE } from "./media-handlers"

/** What the dialog says once the folder exists. */
const CREATED = "media.new_folder.created" satisfies MessageKey

/** Props of {@link NewFolderButton}. */
export interface NewFolderButtonProps {
  /** The path of the folder that gets the new one. */
  readonly parent: string
}

/**
 * The message of a refused create.
 *
 * @param error - what the data provider rejected with.
 * @returns the envelope's message, or the general one without an envelope.
 */
function refusalMessage(error: unknown) {
  const body = error instanceof Object && "body" in error ? error.body : null
  const envelope = parseErrorEnvelope(body)
  return envelope === undefined
    ? keyMessage(REFUSED_WITHOUT_ENVELOPE_KEY)
    : envelopeMessage(envelope)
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
  const [create, { isPending, error }] = useCreate()
  const refusal = error ? refusalMessage(error) : undefined

  function submit(event: FormEvent) {
    event.preventDefault()
    const data: MediaFolderRequest = { parent, name }
    void create(MEDIA_RESOURCE, { data }, { onSuccess: onCreated })
  }

  return (
    <form className="grid gap-4" onSubmit={submit}>
      <div className="grid gap-2">
        <Label htmlFor={id}>{t("media.new_folder.name")}</Label>
        <Input
          id={id}
          value={name}
          autoFocus
          autoComplete="off"
          aria-invalid={refusal !== undefined}
          aria-describedby={refusal === undefined ? undefined : `${id}-error`}
          onChange={(event) => setName(event.target.value)}
        />
        {refusal === undefined ? null : (
          <p
            id={`${id}-error`}
            role="alert"
            className="text-sm break-words text-destructive"
          >
            {refusal.kind === "key"
              ? t(refusal.key, refusal.values)
              : refusal.text}
          </p>
        )}
      </div>
      <DialogFooter>
        <Button type="submit" disabled={isPending}>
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
