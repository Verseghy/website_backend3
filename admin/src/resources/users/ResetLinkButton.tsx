/**
 * „Jelszó-visszaállító link” on an account's pages (parity AUTH-05, AUTH-09;
 * ADR 0006 §5): issues a one-time link with which the person sets a new
 * password, and shows it once.
 *
 * - The dialog says first what issuing does: the earlier link and the
 *   account's sessions end.
 * - The link is shown in the same dialog, which a click beside it does not
 *   close, because nothing can show the link again. Closing the dialog forgets
 *   it: it is in no cache and no notification.
 * - Who may issue one is asked of `authProvider.canAccess`, as everything else
 *   (ADR 0007 §7). The server decides, and its refusal is a notification.
 *   A refusal that says the account changed since the page read it makes the
 *   page read it again, so that the button follows the account as it is.
 */
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query"
import { Copy, KeyRound } from "lucide-react"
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
import { useNotifyRejection } from "@/resources/notify-rejection"

import { USERS_RESOURCE } from "./user-handlers"

/**
 * The refusals of an issue after which the page reads the account again: each
 * can mean that the account is no longer what the page shows. It got the
 * `admin` role, or another role or grant that the signed-in account lacks
 * (ADR 0062 §2), or it went to the trash, since the page read it. The other
 * refusals leave the account as it was read: `user.own_credential` is about
 * whose account it is, and a network failure says nothing about it.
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
 * {@link useMayIssueCredential}, which then hides the button, and an account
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
 * again (`auth/access-checks.ts`).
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
 * The issued link, with its copy button and its expiry.
 *
 * @param props.issued - the server's answer.
 * @returns the field and the texts under it.
 */
function IssuedLink({ issued }: { readonly issued: ResetLinkResponse }) {
  const t = useT()
  const id = useId()
  const [copy, setCopy] = useState<"copied" | "copy_failed">()

  async function copyLink() {
    try {
      // Missing outside a secure context, and refused without permission:
      // both end in the catch, and the link can be copied by hand.
      await navigator.clipboard.writeText(issued.link)
      setCopy("copied")
    } catch {
      setCopy("copy_failed")
    }
  }

  return (
    <div className="flex flex-col gap-2">
      <Label htmlFor={id}>{t("resources.users.reset_link.link")}</Label>
      <div className="flex gap-2">
        <Input
          id={id}
          readOnly
          value={issued.link}
          onFocus={(event) => {
            event.currentTarget.select()
          }}
        />
        <Button type="button" variant="outline" onClick={() => void copyLink()}>
          <Copy aria-hidden />
          {t("resources.users.reset_link.copy")}
        </Button>
      </div>
      <p className="text-sm text-muted-foreground">
        {t("resources.users.reset_link.expires", {
          until: formatInstant(issued.expires_at),
        })}
      </p>
      {/* Always there: a screen reader announces only a change inside it. */}
      <p role="status" className="text-sm">
        {copy === undefined ? null : t(`resources.users.reset_link.${copy}`)}
      </p>
    </div>
  )
}

/**
 * The button and its dialog, for an account that may get a link.
 *
 * @param props.user - the account.
 * @returns the button.
 */
function IssueResetLink({ user }: { readonly user: UserResponse }) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const notifyRejection = useNotifyRejection()
  const refreshHistory = useRefreshHistory()
  const readAgainWhenStale = useReadAgainWhenStale(user.id)
  const [isOpen, setIsOpen] = useState(false)
  const {
    data: issued,
    mutate: issue,
    isPending,
    reset: forget,
  } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    // The link leaves the mutation cache with the dialog.
    gcTime: 0,
    mutationFn: async () => {
      const { data }: { data: Partial<ResetLinkResponse> } =
        await dataProvider.issueResetLink(USERS_RESOURCE, { id: user.id })
      const { link, expires_at } = data
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      return link === undefined || expires_at === undefined
        ? null
        : { link, expires_at }
    },
    onSuccess: (answer) => {
      if (answer === null) {
        setIsOpen(false)
      } else {
        // The edit page shows the account's activity.
        refreshHistory({ resource: USERS_RESOURCE, id: user.id })
      }
    },
    onError: (error) => {
      setIsOpen(false)
      notifyRejection(error)
      readAgainWhenStale(error)
    },
  })
  const isIssued = issued !== undefined && issued !== null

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
        <KeyRound aria-hidden />
        {t("resources.users.reset_link.title")}
      </Button>
      <Dialog
        open={isOpen}
        disablePointerDismissal={isIssued}
        onOpenChange={(open) => {
          // A link that is on its way would be lost with the dialog.
          if (!isPending) {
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
            <DialogTitle>{t("resources.users.reset_link.title")}</DialogTitle>
            <DialogDescription>
              {t(
                isIssued
                  ? "resources.users.reset_link.once"
                  : "resources.users.reset_link.ask",
                { name: user.name }
              )}
            </DialogDescription>
          </DialogHeader>
          {isIssued ? <IssuedLink issued={issued} /> : null}
          <DialogFooter>
            <Button
              type="button"
              variant="outline"
              disabled={isPending}
              onClick={() => {
                setIsOpen(false)
              }}
            >
              {t(isIssued ? "ra.action.close" : "ra.action.cancel")}
            </Button>
            {isIssued ? null : (
              <Button
                type="button"
                disabled={isPending}
                onClick={() => {
                  issue()
                }}
              >
                {t("resources.users.reset_link.issue")}
              </Button>
            )}
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </>
  )
}

/**
 * The button of one account, once it is known that it may get a link.
 *
 * @param props.user - the account.
 * @returns the button, or nothing.
 */
function GatedResetLink({ user }: { readonly user: UserResponse }) {
  return useMayIssueCredential(user) ? <IssueResetLink user={user} /> : null
}

/**
 * „Jelszó-visszaállító link” of the account in the record context.
 *
 * @returns the button; nothing for an account in the trash, and for one that
 *   the signed-in account may not issue a credential for.
 */
export function ResetLinkButton() {
  const user = useRecordContext<UserResponse>()
  return user?.deleted_at === null ? (
    <GatedResetLink key={user.id} user={user} />
  ) : null
}
