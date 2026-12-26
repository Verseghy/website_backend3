/**
 * „Jelszó-visszaállító link” and „Ideiglenes jelszó” on an account's pages
 * (parity AUTH-05, AUTH-09; ADR 0006 §5): the two credentials that an account
 * editor issues for another account, each shown once.
 *
 * - The one-time reset link lets the person set a new password; the account's
 *   password stays until then.
 * - The temporary password replaces the account's password at once, and opens
 *   only the forced password change, until it expires.
 *
 * Both buttons work alike, so they are one component with a kind:
 *
 * - The dialog says first what issuing does: what stops working, and that the
 *   account's sessions end.
 * - One press issues one (`usePressOnce`): each issue ends the credential
 *   before it, so of two the dialog could show the one that is dead. A dialog
 *   that is closed issues none while it fades out: nothing would show it.
 * - The credential is shown in the same dialog, which a click beside it does
 *   not close, because nothing can show it again. Closing the dialog forgets
 *   it: the dialog's own state is the one place that holds it, never a cache
 *   or a notification.
 * - Who may issue one is asked of `authProvider.canAccess`, as everything else
 *   (ADR 0007 §7), with one question for both, since one rule decides both
 *   (ADR 0062). The server decides, and its refusal is a notification. A
 *   refusal that says the account changed since the page read it makes the
 *   page read it again, so that the buttons follow the account as it is.
 * - An issue states no version of the account (ADR 0064): it is an account
 *   event, which leaves `updated_at` alone (ADR 0011 §4), so it neither
 *   depends on what the page shows nor moves the version that the account's
 *   edit form saves on.
 * - An issued temporary password also ends the lock that failed sign-ins put
 *   on the account's e-mail address (ADR 0070 §3), so the account's page reads
 *   its lock again (`SignInLock.tsx`), which would otherwise show the ended
 *   lock, and „Zárolás feloldása”, until its next read. A reset link ends the
 *   lock only when it is used, which this page does not see.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import {
  Copy,
  KeyRound,
  RectangleEllipsis,
  type LucideIcon,
} from "lucide-react"
import {
  HttpError,
  useAuthProvider,
  useDataProvider,
  useRecordContext,
} from "ra-core"
import { useId, useState } from "react"

import { parseErrorEnvelope } from "@/api/error-envelope"
import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { ResetLinkResponse } from "@/bindings/ResetLinkResponse"
import type { TemporaryPasswordResponse } from "@/bindings/TemporaryPasswordResponse"
import type { UserResponse } from "@/bindings/UserResponse"
import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { useRefreshHistory } from "@/resources/history/history-queries"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"
import { usePressOnce } from "@/resources/use-press-once"
import { cn } from "@/lib/utils"

import { signInLockKey } from "./SignInLock"
import { USERS_RESOURCE } from "./user-handlers"

/**
 * The credentials that an account editor issues, as the keys of their texts
 * under `resources.users` name them.
 */
export type CredentialKind = "reset_link" | "temporary_password"

/** An issued credential, whichever its kind. */
interface IssuedCredential {
  /** The link or the password, to be handed to the person. */
  readonly value: string
  /** When it stops working, as an RFC 3339 instant. */
  readonly expires_at: string
}

/** What differs between the kinds, apart from their texts. */
interface KindParts {
  /** The button's icon. */
  readonly icon: LucideIcon
  /**
   * Whether the value is shown in a monospaced font: a password is read and
   * typed character by character, a link is not.
   */
  readonly monospaced: boolean
  /**
   * Whether the issue itself ends the sign-in lock on the account's e-mail
   * address: a temporary password's does (ADR 0070 §3), a reset link's does
   * not, since only its use ends the lock (ADR 0066 §3).
   */
  readonly endsLock: boolean
  /**
   * Issues the credential through the data provider.
   *
   * @param dataProvider - the admin's data provider.
   * @param id - the account's id.
   * @returns the credential, or `null` when ra-core answered `{ data: {} }`,
   *   as it does for a call that ended in a sign-out.
   */
  readonly issue: (
    dataProvider: AdminDataProvider,
    id: number
  ) => Promise<IssuedCredential | null>
}

/** Each kind's parts. */
const KINDS: Readonly<Record<CredentialKind, KindParts>> = {
  reset_link: {
    icon: KeyRound,
    monospaced: false,
    endsLock: false,
    issue: async (dataProvider, id) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      const { data }: { data: Partial<ResetLinkResponse> } =
        await dataProvider.issueResetLink(USERS_RESOURCE, { id })
      const { link, expires_at } = data
      return link === undefined || expires_at === undefined
        ? null
        : { value: link, expires_at }
    },
  },
  temporary_password: {
    icon: RectangleEllipsis,
    monospaced: true,
    endsLock: true,
    issue: async (dataProvider, id) => {
      const { data }: { data: Partial<TemporaryPasswordResponse> } =
        await dataProvider.issueTemporaryPassword(USERS_RESOURCE, { id })
      const { password, expires_at } = data
      return password === undefined || expires_at === undefined
        ? null
        : { value: password, expires_at }
    },
  },
}

