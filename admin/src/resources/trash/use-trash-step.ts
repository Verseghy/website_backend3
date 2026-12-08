/**
 * The one way the admin takes a trash step: `delete` (into the trash),
 * `restore` or `purge` (parity NEW-05; ADR 0011 §3, §6).
 *
 * Why not ra-core's `useDelete`: it knows only the delete, and what the admin
 * must do afterwards is the same for all three.
 *
 * - **The server answers first** (the `pessimistic` mode of every write,
 *   `admin/CLAUDE.md`, "One sign-out"), also when the browser is offline:
 *   react-query would hold the request back until the network returns, and
 *   send it then, whoever is signed in.
 * - **No list shows the record on the wrong side.** The resource's lists on
 *   screen are read again, and the cached ones are dropped, so that a page
 *   that is opened next does not first show the old rows.
 * - **The record's own cached copy is dropped too**, once the page that shows
 *   it is gone. ra-core would open a deleted record's form from it. While the
 *   page is open the copy stays: a new reading would be a `404`. The list of
 *   the trash caches a copy again, with its `deleted`, which `ResourceEdit`
 *   does not keep a form for.
 * - **A refusal is a notification** with the envelope's values, and reads the
 *   lists again: the record may have changed sides meanwhile.
 */
import { useMutation, useQueryClient } from "@tanstack/react-query"
import { useDataProvider, type RaRecord } from "ra-core"
import { useEffect, useRef } from "react"

import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useNotifyRejection } from "@/resources/notify-rejection"

/** A step of the trash, by its data-provider method. */
export type TrashStep = "delete" | "restore" | "purge"

/** The ra-core reads that list the records of a resource. */
const LIST_READS = ["getList", "getMany", "getManyReference"]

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
   * Takes the step.
   *
   * @param onOver - called once it is over, if the caller is still on screen
   *   then, with whether the server did it.
   */
  readonly take: (onOver?: (done: boolean) => void) => void
  /** Whether the server's answer is awaited. */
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
  const notifyRejection = useNotifyRejection()
  const id = String(record.id)
  const isDone = useRef(false)

  useEffect(
    () => () => {
      if (isDone.current) {
        queryClient.removeQueries({ queryKey: [resource, "getOne", { id }] })
      }
    },
    [queryClient, resource, id]
  )

  const readListsAgain = () => {
    for (const read of LIST_READS) {
      const queryKey = [resource, read]
      queryClient.removeQueries({ queryKey, type: "inactive" })
      void queryClient.invalidateQueries({ queryKey })
    }
  }

  const { mutate, isPending } = useMutation({
    networkMode: "always",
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
      queryClient.removeQueries({
        queryKey: [resource, "getOne", { id }],
        type: "inactive",
      })
      readListsAgain()
      onDone()
    },
    onError: (error) => {
      notifyRejection(error)
      readListsAgain()
    },
  })

  return {
    take: (onOver) => {
      mutate(undefined, {
        onSettled: (done) => {
          onOver?.(done === true)
        },
      })
    },
    isPending,
  }
}
