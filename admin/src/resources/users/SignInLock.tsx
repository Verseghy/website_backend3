/**
 * „Bejelentkezési zárolás” on an account's page, and „Zárolás feloldása”,
 * which ends it (parity AUTH-03; ADR 0006 §5, ADR 0023 §3).
 *
 * - The field shows whether failed sign-ins lock the account's e-mail address
 *   now, and until when, as the server's clock and rules judge it
 *   (`GET /api/admin/users/{id}/sign-in-lock`). The lock is no member of the
 *   account's record, which the list and every write answer too, so the page
 *   asks for it on its own, and only for an account that is not in the trash.
 * - A lock ends by itself. While one runs, the page asks again every minute,
 *   so that it does not show an ended lock for long: the browser's clock is
 *   never compared with the end, because a PC may have a wrong one. A
 *   temporary password issued on the page ends it too (ADR 0070 §3), and the
 *   page then asks at once (`CredentialButtons.tsx`, {@link signInLockKey}).
 * - Under a running lock the field says what the unlock does not end: the
 *   lock of a client address, or of its IPv6 network, whose failures fill its
 *   window for every account tried from there.
 * - Who may clear it is asked of `authProvider.canAccess`, as everything else
 *   (ADR 0007 §7): never one's own lock, whose page shows it without the
 *   button, an admin's only as an admin, and only the lock of an account none
 *   of whose permissions the signed-in account lacks (ADR 0071). The server
 *   decides, and its refusal is a notification; one that says the account
 *   changed since the page read it makes the page read it again. The unlock
 *   asks nothing first: it ends no session and takes nothing away. It
 *   forgets the failures even when the lock ran out just before the click,
 *   and the server writes its entry then too, so „Zárolás feloldva” is true
 *   either way.
 * - The unlock states no version and notes no own save
 *   (`data-provider/stale-save.ts`): it writes no column of the account, so
 *   the account's version stays the one that the page read, and its
 *   „Deaktiválás” or „Aktiválás” after the unlock is based on it (ADR 0064
 *   §1, §4, as a draft's new preview link, ADR 0068).
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { LockOpen } from "lucide-react"
import {
  HttpError,
  useAuthProvider,
  useDataProvider,
  useNotify,
  useRecordContext,
} from "ra-core"

import { parseErrorEnvelope } from "@/api/error-envelope"
import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { SignInLockResponse } from "@/bindings/SignInLockResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { RecordField } from "@/components/admin"
import { Button } from "@/components/ui/button"
import { replaceCached } from "@/data-provider/admin-query-client"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { usePressOnce } from "@/resources/use-press-once"

import { USERS_RESOURCE } from "./user-handlers"

/** How often a running lock is asked again: the shortest lock is a minute. */
export const LOCK_REFRESH_MS = 60_000

/**
 * The refusals of an unlock after which the page reads the account again: it
 * got the `admin` role, or another role or permission that the signed-in
 * account lacks (ADR 0071 §2), or it went to the trash, since the page read
 * it. `user.own_unlock` is about whose account it is, and leaves the account
 * as it was read.
 */
const STALE_ACCOUNT_REFUSALS: readonly string[] = [
  "user.admin_unlock",
  "user.more_rights_unlock",
  "not_found",
] satisfies readonly ErrorCode[]

/**
 * The query key of an account's lock.
 *
 * @param id - the account's id.
 * @returns the key.
 */
export function signInLockKey(id: number) {
  return [USERS_RESOURCE, "signInLock", id] as const
}

/**
 * Reads a data-provider answer of a lock: ra-core answers a call that ended
 * in a sign-out with `{ data: {} }`.
 *
 * @param data - the `data` of the answer.
 * @returns the lock, or `null` for that empty answer.
 */
function answered(
  data: Partial<SignInLockResponse>
): SignInLockResponse | null {
  const { locked_until } = data
  return locked_until === undefined ? null : { locked_until }
}

/**
 * The account's lock, while its page is open.
 *
 * @param id - the account's id.
 * @returns react-query's answer: the lock, `null` after a sign-out.
 */
function useSignInLock(id: number) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery({
    queryKey: signInLockKey(id),
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getSignInLock(USERS_RESOURCE, {
        id,
        signal,
      })
      return answered(data)
    },
    // A failure is shown at once: an account that went to the trash stays
    // gone.
    retry: false,
    // Without a network it fails at once, as any other request.
    networkMode: "always",
    refetchInterval: (query) =>
      typeof query.state.data?.locked_until === "string"
        ? LOCK_REFRESH_MS
        : false,
  })
}

