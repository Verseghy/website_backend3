/**
 * How many live posts use a label, in the question of its delete (parity
 * LBL-04; ADR 0011 §3): „Ezt a címkét N élő bejegyzés használja.”, and, in
 * the question of a delete of several selected labels, how many use at least
 * one of them, each post counted once: „A kijelölt címkéket N élő bejegyzés
 * használja.” ADR 0056 §3 gives that question their number, and its §4 keeps
 * the rest of ADR 0011, the warning included.
 *
 * Labels are tags, so a label that live posts carry may go to the trash: the
 * posts keep their links to it until its purge, and the public website stops
 * showing it on them. The question says how many posts that is, so that the
 * editor deletes knowing it.
 *
 * - The number is read when the question opens (`Confirm` renders its
 *   content only then) and never kept after it closes, so it is the number of
 *   that moment, posts trashed or labelled since the list loaded included.
 * - The question about one label asks for its own number: the row's
 *   „Törlés”, the edit page's, and „Törlés” of one selected row. The question
 *   about several asks for theirs (`DeleteSelectedButton`).
 * - One sentence serves every number, 0 included, as ADR 0011 §3 gives it:
 *   Hungarian keeps the noun singular after a numeral (ADR 0021 §2).
 * - A read that fails says so in the question and leaves the delete
 *   possible: the warning informs, it does not decide (the delete answers
 *   for itself, a `404` for a label that went to the trash meanwhile).
 */
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useDataProvider } from "ra-core"

import type { LabelUsageResponse } from "@/bindings/LabelUsageResponse"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import {
  MOVE_TO_TRASH,
  type DeleteConsequence,
  type DeleteDetailsProps,
  type DeleteManyDetailsProps,
} from "@/resources/trash/TrashButtons"

/**
 * Reads a data-provider answer of the usage: ra-core answers a call that
 * ended in a sign-out with `{ data: {} }`.
 *
 * @param data - the `data` of the answer.
 * @returns the number, or `null` for that empty answer.
 */
export function answeredUsage(
  data: Partial<LabelUsageResponse>
): number | null {
  return data.live_posts ?? null
}

/**
 * What every usage read shares: the number of the moment, and a failure
 * shown at once.
 */
const USAGE_QUERY = {
  // The number of the moment: nothing is kept once the question closes, so
  // the next one reads it again and shows nothing until the answer.
  gcTime: 0,
  // A failure is shown at once; the question stays usable.
  retry: false,
  // Without a network it fails at once, as any other request.
  networkMode: "always",
} as const

/** The messages of one of the two questions. */
interface UsageMessages {
  /** The warning, with `%{count}`. */
  readonly count: "trash.delete.label_usage" | "trash.delete.label_usage_many"
  /** What a failed read says. */
  readonly failed:
    "trash.delete.label_usage_failed" | "trash.delete.label_usage_failed_many"
}

/**
 * The line of the question: the warning, what failed, or nothing while the
 * number is read or after a read that ended in a sign-out.
 *
 * @param props.usage - the read.
 * @param props.messages - the question's messages.
 * @returns the paragraph.
 */
function UsageLine({
  usage,
  messages,
}: {
  readonly usage: UseQueryResult<number | null>
  readonly messages: UsageMessages
}) {
  const t = useT()
  // Always there, so that a screen reader announces the number when it
  // arrives inside the open question. A paragraph, not a second
  // `DialogDescription`: the dialog is described by its consequence.
  return (
    <p role="status" className="text-sm">
      {usage.isError
        ? t(messages.failed)
        : usage.data === undefined || usage.data === null
          ? null
          : t(messages.count, { count: usage.data })}
    </p>
  )
}

/**
 * The number of live posts of the label that the question is about, with
 * what the read did.
 *
 * @param props.resource - the ra-core resource, `labels`.
 * @param props.id - the label.
 * @returns the warning, nothing while the number is read, or what failed.
 */
export function LabelUsageWarning({ resource, id }: DeleteDetailsProps) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const usage = useQuery({
    queryKey: [resource, "usage", id] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getLabelUsage(resource, {
        id,
        signal,
      })
      return answeredUsage(data)
    },
    ...USAGE_QUERY,
  })
  return (
    <UsageLine
      usage={usage}
      messages={{
        count: "trash.delete.label_usage",
        failed: "trash.delete.label_usage_failed",
      }}
    />
  )
}

/**
 * The number of live posts that carry at least one of the selected labels,
 * each counted once, with what the read did.
 *
 * @param props.resource - the ra-core resource, `labels`.
 * @param props.ids - the selected labels.
 * @returns the warning, nothing while the number is read, or what failed.
 */
export function LabelsUsageWarning({ resource, ids }: DeleteManyDetailsProps) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const usage = useQuery({
    queryKey: [resource, "usage", "many", ids] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getLabelUsageOfMany(resource, {
        ids,
        signal,
      })
      return answeredUsage(data)
    },
    ...USAGE_QUERY,
  })
  return (
    <UsageLine
      usage={usage}
      messages={{
        count: "trash.delete.label_usage_many",
        failed: "trash.delete.label_usage_failed_many",
      }}
    />
  )
}

/**
 * What „Törlés” of labels does: the move to the trash, which leaves the links
 * of the labels' posts, and how many live posts use the label, or at least
 * one of the selected labels (ADR 0011 §3).
 */
export const LABEL_DELETE: DeleteConsequence = {
  ...MOVE_TO_TRASH,
  Details: LabelUsageWarning,
  DetailsMany: LabelsUsageWarning,
}
