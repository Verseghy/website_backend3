/**
 * „Visszaállítás” and „Végleges törlés” of the global trash, for one row or
 * for the selected ones (parity NEW-05; ADR 0011 §6, §8).
 *
 * A button shows only to an account that may take its step in the global
 * trash and on every type among its records (ADR 0007 §7), as the server
 * asks both. The question is about the type, not the record: a row of the
 * global trash lacks the fields that a record-level rule reads, so such a
 * rule is left to the server, which refuses each record on its own.
 *
 * The permanent delete asks first and names the records. For accounts it
 * says that they stay, anonymised (ADR 0011 §6; `purgeConsequence`), and for
 * items of the media trash that the records that only link to them stay as
 * they are, and that a Diáktoll issue or a partner banner that uses one keeps
 * it (ADR 0111 §4). A restore asks nothing, as in the resources' own lists
 * (`TrashButtons.tsx`).
 */
import { ArchiveRestore } from "lucide-react"
import type { ReactNode } from "react"

import { ResourceAccessGate } from "@/auth/access-buttons"
import { Button } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"
import { USERS_RESOURCE } from "@/resources/users/user-handlers"

import { TRASH_RESOURCE, type TrashRow } from "./global-trash-handlers"
import { AskFirstButton } from "./TrashButtons"
import {
  trashRowLabel,
  useBulkTrashStep,
  useTrashRowName,
  type BulkTrashStep,
} from "./use-bulk-trash-step"

/** A step of the global trash. */
type GlobalTrashStep = Exclude<BulkTrashStep, "delete" | "deactivate">

/** Props of {@link GlobalTrashButtons}. */
export interface GlobalTrashButtonsProps {
  /** The records: one row, or the selected ones. */
  readonly rows: readonly TrashRow[]
}

/**
 * Renders a button only for an account that may take its step on every type.
 *
 * @param props.step - the step.
 * @param props.rows - the records.
 * @param props.children - the button.
 * @returns the button, or nothing.
 */
function StepGate({
  step,
  rows,
  children,
}: GlobalTrashButtonsProps & {
  readonly step: GlobalTrashStep
  readonly children: ReactNode
}) {
  const resources = new Set([
    TRASH_RESOURCE,
    ...rows.map(({ resource }) => resource),
  ])
  return [...resources].reduceRight<ReactNode>(
    (inner, resource) => (
      <ResourceAccessGate key={resource} action={step} resource={resource}>
        {inner}
      </ResourceAccessGate>
    ),
    children
  )
}

/**
 * „Visszaállítás”: brings the records back.
 *
 * @param props - see {@link GlobalTrashButtonsProps}.
 * @returns the button.
 */
function Restore({ rows }: GlobalTrashButtonsProps) {
  const t = useT()
  const { take, isPending } = useBulkTrashStep({
    step: "restore",
    rows,
    through: TRASH_RESOURCE,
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
 * „Végleges törlés”: deletes the records for good, once the admin has
 * confirmed it.
 *
 * @param props - see {@link GlobalTrashButtonsProps}.
 * @returns the button and its dialog, which lists the records if there are
 *   several.
 */
function Purge({ rows }: GlobalTrashButtonsProps) {
  const t = useT()
  const step = useBulkTrashStep({
    step: "purge",
    rows,
    through: TRASH_RESOURCE,
  })
  const nameOf = useTrashRowName()
  const isOne = rows.length === 1
  const { consequence, accountsAmong } = purgeConsequence(rows)
  return (
    <AskFirstButton
      label="trash.purge.action"
      question={isOne ? "trash.purge.question" : "trash.purge.question_many"}
      values={
        isOne
          ? { name: trashRowLabel(rows[0]), id: rows[0].recordId }
          : { count: rows.length }
      }
      consequence={consequence}
      step={step}
    >
      {accountsAmong ? (
        // A paragraph, not a second `DialogDescription`: the dialog is
        // described by its consequence, as the label usage of a delete is.
        <p className="text-sm">{t("trash.purge.accounts_among")}</p>
      ) : null}
      {isOne ? null : (
        <ul className="max-h-[40vh] list-disc overflow-y-auto pl-4 text-sm in-data-scrolls:max-h-none">
          {rows.map((row) => (
            <li key={row.id}>{nameOf(row)}</li>
          ))}
        </ul>
      )}
    </AskFirstButton>
  )
}

/**
 * What the question of a permanent delete says will happen to `rows`: that
 * they are deleted with their earlier versions, or, for accounts, that they
 * stay anonymised (ADR 0011 §6), whose question gives the account's `id`.
 *
 * @param rows - the records, one or more.
 * @returns the consequence, and whether the accounts among several records
 *   of other types need a sentence of their own beside it.
 */
export function purgeConsequence(rows: readonly TrashRow[]): {
  readonly consequence: MessageKey
  readonly accountsAmong: boolean
} {
  const accounts = rows.filter(({ resource }) => resource === USERS_RESOURCE)
  const isOne = rows.length === 1
  // Items of the media trash have no earlier versions (ADR 0111 §4).
  if (rows.every(({ resource }) => resource === MEDIA_RESOURCE)) {
    return {
      consequence: isOne
        ? "trash.purge.media_consequence"
        : "trash.purge.media_consequence_many",
      accountsAmong: false,
    }
  }
  if (accounts.length > 0 && accounts.length === rows.length) {
    return {
      consequence: isOne
        ? "trash.purge.account_consequence"
        : "trash.purge.account_consequence_many",
      accountsAmong: false,
    }
  }
  return {
    consequence: isOne
      ? "trash.purge.consequence"
      : "trash.purge.consequence_many",
    accountsAmong: accounts.length > 0,
  }
}

/**
 * The buttons of one or more trashed records.
 *
 * @param props - see {@link GlobalTrashButtonsProps}.
 * @returns the buttons that the account may use.
 */
export function GlobalTrashButtons({ rows }: GlobalTrashButtonsProps) {
  return (
    <>
      <StepGate step="restore" rows={rows}>
        <Restore rows={rows} />
      </StepGate>
      <StepGate step="purge" rows={rows}>
        <Purge rows={rows} />
      </StepGate>
    </>
  )
}