/**
 * Whether the signed-in account may clear `user`'s lock.
 *
 * Not ra-core's `useCanAccess`, which caches an answer under the record's id,
 * where the question whether the account may be edited has its own. The key
 * starts like ra-core's, so a change of the signed-in account's access asks
 * again (`auth/access-checks.ts`).
 *
 * The question holds the account's roles and extra permissions, which the
 * rule weighs against the signed-in account's own (ADR 0071 §2), so a change
 * of either asks again.
 *
 * @param user - the account, as stored.
 * @returns the answer; `false` until it is there, and when the question failed.
 */
function useMayUnlock({
  id,
  email,
  roles,
  extra_permissions,
}: UserResponse): boolean {
  const authProvider = useAuthProvider()
  const record = { id, email, roles, extra_permissions, unlock: true }
  const { data } = useQuery({
    queryKey: [...CAN_ACCESS_QUERY_KEY, "unlock", record],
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
 * „Zárolás feloldása” of a locked account.
 *
 * @param props.user - the account, as stored.
 * @returns the button.
 */
function UnlockButton({ user }: { readonly user: UserResponse }) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const { id, name } = user
  const { isClosed, press } = usePressOnce()
  const { mutate: unlock } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async () => {
      const { data } = await dataProvider.unlock(USERS_RESOURCE, { id })
      return answered(data)
    },
    onSuccess: (lock) => {
      if (lock === null) {
        return
      }
      replaceCached(queryClient, signInLockKey(id), lock)
      // The account's activity holds the entry.
      refreshHistory({ resource: USERS_RESOURCE, id })
      notify("resources.users.sign_in_lock.unlocked", {
        type: "success",
        messageArgs: { name },
      })
    },
    onError: (error) => {
      notifyRejection(error)
      // The lock may have ended or changed meanwhile.
      void queryClient.invalidateQueries({ queryKey: signInLockKey(id) })
      const code =
        error instanceof HttpError
          ? parseErrorEnvelope(error.body)?.error
          : undefined
      if (code !== undefined && STALE_ACCOUNT_REFUSALS.includes(code)) {
        // Read again, the account's roles and extra permissions come into the
        // access question, which then hides the button, and an account in
        // the trash shows as one. ra-core keys a record by its id as text
        // (`useGetOne`).
        void queryClient.invalidateQueries({
          queryKey: [USERS_RESOURCE, "getOne", { id: String(id) }],
        })
      }
    },
  })

  return (
    <div>
      <Button
        type="button"
        variant="outline"
        disabled={isClosed}
        onClick={() => {
          press((end) => {
            unlock(undefined, {
              onSettled: (_lock, error) => {
                end(error)
              },
            })
          })
        }}
      >
        <LockOpen aria-hidden />
        {t("resources.users.sign_in_lock.unlock")}
      </Button>
    </div>
  )
}

/**
 * The lock of one account, with the button and what it leaves.
 *
 * @param props.user - the account, not in the trash.
 * @returns the lock's state, or the words for a read that failed.
 */
function LockState({ user }: { readonly user: UserResponse }) {
  const t = useT()
  const { data: lock, isError } = useSignInLock(user.id)
  const mayUnlock = useMayUnlock(user)
  if (isError) {
    return (
      <p className="text-sm text-destructive">
        {t("resources.users.sign_in_lock.load_failed")}
      </p>
    )
  }
  if (lock === undefined || lock === null) {
    return null
  }
  if (lock.locked_until === null) {
    return <span>{t("resources.users.sign_in_lock.none")}</span>
  }
  return (
    <div className="flex flex-col gap-2">
      <span>
        {t("resources.users.sign_in_lock.until", {
          until: formatInstant(lock.locked_until),
        })}
      </span>
      <p className="text-sm text-muted-foreground">
        {t("resources.users.sign_in_lock.help")}
      </p>
      {mayUnlock ? <UnlockButton user={user} /> : null}
    </div>
  )
}

/**
 * „Bejelentkezési zárolás” of the account in the record context.
 *
 * @returns the field; nothing for an account in the trash, which cannot sign
 *   in, and whose lock the server does not answer.
 */
export function SignInLockField() {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null ? (
    <RecordField<UserResponse>
      source="sign_in_lock"
      render={(record) => <LockState key={record.id} user={record} />}
    />
  ) : null
}
