/**
 * „Deaktiválás” and „Aktiválás” of the accounts (parity NEW-10; ADR 0006 §7):
 * one button in a row of the list and on the account's page, and one for the
 * list's selected rows, with which the accounts of those who left are
 * deactivated at the start of a school year.
 *
 * - A deactivation ends the account's sessions, so it asks first. An activation
 *   asks nothing.
 * - Who may do it is asked of `authProvider.canAccess`, as everything else
 *   (ADR 0007 §7): not one's own account, and an admin's only as an admin. The
 *   server decides, and its refusal is a notification.
 * - A step is based on the version of the account that the button was shown
 *   with: when the account was saved meanwhile, the server refuses it
 *   (`409 record_changed`, ADR 0064), and the screen reads the account again,
 *   so the next click is based on what it shows then. The bulk step of the
 *   selected rows states no version.
 * - Of the selected rows, only the active ones count: the filter by the last
 *   sign-in also finds the accounts of earlier years. The button shows when
 *   every one of those may be deactivated, as the bulk delete does.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { UserCheck, UserX } from "lucide-react"
import {
  useAuthProvider,
  useDataProvider,
  useListContext,
  useNotify,
  useRecordContext,
} from "ra-core"
import { useRef } from "react"

import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import type { UserResponse } from "@/bindings/UserResponse"
import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { dropUnusedCopy, readListsAgain } from "@/resources/trash/trash-cache"
import { AskFirstButton } from "@/resources/trash/TrashButtons"
import { useBulkTrashStep } from "@/resources/trash/use-bulk-trash-step"
import type { TrashStepState } from "@/resources/trash/use-trash-step"
import { usePressOnce } from "@/resources/use-press-once"

import { USERS_RESOURCE } from "./user-handlers"

/**
 * Whether the signed-in account may deactivate, or activate, every one of some
 * accounts.
 *
 * Not ra-core's `useCanAccess`, which caches an answer under the record's id,
 * where the question whether the account may be edited has its own. The key
 * starts like ra-core's, so a change of the signed-in account's access asks
 * again (`auth/access-checks.ts`).
 *
 * @param users - the accounts, as stored.
 * @returns the answer; `false` until it is there, and when a question failed.
 */
function useMayChangeState(users: readonly UserResponse[]): boolean {
  const authProvider = useAuthProvider()
  const records = users.map(({ id, email, roles }) => ({
    id,
    email,
    roles,
    toggled: "active",
  }))
  const { data } = useQuery({
    queryKey: [...CAN_ACCESS_QUERY_KEY, "state", records],
    queryFn: async () => {
      const answers = await Promise.all(
        records.map((record) =>
          authProvider?.canAccess?.({
            resource: USERS_RESOURCE,
            action: "edit",
            record,
          })
        )
      )
      return answers.every((answer) => answer === true)
    },
  })
  return data === true
}

/** A change of one account's state, as it was asked for. */
interface StateChange {
  /** The step, and the data provider's method that takes it. */
  readonly step: "deactivate" | "activate"
  /** The account's name, for the notice. */
  readonly name: string
  /**
   * The version of the account that the button was shown with: a step over
   * a newer one is refused, and the screen reads the account again (ADR 0064).
   */
  readonly version: string
}

/**
 * Prepares the step that changes an account's state: deactivates an active
 * one, and activates a deactivated one.
 *
 * @param user - the account, as stored.
 * @returns the function that takes it, and whether it is under way.
 */
