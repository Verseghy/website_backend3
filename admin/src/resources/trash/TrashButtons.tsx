/**
 * The trash buttons of a record (parity NEW-05, SHR-12; ADR 0011 §3, §6,
 * §8): „Törlés” into the trash, „Visszaállítás” out of it, and „Végleges
 * törlés”. Each shows only to an account that may take its step (ADR 0007
 * §7).
 *
 * The delete asks first and says that the record can come back, and what
 * else a resource's delete does (`DeleteConsequence`, such as the end of an
 * account's sessions, or, for one label, how many live posts use it); its
 * notice then offers „Visszavonás”
 * (`UndoNotice.tsx`). The permanent delete has a question of its own, which
 * names the record and says that nothing brings it back; a resource whose
 * permanent delete is not the end of the record says what it is instead, as
 * an account, which stays anonymised (ADR 0011 §6). A restore asks nothing:
 * it can be undone with a delete.
 *
 * The kit's `DeleteButton` is not used: it deletes without asking. The global
 * trash has its own buttons (`GlobalTrashButtons.tsx`).
 */
import { ArchiveRestore, Trash, type LucideIcon } from "lucide-react"
import {
  useCreatePath,
  useNavigate,
  useNotify,
  useRecordContext,
  useResourceContext,
  type Identifier,
  type RaRecord,
} from "ra-core"
import { useState, type ComponentType, type ReactNode } from "react"

import {
  CanAccessPurgeButton,
  CanAccessRestoreButton,
  RecordAccessGate,
} from "@/auth/access-buttons"
import { Confirm } from "@/components/admin/confirm"
import { Button } from "@/components/ui/button"
import { DialogDescription } from "@/components/ui/dialog"
import { useT, type MessageKey, type MessageValues } from "@/i18n/keys"

import { showUndoNotice } from "./UndoNotice"
import { useRecordName } from "./use-record-name"
import { useTrashStep, type TrashStepState } from "./use-trash-step"

/** The look of a button that removes something, as the kit's delete has. */
const DESTRUCTIVE =
  "cursor-pointer hover:bg-destructive/10! text-destructive! border-destructive! focus-visible:ring-destructive/20 dark:focus-visible:ring-destructive/40"

/** Props of {@link DeleteConsequence.Details}. */
export interface DeleteDetailsProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The record that the question is about. */
  readonly id: Identifier
}

/** Props of {@link DeleteConsequence.DetailsMany}. */
export interface DeleteManyDetailsProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The records that the question is about, two or more. */
  readonly ids: readonly Identifier[]
}

/**
 * What the question of a delete says will happen: that the records go to the
 * trash, from which they can come back, and what else the resource's delete
 * does.
 */
export interface DeleteConsequence {
  /** For one record. */
  readonly one: MessageKey
  /** For several records. */
  readonly many: MessageKey
  /**
   * What the question about one record shows below `one`, such as how many
   * live posts use a label (ADR 0011 §3). The dialog renders it only while
   * it is open, so it may read the server then, for the number of the
   * moment; it must not stop the delete when its read fails.
   */
  readonly Details?: ComponentType<DeleteDetailsProps>
  /**
   * What the question about several selected records shows below `many`,
   * such as how many live posts use at least one of the labels (ADR 0011 §3,
   * which ADR 0056 §4 keeps for them); rendered and read as `Details` is.
   */
  readonly DetailsMany?: ComponentType<DeleteManyDetailsProps>
}

/** What the delete of most resources does: nothing but the move. */
export const MOVE_TO_TRASH: DeleteConsequence = {
  one: "trash.delete.consequence",
  many: "trash.delete.consequence_many",
}

/** A record and its resource. */
interface RecordProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The record. */
  readonly record: RaRecord
}

/**
 * The record that a button stands beside.
 *
 * @returns the record and its resource.
 * @throws {Error} outside a resource or a record context, a mistake in the
 *   screen: the access gates around the buttons render nothing there.
 */
function useSurroundingRecord(): RecordProps {
  const resource = useResourceContext()
  const record = useRecordContext()
  if (resource === undefined || record === undefined) {
    throw new Error(
      "A trash button needs a resource and a record context: use it in a list's row or on an edit page."
    )
  }
  return { resource, record }
}

/** Props of {@link AskFirstButton}. */
export interface AskFirstButtonProps {
  /** The text of the button, and of the dialog's confirming one. */
  readonly label: MessageKey
  /** Both buttons' icon; by default the delete's. */
  readonly icon?: LucideIcon
  /** The dialog's question. */
  readonly question: MessageKey
  /**
   * The values of the question and of the consequence: a record's `name`
   * (and `id`), or the `count` of several.
   */
  readonly values: MessageValues
  /** What the dialog says will happen, with the same values. */
  readonly consequence: MessageKey
  /** What the dialog shows below that, such as the names of several records. */
  readonly children?: ReactNode
  /** The step that the confirmation takes. */
  readonly step: TrashStepState
  /** Called after the step, if the button is still on screen. */
  readonly onDone?: () => void
}

/**
 * A button that takes its step only after a dialog confirmed it: a delete, of
 * one record or of several, or the deactivation of accounts.
 *
 * @param props - see {@link AskFirstButtonProps}.
 * @returns the button and its dialog.
 */
