/**
 * „Törlés” for the selected rows of a resource's list (ADR 0056): one
 * question with the number of records, one request, and one notice whose
 * „Visszavonás” restores exactly the records that moved. The question about
 * one selected record is that of its row's „Törlés”, with the details of the
 * resource's `DeleteConsequence`, such as how many live posts use a label;
 * the question about several shows its `DetailsMany`, such as how many live
 * posts use at least one of the labels.
 *
 * The server takes each record on its own. When it refuses some, the notice
 * says how many moved and names each refused record with the reason. It then
 * stays until it is closed, at the top: the refused rows are still selected,
 * and their toolbar is at the bottom.
 */
import { useGetRecordRepresentation, type RaRecord } from "ra-core"
import { toast } from "sonner"

import {
  ResourceAccessGate,
  SelectedRecordsAccessGate,
} from "@/auth/access-buttons"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { usePressOnce } from "@/resources/use-press-once"

import { LASTING_NOTICE } from "./refusal-notice"
import {
  AskFirstButton,
  MOVE_TO_TRASH,
  type DeleteConsequence,
} from "./TrashButtons"
import { UNDO_NOTICE_DURATION } from "./UndoNotice"
import {
  RefusedRecords,
  trashRowLabel,
  useBulkTrashStep,
  type BulkTrashOutcome,
  type BulkTrashRow,
} from "./use-bulk-trash-step"
import { recordName } from "./use-record-name"

/** Props of {@link DeletedRecords}. */
interface DeletedRecordsProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The records that moved to the trash, at least one, in that order. */
  readonly rows: readonly BulkTrashRow[]
  /** Closes the notice. */
  readonly close: () => void
}

/**
 * „Visszavonás”: closes its notice and restores the records.
 *
 * @param props - see {@link DeletedRecordsProps}.
 * @returns the button.
 */
function UndoButton({ resource, rows, close }: DeletedRecordsProps) {
  const t = useT()
  // Never ended: the button goes away with its notice, which fades out.
  const { isClosed, press } = usePressOnce()
  const { take } = useBulkTrashStep({
    step: "restore",
    // The last one first: a record may need one that was deleted after it,
    // as a menu item needs its parent (ADR 0011 §3).
    rows: rows.toReversed(),
    through: resource,
  })
  return (
    <Button
      type="button"
      size="sm"
      variant="outline"
      disabled={isClosed}
      onClick={() => {
        press(() => {
          close()
          take()
        })
      }}
    >
      {t("ra.action.undo")}
    </Button>
  )
}

/**
 * What moved to the trash, with „Visszavonás” for an account that may restore
 * records of the resource.
 *
 * @param props - see {@link DeletedRecordsProps}.
 * @returns one line of the notice.
 */
function DeletedRecords(props: DeletedRecordsProps) {
  const t = useT()
  const { resource, rows } = props
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="wrap-anywhere">
        {rows.length === 1
          ? t("trash.delete.done", { name: trashRowLabel(rows[0]) })
          : t("trash.delete.done_many", { count: rows.length })}
      </span>
      <ResourceAccessGate action="restore" resource={resource}>
        <UndoButton {...props} />
      </ResourceAccessGate>
    </div>
  )
}

/**
 * Shows the notice of a bulk delete: also the media library's, whose moved
 * entries its „Visszavonás” restores by their trash ids
 * (`src/resources/media/DeleteMediaButtons.tsx`).
 *
 * @param resource - the ra-core resource.
 * @param outcome - the records that moved, and the refused ones.
 */
export function showBulkDeleteOutcome(
  resource: string,
  { done, refused }: BulkTrashOutcome
): void {
  const moved = done.length > 0 && (
    <DeletedRecords
      resource={resource}
      rows={done}
      close={() => {
        toast.dismiss(id)
      }}
    />
  )
  const id =
    refused.length === 0
      ? toast.success(moved, { duration: UNDO_NOTICE_DURATION })
      : toast[moved ? "warning" : "error"](
          <div className="flex flex-col gap-2">
            {moved}
            <RefusedRecords step="delete" refused={refused} />
          </div>,
          LASTING_NOTICE
        )
}

/** Props of {@link DeleteSelectedButton}. */
export interface DeleteSelectedButtonProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The selected records, at least one and at most 100. */
  readonly records: readonly RaRecord[]
  /** What the question says will happen; by default {@link MOVE_TO_TRASH}. */
  readonly consequence?: DeleteConsequence
}

/**
 * {@link DeleteSelectedButton} for an account that may delete the records.
 *
 * @param props - see {@link DeleteSelectedButtonProps}.
 * @returns the button and its dialog.
 */
function DeleteSelected({
  resource,
  records,
  consequence = MOVE_TO_TRASH,
}: DeleteSelectedButtonProps) {
  const represent = useGetRecordRepresentation(resource)
  const rows = records.map((record) => ({
    resource,
    recordId: Number(record.id),
    label: recordName(represent, record),
  }))
  const step = useBulkTrashStep({
    step: "delete",
    rows,
    through: resource,
    onOutcome: (outcome) => {
      showBulkDeleteOutcome(resource, outcome)
    },
  })
  const isOne = rows.length === 1
  const { Details, DetailsMany } = consequence
  return (
    <AskFirstButton
      label="ra.action.delete"
      question={isOne ? "trash.delete.question" : "trash.delete.question_many"}
      values={isOne ? { name: trashRowLabel(rows[0]) } : { count: rows.length }}
      consequence={isOne ? consequence.one : consequence.many}
      step={step}
    >
      {/* The question about one record is the row's own, details included;
          about several, it gives their number (ADR 0056 §3) and the details
          of all of them, which ADR 0011 §3 asks of a label's delete. */}
      {isOne ? (
        Details === undefined ? null : (
          <Details resource={resource} id={records[0].id} />
        )
      ) : DetailsMany === undefined ? null : (
        <DetailsMany
          resource={resource}
          ids={records.map((record) => record.id)}
        />
      )}
    </AskFirstButton>
  )
}

/**
 * „Törlés” in the toolbar of a list's selected rows.
 *
 * @param props - see {@link DeleteSelectedButtonProps}.
 * @returns the button, or nothing for an account that may not delete every
 *   one of the records (ADR 0007 §7).
 */
export function DeleteSelectedButton(props: DeleteSelectedButtonProps) {
  return (
    <SelectedRecordsAccessGate action="delete" resource={props.resource}>
      <DeleteSelected {...props} />
    </SelectedRecordsAccessGate>
  )
}
