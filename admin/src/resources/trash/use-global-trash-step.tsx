/**
 * The one way the global trash takes a step: the restore or the permanent
 * delete of one or more records, whatever their types (parity NEW-05;
 * ADR 0011 §6, §8).
 *
 * It keeps the rules of `useTrashStep`: the server answers first, also when
 * the browser is offline, and every list that may hold one of the records is
 * read again, after a refusal too. The server takes each record on its own,
 * so one request can end with some records done and others refused. The
 * notice then says how many were done, and a second one names each refused
 * record with its reason. That one stays until it is closed: there may be
 * much to read, and what it asks for, such as the new name of a label that is
 * in the way, is done on another page. It also stays out of the way of the
 * toolbar, at the top: the refused records are still selected.
 *
 * A record refused as `forbidden` means that the account's access has changed
 * since `/auth/me` was read, as a `403` does (ADR 0007 §7). ra-core passes
 * only rejected calls to the auth provider's `checkError`, and this one
 * succeeded, so the hook passes it the refusal as the `403` that the
 * resource's own route would answer.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import {
  useDataProvider,
  useGetResourceLabel,
  useLogoutIfAccessDenied,
  useNotify,
} from "ra-core"
import { toast } from "sonner"

import { envelopeMessage, refusalError } from "@/api/error-envelope"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import type { TrashStepOutcome } from "@/data-provider/trash-methods"
import { useT } from "@/i18n/keys"
import { useNotifyRejection } from "@/resources/notify-rejection"

import { TRASH_RESOURCE, type TrashRow } from "./global-trash-handlers"
import { dropUnusedCopy, readListsAgain } from "./trash-cache"
import type { TrashStepState } from "./use-trash-step"

/** A step of the global trash. */
export type GlobalTrashStep = "restore" | "purge"

/** A record that the server left as it was, and why. */
interface RefusedRow {
  /** The record. */
  readonly row: TrashRow
  /** The reason. */
  readonly refusal: NonNullable<TrashStepOutcome["refusal"]>
}

/**
 * The text that names a trashed record: its label, or its id for people,
 * whose names the trash does not show.
 *
 * @param row - the record's row.
 * @returns the text.
 */
export function trashRowLabel({ label, recordId }: TrashRow): string {
  return label ?? `#${recordId}`
}

/**
 * Names trashed records where their type is not in view.
 *
 * @returns a function that gives a record's type and label, as in
 *   „Címke: Sport”.
 */
export function useTrashRowName(): (row: TrashRow) => string {
  const t = useT()
  const typeName = useGetResourceLabel()
  return (row) =>
    t("trash.record", {
      type: typeName(row.resource, 1),
      name: trashRowLabel(row),
    })
}

/**
 * The content of the notice about refused records.
 *
 * @param props.step - the refused step.
 * @param props.refused - the records, with their reasons.
 * @returns a list, which scrolls when it is long.
 */
function RefusedNotice({
  step,
  refused,
}: {
  readonly step: GlobalTrashStep
  readonly refused: readonly RefusedRow[]
}) {
  const t = useT()
  const nameOf = useTrashRowName()
  return (
    <div className="max-h-[40vh] overflow-y-auto wrap-anywhere">
      <p>{t(`trash.${step}.refused`)}</p>
      <ul className="list-disc pl-4">
        {refused.map(({ row, refusal }) => {
          const reason = envelopeMessage(refusal)
          return (
            <li key={row.id}>
              {t("trash.refusal", {
                record: nameOf(row),
                reason:
                  reason.kind === "key"
                    ? t(reason.key, reason.values)
                    : reason.text,
              })}
            </li>
          )
        })}
      </ul>
    </div>
  )
}

/**
 * Prepares one step of some records.
 *
 * @param step - the step.
 * @param rows - the records, at most 100.
 * @returns the function that takes it, and whether it is under way. `take`
 *   tells its caller whether the server did it for every record.
 */
export function useGlobalTrashStep(
  step: GlobalTrashStep,
  rows: readonly TrashRow[]
): TrashStepState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const logoutIfAccessDenied = useLogoutIfAccessDenied()

  const readAgain = (taken: readonly TrashRow[]) => {
    readListsAgain(
      queryClient,
      taken.map(({ resource }) => resource)
    )
  }

  const { mutate, isPending } = useMutation({
    networkMode: "always",
    mutationFn: async (taken: readonly TrashRow[]) => {
      const records = taken.map(({ resource, recordId }) => ({
        resource,
        id: recordId,
      }))
      const { data }: { data: unknown } = await dataProvider[`${step}Many`](
        TRASH_RESOURCE,
        { records }
      )
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return Array.isArray(data) ? (data as TrashStepOutcome[]) : undefined
    },
    onSuccess: (outcomes, taken) => {
      if (outcomes === undefined) {
        return
      }
      // The handlers return one outcome per record, in the same order.
      const done = taken.filter((_, index) => outcomes[index].refusal === null)
      const refused = taken.flatMap((row, index) => {
        const { refusal } = outcomes[index]
        return refusal === null ? [] : [{ row, refusal }]
      })
      for (const { resource, recordId } of done) {
        dropUnusedCopy(queryClient, resource, String(recordId))
      }
      readAgain(taken)
      if (done.length === 1) {
        notify(`trash.${step}.done`, {
          type: "success",
          messageArgs: { name: trashRowLabel(done[0]) },
        })
      } else if (done.length > 1) {
        notify(`trash.${step}.done_many`, {
          type: "success",
          messageArgs: { count: done.length },
        })
      }
      if (refused.length > 0) {
        // Sonner's own toast, as `UndoNotice.tsx`: `notify` takes no position.
        // At the bottom it would cover the toolbar of the rows that are still
        // selected.
        toast.error(<RefusedNotice step={step} refused={refused} />, {
          duration: Infinity,
          position: "top-center",
        })
      }
      const forbidden = refused.find(
        ({ refusal }) => refusal.error === "forbidden"
      )
      if (forbidden !== undefined) {
        // Signs out only if the session has ended meanwhile.
        void logoutIfAccessDenied(refusalError(403, forbidden.refusal))
      }
    },
    onError: (error, taken) => {
      notifyRejection(error)
      // A request that failed half-way may have done its first records.
      readAgain(taken)
    },
  })

  return {
    take: (onOver) => {
      mutate(rows, {
        onSettled: (outcomes) => {
          onOver?.(outcomes?.every(({ refusal }) => refusal === null) === true)
        },
      })
    },
    isPending,
  }
}
