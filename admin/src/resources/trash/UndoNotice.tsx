/**
 * The notice after the delete of one record (parity NEW-05; ADR 0011 §8): what
 * went to the trash, with „Visszavonás”, which restores it. A bulk delete has
 * its own notice (`DeleteSelectedButton.tsx`).
 *
 * The delete has happened by then (every write is `pessimistic`), so the
 * button is a second request, and nothing depends on the notice: the trash
 * keeps the record after it is gone.
 *
 * It is sonner's own toast, not ra-core's `notify`: that one gives no handle
 * on a single notice, only `useCloseNotification`, which closes them all, the
 * „Visszavonás” of another delete included. The kit's `Notification` renders
 * both the same way, and the layout closes both when the signed-in pages are
 * left (`src/layout/AppLayout.tsx`).
 */
import { useNotify, type RaRecord } from "ra-core"
import { toast } from "sonner"

import { CanAccessRestoreButton } from "@/auth/access-buttons"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { usePressOnce } from "@/resources/use-press-once"

import { useRecordName } from "./use-record-name"
import { useTrashStep } from "./use-trash-step"

/**
 * How long the notice stays, in milliseconds: longer than the others, since
 * it has a button to read and reach. It also stays while the pointer is on
 * it. Meanwhile the toolbar of a list's selected rows may show at the same
 * place, and the notice then stands above it
 * (`src/components/notification-clearance/`), so the toolbar's buttons stay
 * in reach.
 */
export const UNDO_NOTICE_DURATION = 10_000

/** Props of {@link UndoNotice}. */
interface UndoNoticeProps {
  /** The ra-core resource. */
  readonly resource: string
  /** The record, as it was before the delete. */
  readonly record: RaRecord
  /** Closes this notice. */
  readonly close: () => void
}

/**
 * „Visszavonás”: closes its notice and restores the record.
 *
 * @param props - see {@link UndoNoticeProps}.
 * @returns the button.
 */
function UndoButton({ resource, record, close }: UndoNoticeProps) {
  const t = useT()
  const notify = useNotify()
  const name = useRecordName(resource, record)
  // Never ended: the button goes away with its notice, which fades out.
  const { isClosed, press } = usePressOnce()
  const { take } = useTrashStep({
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
 * The content of the notice.
 *
 * @param props - see {@link UndoNoticeProps}.
 * @returns the text, and the button for an account that may restore the
 *   record.
 */
function UndoNotice(props: UndoNoticeProps) {
  const t = useT()
  const { resource, record } = props
  const name = useRecordName(resource, record)
  return (
    <div className="flex flex-wrap items-center gap-2">
      <span className="wrap-anywhere">{t("trash.delete.done", { name })}</span>
      <CanAccessRestoreButton resource={resource} record={record}>
        <UndoButton {...props} />
      </CanAccessRestoreButton>
    </div>
  )
}

/**
 * Shows the notice of a delete.
 *
 * @param resource - the ra-core resource.
 * @param record - the record, as it was before the delete.
 */
export function showUndoNotice(resource: string, record: RaRecord): void {
  const id = toast.success(
    <UndoNotice
      resource={resource}
      record={record}
      close={() => {
        toast.dismiss(id)
      }}
    />,
    { duration: UNDO_NOTICE_DURATION }
  )
}
