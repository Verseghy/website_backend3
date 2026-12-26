/**
 * The one way the admin takes a trash step with several records (parity
 * NEW-05; ADR 0011 §6, §8, ADR 0056): the restore or the permanent delete in
 * the global trash, which also takes one record so, whatever the types; and
 * the delete of a list's selected rows, with its „Visszavonás”. The
 * deactivation of selected accounts is no trash step, but it is asked,
 * answered and reported in the same way, so it goes through here too.
 *
 * It keeps the rules of `useTrashStep`: the server answers first, also when
 * the browser is offline, one press takes the step once, and every list that
 * may hold one of the records is read again, after a refusal too. The server
 * takes each record on its own, so one request can end with some records done
 * and others refused. The notice then says how many were done, and a second
 * one names each refused record with its reason and stays until it is closed
 * (`refusal-notice.tsx`). The delete shows its own notice, with „Visszavonás”
 * (`DeleteSelectedButton.tsx`).
 *
 * A record refused with a code that the record's own route answers as a `403`
 * ({@link FORBIDDING_CODES}) may mean that the account's access has changed
 * since `/auth/me` was read, as such a `403` does (ADR 0007 §7): `forbidden`,
 * a guard of an account, such as `user.admin_account` after the admin role
 * was taken away in another session, or the writer lock on a published post,
 * `post.published_locked`, after `publish posts` was. ra-core passes only
 * rejected calls to the auth provider's `checkError`, and this one succeeded,
 * so the hook passes it the refusal as the `403` that the record's own route
 * would answer, which reads `/auth/me` again.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import {
  useDataProvider,
  useGetResourceLabel,
  useLogoutIfAccessDenied,
  useNotify,
} from "ra-core"
import { useRef } from "react"
import { toast } from "sonner"

import { envelopeMessage, refusalError } from "@/api/error-envelope"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import type { TrashStepOutcome } from "@/data-provider/trash-methods"
import { useT } from "@/i18n/keys"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { recordLabel } from "@/resources/record-label"
import { usePressOnce } from "@/resources/use-press-once"

import { LASTING_NOTICE, ScrollingText } from "./refusal-notice"
import { dropUnusedCopy, readListsAgain } from "./trash-cache"
import type { TrashStepState } from "./use-trash-step"

/** The data provider's method of each step. */
const METHODS = {
  delete: "trashMany",
  restore: "restoreMany",
  purge: "purgeMany",
  deactivate: "deactivateMany",
} as const

/** A step that takes several records. */
export type BulkTrashStep = keyof typeof METHODS

/**
 * The refusals of a bulk step that the record's own route answers with a
 * `403` (the server's `ErrorCode::status`): `forbidden`, the guards of ADR 0007
 * §6 on an account's state, and the writer lock on a published post (ADR 0018
 * §1.2), which a writer meets when `publish posts` was taken away in another
 * session. The deactivation of one account, and the delete of one post, meet
 * the same codes as a `403`, which `checkError` turns into a new `/auth/me`
 * read, so the selected rows' do too.
 *
 * A set of any text, because an envelope's code is any text from the network;
 * `satisfies` keeps each entry a code that the server sends.
 */
const FORBIDDING_CODES: ReadonlySet<string> = new Set([
  "forbidden",
  "user.own_state",
  "user.admin_account",
  "user.last_admin",
  "post.published_locked",
] satisfies ErrorCode[])

/** A record of a bulk step, as the notices name it. */
export interface BulkTrashRow {
  /** Its type, an ra-core resource. */
  readonly resource: string
  /** Its id, unique only within its type. */
  readonly recordId: number
  /** Its name, or `null` to name it by its id. */
  readonly label: string | null
}

/** A record that the server left as it was, and why. */
interface RefusedRow {
  /** The record. */
  readonly row: BulkTrashRow
  /** The reason. */
  readonly refusal: NonNullable<TrashStepOutcome["refusal"]>
}

/** What the server did with the records, each in their order. */
export interface BulkTrashOutcome {
  /** The records whose step was done. */
  readonly done: readonly BulkTrashRow[]
  /** The records that the server refused. */
  readonly refused: readonly RefusedRow[]
}

