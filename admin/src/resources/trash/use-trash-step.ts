/**
 * The one way the admin takes a trash step: `delete` (into the trash),
 * `restore` or `purge` (parity NEW-05; ADR 0011 §3, §6).
 *
 * A step of several records is `useBulkTrashStep`.
 *
 * Why not ra-core's `useDelete`: it knows only the delete, and what the admin
 * must do afterwards is the same for all three.
 *
 * - **The server answers first** (the `pessimistic` mode of every write,
 *   `admin/CLAUDE.md`, "One sign-out"), also when the browser is offline:
 *   react-query would hold the request back until the network returns, and
 *   send it then, whoever is signed in.
 * - **No list shows the record on the wrong side.** The lists of the resource
 *   and of the global trash are read again (`./trash-cache.ts`).
 * - **The record's own cached copy is dropped too**, once the page that shows
 *   it is gone. ra-core would open a deleted record's form from it. While the
 *   page is open the copy stays: a new reading would be a `404`. The list of
 *   the trash caches a copy again, with its `deleted`, which `ResourceEdit`
 *   does not keep a form for.
 * - **One press takes the step once** (`usePressOnce`): the server would refuse
 *   the second one, and the editor would read that the record is not found
 *   beside the notice that it was moved. The button stays closed until the
 *   lists were read again, which usually takes it away with the record.
 * - **A refusal is a notification** with the envelope's values, which stays
 *   when the answer is a `409` (`./refusal-notice.tsx`), and reads the
 *   lists again: the record may have changed sides meanwhile.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import { useDataProvider, type RaRecord } from "ra-core"
import { useEffect, useRef } from "react"

import type { AdminDataProvider } from "@/data-provider/data-provider"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { usePressOnce } from "@/resources/use-press-once"

import { useNotifyRefusedStep } from "./refusal-notice"
import { dropUnusedCopy, readListsAgain } from "./trash-cache"

/** A step of the trash, by its data-provider method. */
export type TrashStep = "delete" | "restore" | "purge"

/** Options of {@link useTrashStep}. */
export interface TrashStepOptions {
  /** The step. */
  readonly step: TrashStep
  /** The ra-core resource. */
  readonly resource: string
  /** The record. */
  readonly record: RaRecord
  /**
   * Called once the server has done it, also when the button that took the
   * step is gone by then.
   */
  readonly onDone: () => void
}

/** What {@link useTrashStep} returns. */
export interface TrashStepState {
  /**
   * Takes the step, unless it is under way.
   *
   * @param onOver - called once it is over, if the caller is still on screen
   *   then, with whether the server did it.
   */
  readonly take: (onOver?: (done: boolean) => void) => void
  /**
   * Whether the step is under way: until the server has refused it, or the
   * screen shows what it did.
   */
  readonly isPending: boolean
}

/**
 * Prepares one trash step of one record.
 *
 * @param options - see {@link TrashStepOptions}.
 * @returns the function that takes it, and whether it is under way.
 */
export function useTrashStep({
  step,
  resource,
  record,
  onDone,
}: TrashStepOptions): TrashStepState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notifyRefusal = useNotifyRefusedStep()
  const id = String(record.id)
  const isDone = useRef(false)
  const lists = useRef<Promise<void>>(undefined)
  const { isClosed, press } = usePressOnce()

  useEffect(
    () => () => {
      if (isDone.current) {
        queryClient.removeQueries({ queryKey: [resource, "getOne", { id }] })
      }
    },
    [queryClient, resource, id]
  )

  const { mutate } = useMutation({
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async () => {
      const { data }: { data: Partial<RaRecord> } =
        step === "delete"
          ? await dataProvider.delete(resource, {
              id: record.id,
              previousData: record,
            })
          : await dataProvider[step](resource, { id: record.id })
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return data.id !== undefined
    },
    onSuccess: (done) => {
      if (!done) {
        return
      }
      isDone.current = true
      dropUnusedCopy(queryClient, resource, id)
      lists.current = readListsAgain(queryClient, [resource])
      onDone()
    },
    onError: (error) => {
      notifyRefusal(error)
      void readListsAgain(queryClient, [resource])
    },
  })

  return {
    take: (onOver) => {
      press((end) => {
        mutate(undefined, {
          onSettled: (done, error) => {
            onOver?.(done === true)
            end(error, lists.current)
          },
        })
      })
    },
    isPending: isClosed,
  }
}