export function AskFirstButton({
  label,
  icon: Icon = Trash,
  question,
  values,
  consequence,
  children,
  step,
  onDone,
}: AskFirstButtonProps) {
  const t = useT()
  const [isOpen, setIsOpen] = useState(false)
  const close = () => {
    setIsOpen(false)
  }
  return (
    <>
      <Button
        type="button"
        variant="outline"
        className={DESTRUCTIVE}
        // Never closed: it only asks, and the focus comes back to it when the
        // dialog closes, before the list was read again. The dialog's button
        // is the one that waits for the step.
        onClick={() => {
          setIsOpen(true)
        }}
      >
        <Icon />
        {t(label)}
      </Button>
      <Confirm
        className="wrap-anywhere"
        isOpen={isOpen}
        title={question}
        titleTranslateOptions={values}
        content={
          <>
            <DialogDescription>{t(consequence, values)}</DialogDescription>
            {children}
          </>
        }
        confirm={label}
        confirmColor="warning"
        ConfirmIcon={Icon}
        loading={step.isPending}
        onClose={close}
        onConfirm={() => {
          // A dialog that is closed fades out, and its button with it.
          if (!isOpen) {
            return
          }
          step.take((done) => {
            close()
            if (done) {
              onDone?.()
            }
          })
        }}
      />
    </>
  )
}

/** Props of {@link MoveToTrashButton}. */
export interface MoveToTrashButtonProps {
  /**
   * Whether the delete leads to the resource's list, as on an edit page,
   * whose record is gone then.
   */
  readonly leadsToList?: boolean
  /** What the question says will happen; by default {@link MOVE_TO_TRASH}. */
  readonly consequence?: DeleteConsequence
}

/**
 * {@link MoveToTrashButton} for an account that may delete the record.
 *
 * @param props - see {@link MoveToTrashButtonProps}.
 * @returns the button and its dialog.
 */
function MoveToTrash({
  leadsToList = false,
  consequence = MOVE_TO_TRASH,
}: MoveToTrashButtonProps) {
  const { resource, record } = useSurroundingRecord()
  const name = useRecordName(resource, record)
  const navigate = useNavigate()
  const createPath = useCreatePath()
  const step = useTrashStep({
    step: "delete",
    resource,
    record,
    onDone: () => {
      showUndoNotice(resource, record)
    },
  })
  const { Details } = consequence
  return (
    <AskFirstButton
      label="ra.action.delete"
      question="trash.delete.question"
      values={{ name }}
      consequence={consequence.one}
      step={step}
      onDone={() => {
        if (leadsToList) {
          // In place of the edit page, so that the Back button does not
          // lead to the form of a record that is gone.
          navigate(createPath({ resource, type: "list" }), { replace: true })
        }
      }}
    >
      {Details === undefined ? null : (
        <Details resource={resource} id={record.id} />
      )}
    </AskFirstButton>
  )
}

/**
 * „Törlés”: moves the surrounding record to the trash once the editor has
 * confirmed it, and offers the way back in a notice.
 *
 * @param props - see {@link MoveToTrashButtonProps}.
 * @returns the button, or nothing for an account that may not delete the
 *   record.
 */
export function MoveToTrashButton(props: MoveToTrashButtonProps) {
  return (
    <RecordAccessGate action="delete">
      <MoveToTrash {...props} />
    </RecordAccessGate>
  )
}

/**
 * {@link RestoreButton} for an account that may restore the record.
 *
 * @returns the button.
 */
function Restore() {
  const t = useT()
  const notify = useNotify()
  const { resource, record } = useSurroundingRecord()
  const name = useRecordName(resource, record)
  const { take, isPending } = useTrashStep({
    step: "restore",
    resource,
    record,
    onDone: () => {
      notify("trash.restore.done", { type: "success", messageArgs: { name } })
    },
  })
  return (
    <Button
      type="button"
      variant="outline"
      className="cursor-pointer"
      disabled={isPending}
      onClick={() => {
        take()
      }}
    >
      <ArchiveRestore />
      {t("trash.restore.action")}
    </Button>
  )
}

/**
 * „Visszaállítás”: brings the surrounding trashed record back.
 *
 * @returns the button, or nothing for an account that may not restore the
 *   record.
 */
export function RestoreButton() {
  return (
    <CanAccessRestoreButton>
      <Restore />
    </CanAccessRestoreButton>
  )
}

/** Props of {@link PurgeButton}. */
export interface PurgeButtonProps {
  /**
   * What the question says will happen, with the record's `name` and `id`;
   * by default that the record and its earlier versions are deleted.
   */
  readonly consequence?: MessageKey
}

/**
 * {@link PurgeButton} for an account that may purge the record.
 *
 * @param props.consequence - see {@link PurgeButtonProps}.
 * @returns the button and its dialog.
 */
function Purge({ consequence }: Required<PurgeButtonProps>) {
  const notify = useNotify()
  const { resource, record } = useSurroundingRecord()
  const name = useRecordName(resource, record)
  const step = useTrashStep({
    step: "purge",
    resource,
    record,
    onDone: () => {
      notify("trash.purge.done", { type: "success", messageArgs: { name } })
    },
  })
  return (
    <AskFirstButton
      label="trash.purge.action"
      question="trash.purge.question"
      values={{ name, id: record.id }}
      consequence={consequence}
      step={step}
    />
  )
}

/**
 * „Végleges törlés”: deletes the surrounding trashed record for good, once
 * the admin has confirmed it.
 *
 * @param props - see {@link PurgeButtonProps}.
 * @returns the button, or nothing for an account without the `admin` role
 *   (ADR 0007 §2).
 */
export function PurgeButton({
  consequence = "trash.purge.consequence",
}: PurgeButtonProps) {
  return (
    <CanAccessPurgeButton>
      <Purge consequence={consequence} />
    </CanAccessPurgeButton>
  )
}