/** Options of {@link useBulkTrashStep}. */
export interface BulkTrashStepOptions {
  /** The step. */
  readonly step: BulkTrashStep
  /** The records, at most 100, taken in this order. */
  readonly rows: readonly BulkTrashRow[]
  /**
   * The ra-core resource whose handlers take the step: the global trash, or
   * the records' own resource.
   */
  readonly through: string
  /**
   * Shows the outcome in place of the notices of this module, also when the
   * button that took the step is gone by then.
   */
  readonly onOutcome?: (outcome: BulkTrashOutcome) => void
}

/**
 * The text that names a record: its label, as `recordLabel` shows it (a
 * canteen day's as `2026. 09. 01.`, research: DECISIONS R66 (D304)), or its
 * id for people in the global trash, which does not show their names.
 *
 * @param row - the record: its type, its id and its label.
 * @returns the text.
 */
export function trashRowLabel({
  resource,
  label,
  recordId,
}: Pick<BulkTrashRow, "resource" | "label" | "recordId">): string {
  return label === null ? `#${recordId}` : recordLabel(resource, label)
}

/**
 * Names records where their type is not in view.
 *
 * @returns a function that gives a record's type and label, as in
 *   „Címke: Sport”.
 */
export function useTrashRowName(): (row: BulkTrashRow) => string {
  const t = useT()
  const typeName = useGetResourceLabel()
  return (row) =>
    t("trash.record", {
      type: typeName(row.resource, 1),
      name: trashRowLabel(row),
    })
}

/**
 * The refused records of a step, in a notice.
 *
 * @param props.step - the refused step.
 * @param props.refused - the records, with their reasons.
 * @returns a list, which scrolls when it is long.
 */
export function RefusedRecords({
  step,
  refused,
}: {
  readonly step: BulkTrashStep
  readonly refused: readonly RefusedRow[]
}) {
  const t = useT()
  const nameOf = useTrashRowName()
  return (
    <ScrollingText>
      <p>{t(`trash.${step}.refused`)}</p>
      <ul className="list-disc pl-4">
        {refused.map(({ row, refusal }) => {
          const reason = envelopeMessage(refusal)
          return (
            <li key={`${row.resource}/${row.recordId}`}>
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
    </ScrollingText>
  )
}

/**
 * Prepares one step of some records.
 *
 * @param options - see {@link BulkTrashStepOptions}.
 * @returns the function that takes it, and whether it is under way. `take`
 *   tells its caller whether the server did it for every record.
 */
export function useBulkTrashStep({
  step,
  rows,
  through,
  onOutcome,
}: BulkTrashStepOptions): TrashStepState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const logoutIfAccessDenied = useLogoutIfAccessDenied()
  const lists = useRef<Promise<void>>(undefined)
  const { isClosed, press } = usePressOnce()

  const readAgain = (taken: readonly BulkTrashRow[]) =>
    readListsAgain(
      queryClient,
      taken.map(({ resource }) => resource)
    )

  const notifyOutcome = ({ done, refused }: BulkTrashOutcome) => {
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
      toast.error(
        <RefusedRecords step={step} refused={refused} />,
        LASTING_NOTICE
      )
    }
  }

  const { mutate } = useMutation({
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async (taken: readonly BulkTrashRow[]) => {
      const records = taken.map(({ resource, recordId }) => ({
        resource,
        id: recordId,
      }))
      const { data }: { data: unknown } = await dataProvider[METHODS[step]](
        through,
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
      lists.current = readAgain(taken)
      const showOutcome = onOutcome ?? notifyOutcome
      showOutcome({ done, refused })
      const forbidden = refused.find(({ refusal }) =>
        FORBIDDING_CODES.has(refusal.error)
      )
      if (forbidden !== undefined) {
        // Signs out only if the session has ended meanwhile.
        void logoutIfAccessDenied(refusalError(403, forbidden.refusal))
      }
    },
    onError: (error, taken) => {
      notifyRejection(error)
      // A request that failed half-way may have done its first records.
      void readAgain(taken)
    },
  })

  return {
    take: (onOver) => {
      press((end) => {
        mutate(rows, {
          onSettled: (outcomes, error) => {
            const isDone =
              outcomes?.every(({ refusal }) => refusal === null) === true
            onOver?.(isDone)
            // A refusal of one record opens the button at once, too: the
            // record stays, and the focus goes back to the button.
            end(error, isDone ? lists.current : undefined)
          },
        })
      })
    },
    isPending: isClosed,
  }
}