/**
 * The refusals of an issue after which the page reads the account again: each
 * can mean that the account is no longer what the page shows. It got the
 * `admin` role, or another role or grant that the signed-in account lacks
 * (ADR 0062 §2), or it went to the trash, since the page read it. The other
 * refusals leave the account as it was read: `user.own_credential` is about
 * whose account it is, and `server_busy` (a temporary password whose hash got
 * no hashing permit in time) and a network failure say nothing about it.
 */
const STALE_ACCOUNT_REFUSALS: readonly string[] = [
  "user.admin_account",
  "user.more_rights",
  "not_found",
] satisfies readonly ErrorCode[]

/**
 * Prepares the reading again of an account after a refused issue.
 *
 * Only after the refusals of {@link STALE_ACCOUNT_REFUSALS}: ra-core's show
 * and edit pages leave for the list, saying that the record does not exist,
 * when a read of the record fails, so a read after a network failure would
 * send the user away from an account that is still there. Read again, the
 * account's roles and extra permissions come into the access question of
 * {@link useMayIssueCredential}, which then hides the buttons, and an account
 * in the trash shows as one; the signed-in account's own permissions are the
 * auth provider's, which reads `/auth/me` again after every `403`.
 *
 * @param id - the account's id.
 * @returns the function that reads it again when `error` says so.
 */
function useReadAgainWhenStale(id: number): (error: Error) => void {
  const queryClient = useQueryClient()
  return (error) => {
    const code =
      error instanceof HttpError
        ? parseErrorEnvelope(error.body)?.error
        : undefined
    if (code !== undefined && STALE_ACCOUNT_REFUSALS.includes(code)) {
      // ra-core keys a record by its id as text (`useGetOne`); the prefix
      // matches both pages' reads, whatever `meta` they add.
      void queryClient.invalidateQueries({
        queryKey: [USERS_RESOURCE, "getOne", { id: String(id) }],
      })
    }
  }
}

/**
 * Whether the signed-in account may issue a credential for `user`.
 *
 * Not ra-core's `useCanAccess`, which caches an answer under the record's id,
 * where the question whether the account may be edited has its own. The key
 * starts like ra-core's, so a change of the signed-in account's access asks
 * again (`auth/access-checks.ts`). Both buttons ask the same question, so
 * react-query asks it once for both.
 *
 * The question holds the account's roles and extra permissions, which the
 * rule weighs against the signed-in account's own (ADR 0062), so a change of
 * either asks again.
 *
 * @param user - the account, as stored.
 * @returns the answer; `false` until it is there, and when the question failed.
 */
