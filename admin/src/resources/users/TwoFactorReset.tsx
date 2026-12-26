/**
 * Two-factor sign-in on an account's page (parity NEW-09; ADR 0006 §6):
 * whether it is on, and „Kétlépcsős azonosítás alaphelyzetbe állítása”, with
 * which an account manager resets it for a person who lost both the
 * authenticator app and the recovery codes ("Lost device and lost codes").
 *
 * - The reset clears the account's secret and recovery codes and ends its
 *   sessions, so it asks first. The person then signs in with the password
 *   alone, and turns two-factor on again on the own account page.
 * - The button shows only while two-factor is on: there is nothing to reset
 *   otherwise, and the server would refuse it (`409 totp.not_enabled`).
 * - Who may reset it is asked of `authProvider.canAccess`, as everything else
 *   (ADR 0007 §7): not one's own, which the own account page turns off with
 *   a code, an admin's only as an admin, and only for an account none of
 *   whose permissions the signed-in account lacks (`check_two_factor_reset`,
 *   ADR 0078 §1). The server decides, and its refusal is a notification. A
 *   refusal that says the account changed since the page read it makes the
 *   page read it again, so that the field and the button follow the account
 *   as it is.
 * - The reset states no version: it is an account event, which changes no
 *   field of the account's form (ADR 0064).
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { ShieldOff } from "lucide-react"
import {
  HttpError,
  useAuthProvider,
  useDataProvider,
  useNotify,
  useRecordContext,
} from "ra-core"
import { useRef } from "react"

import { parseErrorEnvelope } from "@/api/error-envelope"
import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { UserResponse } from "@/bindings/UserResponse"
import { Badge } from "@/components/ui/badge"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { AskFirstButton } from "@/resources/trash/TrashButtons"
import type { TrashStepState } from "@/resources/trash/use-trash-step"
import { usePressOnce } from "@/resources/use-press-once"

import { USERS_RESOURCE } from "./user-handlers"

/**
 * The refusals of a reset after which the page reads the account again: each
 * can mean that the account is no longer what the page shows. It got the
 * `admin` role, or another role or extra permission that the signed-in
 * account lacks (ADR 0062 §2's comparison), its two-factor sign-in was reset
 * or turned off meanwhile (in another tab, or by its person), or it went to
 * the trash. The other refusals leave the account as it was read:
 * `user.own_totp_reset` is about whose account it is, and a network failure
 * says nothing about it. A read after a network failure would even send the
 * user away: ra-core's show page leaves for the list when a read of its
 * record fails.
 */
const STALE_ACCOUNT_REFUSALS: readonly string[] = [
  "user.admin_account",
  "user.more_rights",
  "totp.not_enabled",
  "not_found",
] satisfies readonly ErrorCode[]

/**
 * Whether the signed-in account may reset the two-factor sign-in of `user`.
 *
 * Not ra-core's `useCanAccess`, which caches an answer under the record's id,
 * where the question whether the account may be edited has its own. The key
 * starts like ra-core's, so a change of the signed-in account's access asks
 * again (`auth/access-checks.ts`). The question holds the account's roles and
 * extra permissions, which the rule weighs against the signed-in account's
 * own, so a change of either asks again too.
 *
 * @param user - the account, as stored.
 * @returns the answer; `false` until it is there, and when the question failed.
 */
function useMayResetTwoFactor({
  id,
  email,
  roles,
  extra_permissions,
}: UserResponse): boolean {
  const authProvider = useAuthProvider()
  const record = { id, email, roles, extra_permissions, totp_reset: true }
  const { data } = useQuery({
    queryKey: [...CAN_ACCESS_QUERY_KEY, "totp_reset", record],
    queryFn: async () =>
      (await authProvider?.canAccess?.({
        resource: USERS_RESOURCE,
        action: "edit",
        record,
      })) === true,
  })
  return data === true
}

/**
 * Prepares the reset of the two-factor sign-in of `user`.
 *
 * @param user - the account, as stored.
 * @returns the function that takes it, and whether it is under way.
 */
function useResetStep({ id, name }: UserResponse): TrashStepState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  // ra-core keys a record by its id as text (`useGetOne`); the prefix matches
  // the page's read, whatever `meta` it adds.
  const readAgain = () =>
    queryClient.invalidateQueries({
      queryKey: [USERS_RESOURCE, "getOne", { id: String(id) }],
    })
  const account = useRef<Promise<void>>(undefined)
  const { isClosed, press } = usePressOnce()

  const { mutate } = useMutation<boolean, Error, string>({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    // The name comes as the mutation's variable, never from this render:
    // react-query hands the options of a later render to a mutation that is
    // under way.
    mutationFn: async () => {
      const { data }: { data: Partial<UserResponse> } =
        await dataProvider.resetTwoFactor(USERS_RESOURCE, { id })
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return data.id !== undefined
    },
    onSuccess: (done, asked) => {
      if (!done) {
        return
      }
      notify("resources.users.two_factor.done", {
        type: "success",
        messageArgs: { name: asked },
      })
      // The page shows two-factor off, and the account's activity the reset.
      account.current = readAgain()
      refreshHistory({ resource: USERS_RESOURCE, id })
    },
    onError: (error) => {
      notifyRejection(error)
      const code =
        error instanceof HttpError
          ? parseErrorEnvelope(error.body)?.error
          : undefined
      if (code !== undefined && STALE_ACCOUNT_REFUSALS.includes(code)) {
        void readAgain()
      }
    },
  })

  return {
    take: (onOver) => {
      press((end) => {
        mutate(name, {
          onSettled: (done, error) => {
            onOver?.(done === true)
            end(error, account.current)
          },
        })
      })
    },
    isPending: isClosed,
  }
}

/**
 * The button and its question, for an account whose two-factor sign-in is on.
 *
 * @param props.user - the account.
 * @returns the button, or nothing for an account that the signed-in account
 *   may not reset.
 */
function ResetButton({ user }: { readonly user: UserResponse }) {
  const mayReset = useMayResetTwoFactor(user)
  const step = useResetStep(user)
  return mayReset ? (
    <AskFirstButton
      label="resources.users.two_factor.reset"
      icon={ShieldOff}
      question="resources.users.two_factor.question"
      values={{ name: user.name }}
      consequence="resources.users.two_factor.consequence"
      step={step}
    />
  ) : null
}

/**
 * „Kétlépcsős azonosítás alaphelyzetbe állítása” of the account in the record
 * context.
 *
 * @returns the button; nothing for an account in the trash or with two-factor
 *   off, and for one whose two-factor sign-in the signed-in account may not
 *   reset.
 */
export function TwoFactorResetButton() {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null && user.totp_enabled ? (
    <ResetButton key={user.id} user={user} />
  ) : null
}

/**
 * Shows whether an account's two-factor sign-in is on, in words.
 *
 * @param props.user - the account.
 * @returns the badge.
 */
export function TwoFactorStatus({ user }: { readonly user: UserResponse }) {
  const t = useT()
  return user.totp_enabled ? (
    <Badge variant="secondary">{t("resources.users.two_factor.on")}</Badge>
  ) : (
    <Badge variant="outline">{t("resources.users.two_factor.off")}</Badge>
  )
}
