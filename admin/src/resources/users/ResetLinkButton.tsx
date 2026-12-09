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
 */
import { useMutation, useQuery } from "@tanstack/react-query"
import { Copy, KeyRound } from "lucide-react"
import { useAuthProvider, useDataProvider, useRecordContext } from "ra-core"
import { useId, useState } from "react"

import { CAN_ACCESS_QUERY_KEY } from "@/auth/access-checks"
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
 * Whether the signed-in account may issue a credential for `user`.
 *
 * Not ra-core's `useCanAccess`, which caches an answer under the record's id,
 * where the question whether the account may be edited has its own. The key
 * starts like ra-core's, so a change of the signed-in account's access asks
 * again (`auth/access-checks.ts`).
 *
 * @param user - the account, as stored.
 * @returns the answer; `false` until it is there, and when the question failed.
 */
function useMayIssueCredential({ id, email, roles }: UserResponse): boolean {
  const authProvider = useAuthProvider()
  const record = { id, email, roles, credential: true }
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