function useStateStep({
  id,
  name,
  active,
  version,
}: UserResponse): TrashStepState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()

  const reads = useRef<Promise<unknown>>(undefined)
  const { isClosed, press } = usePressOnce()

  const { mutate } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    // The step and the name come as the mutation's variables, never from this
    // render: react-query hands the options of a later render to a mutation
    // that is under way, and a list read meanwhile may already show the
    // account in its new state, which would name the opposite step.
    mutationFn: async ({ step, version: shown }: StateChange) => {
      const { data }: { data: Partial<UserResponse> } = await dataProvider[
        step
      ](USERS_RESOURCE, { id, version: shown })
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return data.id !== undefined
    },
    onSuccess: (done, { step, name: asked }) => {
      if (!done) {
        return
      }
      // The list's next read would otherwise keep this copy, in its old
      // state, for the account's page to open with (ra-core's `useGetList`
      // fills a cached copy only where there is none). The copy of a page
      // that is open stays, and is read again below.
      dropUnusedCopy(queryClient, USERS_RESOURCE, String(id))
      notify(`trash.${step}.done`, {
        type: "success",
        messageArgs: { name: asked },
      })
    },
    // A newer version of the account (`409 record_changed`) is one of them: its
    // notice says so, and the read below shows the account as it is now.
    onError: notifyRejection,
    // After a refusal too: the account may have changed meanwhile.
    onSettled: () => {
      reads.current = Promise.all([
        readListsAgain(queryClient, [USERS_RESOURCE]),
        queryClient.invalidateQueries({
          queryKey: [USERS_RESOURCE, "getOne", { id: String(id) }],
        }),
      ])
    },
  })

  return {
    take: (onOver) => {
      const change: StateChange = {
        step: active ? "deactivate" : "activate",
        name,
        version,
      }
      press((end) => {
        mutate(change, {
          onSettled: (done, error) => {
            onOver?.(done === true)
            end(error, reads.current)
          },
        })
      })
    },
    isPending: isClosed,
  }
}

/**
 * {@link AccountStateButton} of one account.
 *
 * @param props.user - the account, not in the trash.
 * @returns the button, or nothing for an account whose state may not change.
 */
function StateButton({ user }: { readonly user: UserResponse }) {
  const t = useT()
  const mayChange = useMayChangeState([user])
  const step = useStateStep(user)
  if (!mayChange) {
    return null
  }
  return user.active ? (
    <AskFirstButton
      label="trash.deactivate.action"
      icon={UserX}
      question="trash.deactivate.question"
      values={{ name: user.name }}
      consequence="trash.deactivate.consequence"
      step={step}
    />
  ) : (
    <Button
      type="button"
      variant="outline"
      className="cursor-pointer"
      disabled={step.isPending}
      onClick={() => {
        step.take()
      }}
    >
      <UserCheck />
      {t("trash.activate.action")}
    </Button>
  )
}

/**
 * „Deaktiválás” of the active account in the record context, or „Aktiválás” of
 * the deactivated one.
 *
 * @returns the button; nothing for an account in the trash, and for one whose
 *   state the signed-in account may not change.
 */
export function AccountStateButton() {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null ? (
    <StateButton key={user.id} user={user} />
  ) : null
}

/** Props of {@link DeactivateSelectedButton}. */
export interface DeactivateSelectedButtonProps {
  /** The list's selected accounts, at most 100. */
  readonly users: readonly UserResponse[]
}

/**
 * „Deaktiválás” in the toolbar of the list's selected rows.
 *
 * @param props - see {@link DeactivateSelectedButtonProps}.
 * @returns the button, or nothing when no active account is selected, or one
 *   that the signed-in account may not deactivate.
 */
export function DeactivateSelectedButton({
  users,
}: DeactivateSelectedButtonProps) {
  const { onUnselectItems } = useListContext()
  const active = users.filter((user) => user.active)
  const mayDeactivate = useMayChangeState(active)
  const step = useBulkTrashStep({
    step: "deactivate",
    rows: active.map(({ id, name }) => ({
      resource: USERS_RESOURCE,
      recordId: id,
      label: name,
    })),
    through: USERS_RESOURCE,
  })
  if (active.length === 0 || !mayDeactivate) {
    return null
  }
  const isOne = active.length === 1
  return (
    <AskFirstButton
      label="trash.deactivate.action"
      icon={UserX}
      question={
        isOne ? "trash.deactivate.question" : "trash.deactivate.question_many"
      }
      values={isOne ? { name: active[0].name } : { count: active.length }}
      consequence={
        isOne
          ? "trash.deactivate.consequence"
          : "trash.deactivate.consequence_many"
      }
      step={step}
      // Unlike deleted rows, they stay in the list. After a refusal they stay
      // selected, and the refused ones are the active ones among them.
      onDone={onUnselectItems}
    />
  )
}