function useMayIssueCredential({
  id,
  email,
  roles,
  extra_permissions,
}: UserResponse): boolean {
  const authProvider = useAuthProvider()
  const record = { id, email, roles, extra_permissions, credential: true }
  const { data } = useQuery({
    queryKey: [...CAN_ACCESS_QUERY_KEY, "credential", record],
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
 * The issued credential, with its copy button and its expiry.
 *
 * @param props.kind - the credential's kind.
 * @param props.issued - the credential.
 * @returns the field and the texts under it.
 */
function IssuedValue({
  kind,
  issued,
}: {
  readonly kind: CredentialKind
  readonly issued: IssuedCredential
}) {
  const t = useT()
  const id = useId()
  const [copy, setCopy] = useState<"copied" | "copy_failed">()

  async function copyValue() {
    try {
      // Missing outside a secure context, and refused without permission:
      // both end in the catch, and the value can be copied by hand.
      await navigator.clipboard.writeText(issued.value)
      setCopy("copied")
    } catch {
      setCopy("copy_failed")
    }
  }

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={id}>{t(`resources.users.${kind}.value`)}</Label>
      <div className="flex gap-2">
        <Input
          id={id}
          readOnly
          value={issued.value}
          // A shown credential is nothing to check or to complete.
          spellCheck={false}
          autoComplete="off"
          className={cn(KINDS[kind].monospaced && "font-mono")}
          onFocus={(event) => {
            event.currentTarget.select()
          }}
        />
        <Button
          type="button"
          variant="outline"
          onClick={() => void copyValue()}
        >
          <Copy aria-hidden />
          {t(`resources.users.${kind}.copy`)}
        </Button>
      </div>
      <p className="text-sm text-muted-foreground">
        {t(`resources.users.${kind}.expires`, {
          until: formatInstant(issued.expires_at),
        })}
      </p>
      {/* Always there: a screen reader announces only a change inside it. */}
      <p role="status" className="text-sm">
        {copy === undefined ? null : t(`resources.users.${kind}.${copy}`)}
      </p>
    </div>
  )
}

/**
 * The button and its dialog, for an account that may get a credential.
 *
 * @param props.kind - the credential's kind.
 * @param props.user - the account.
 * @returns the button.
 */
function IssueCredential({
  kind,
  user,
}: {
  readonly kind: CredentialKind
  readonly user: UserResponse
}) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const readAgainWhenStale = useReadAgainWhenStale(user.id)
  const [isOpen, setIsOpen] = useState(false)
  const { isClosed, press } = usePressOnce()
  const [issued, setIssued] = useState<IssuedCredential | null>(null)
  const forget = () => {
    setIssued(null)
  }
  const { mutate: issue } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    // The credential goes to the dialog, and never into the mutation cache:
    // the result says only whether there is one.
    mutationFn: async () => {
      const answer = await KINDS[kind].issue(dataProvider, user.id)
      setIssued(answer)
      return answer !== null
    },
    onSuccess: (isThere) => {
      if (!isThere) {
        setIsOpen(false)
      } else {
        // The edit page shows the account's activity.
        refreshHistory({ resource: USERS_RESOURCE, id: user.id })
        if (KINDS[kind].endsLock) {
          // The show page shows the lock, which the issue ended; the edit
          // page reads none, so there is nothing to read again.
          void queryClient.invalidateQueries({
            queryKey: signInLockKey(user.id),
          })
        }
      }
    },
    onError: (error) => {
      setIsOpen(false)
      notifyRejection(error)
      readAgainWhenStale(error)
    },
  })
  const isIssued = issued !== null
  // The dialog can be closed as soon as the credential is in it.
  const isAwaited = isClosed && !isIssued
  const Icon = KINDS[kind].icon

  return (
    <>
      <Button
        type="button"
        variant="outline"
        onClick={() => {
          forget()
          setIsOpen(true)
        }}
      >
        <Icon aria-hidden />
        {t(`resources.users.${kind}.title`)}
      </Button>
      <Dialog
        open={isOpen}
        disablePointerDismissal={isIssued}
        onOpenChange={(open) => {
          // A credential that is on its way would be lost with the dialog.
          if (!isAwaited) {
            setIsOpen(open)
          }
        }}
        onOpenChangeComplete={(open) => {
          // Only now, or the question would flash up while the dialog closes.
          if (!open) {
            forget()
          }
        }}
      >
        {/* A name can be 191 characters without a space. */}
        <DialogContent className="wrap-anywhere">
          <DialogHeader>
            <DialogTitle>{t(`resources.users.${kind}.title`)}</DialogTitle>
            <DialogDescription>
              {t(
                isIssued
                  ? `resources.users.${kind}.once`
                  : `resources.users.${kind}.ask`,
                { name: user.name }
              )}
            </DialogDescription>
          </DialogHeader>
          {isIssued ? <IssuedValue kind={kind} issued={issued} /> : null}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={isAwaited}
              onClick={() => {
                setIsOpen(false)
              }}
            >
              {t(isIssued ? "ra.action.close" : "ra.action.cancel")}
            </Button>
            {isIssued ? null : (
              <Button
                type="button"
                disabled={isAwaited}
                onClick={() => {
                  // A dialog that is closed fades out, and its button with it.
                  if (!isOpen) {
                    return
                  }
                  press((end) => {
                    issue(undefined, {
                      onSettled: (_isThere, error) => {
                        end(error)
                      },
                    })
                  })
                }}
              >
                {t(`resources.users.${kind}.issue`)}
              </Button>
            )}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}

/**
 * The button of one account, once it is known that it may get a credential.
 *
 * @param props.kind - the credential's kind.
 * @param props.user - the account.
 * @returns the button, or nothing.
 */
function GatedCredential({
  kind,
  user,
}: {
  readonly kind: CredentialKind
  readonly user: UserResponse
}) {
  return useMayIssueCredential(user) ? (
    <IssueCredential kind={kind} user={user} />
  ) : null
}

/**
 * The button of a credential for the account in the record context.
 *
 * @param props.kind - the credential's kind.
 * @returns the button; nothing for an account in the trash, and for one that
 *   the signed-in account may not issue a credential for.
 */
function CredentialButton({ kind }: { readonly kind: CredentialKind }) {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null ? (
    <GatedCredential key={user.id} kind={kind} user={user} />
  ) : null
}

/**
 * „Jelszó-visszaállító link” of the account in the record context.
 *
 * @returns the button, or nothing (see {@link CredentialButton}).
 */
export function ResetLinkButton() {
  return <CredentialButton kind="reset_link" />
}

/**
 * „Ideiglenes jelszó” of the account in the record context.
 *
 * @returns the button, or nothing (see {@link CredentialButton}).
 */
export function TemporaryPasswordButton() {
  return <CredentialButton kind="temporary_password" />
}
