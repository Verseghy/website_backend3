/**
 * The forced password change („Jelszó módosítása”) and the guard that shows
 * it (ADR 0006 §4).
 *
 * An account with a temporary or too short password signs in to a session
 * that can only change the password. The guard wraps the layout, which holds
 * every signed-in page, so whatever address is opened shows this screen, and
 * the server refuses every other request of such a session anyway. The
 * address stays: after the change, the page that was asked for opens.
 *
 * The screen has neither the in-place sign-in nor the activity tracker of the
 * layout: the server does not extend this session, and the in-place sign-in
 * goes on only with a full one. When the session has ended, the sign-in page
 * follows. A page that is open when a sign-in in another tab leaves such a
 * session in the cookie gives way to this screen, with any unsaved form:
 * nothing could be saved under that session. A save of that page that is
 * refused gets no answer (`checkError` of `auth-provider.ts`), so it neither
 * signs out nor is reported as done.
 *
 * The new password must be another one (ADR 0061 §1): the server refuses the
 * current one again, at the input of the new password, and the screen stays.
 */
import { useEffect, useSyncExternalStore, type ComponentType } from "react"
import { useLogout, type CoreLayoutProps } from "ra-core"
import { toast } from "sonner"

import { Notification } from "@/components/admin/notification"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"
import { SourceLink } from "@/source-link/SourceLink"

import type { BackendAuthProvider } from "./auth-provider"
import { ChangePasswordCard } from "./ChangePasswordPage"
import { useSignOut } from "./use-sign-out"

/** What the guard needs of the auth provider. */
export type PasswordChangeSource = Pick<
  BackendAuthProvider,
  "passwordChangeDue" | "subscribePasswordChangeDue" | "changePassword"
>

/**
 * Wraps the layout in the guard.
 *
 * @param Layout - the layout of the signed-in pages (`createAppLayout`). It
 *   is not mounted while a password change is due.
 * @param sourceCommit - the build's raw `VITE_SOURCE_COMMIT`; see
 *   `SourceLink`.
 * @param authProvider - says whether a change is due, and sends it.
 * @returns a layout component for `<Admin layout>`.
 */
export function withForcedPasswordChange(
  Layout: ComponentType<CoreLayoutProps>,
  sourceCommit: string | undefined,
  authProvider: PasswordChangeSource
): ComponentType<CoreLayoutProps> {
  function GuardedLayout(props: CoreLayoutProps) {
    const due = useSyncExternalStore(
      authProvider.subscribePasswordChangeDue,
      authProvider.passwordChangeDue
    )
    // As the layout does (`AppLayout.tsx`), for the notices of the forced
    // screen. Here and not in that screen, whose own end must leave the
    // notice that the password has changed.
    useEffect(
      () => () => {
        toast.dismiss()
      },
      []
    )
    return due ? (
      <ForcedPasswordChange
        sourceCommit={sourceCommit}
        changePassword={authProvider.changePassword}
      />
    ) : (
      <Layout {...props} />
    )
  }
  return GuardedLayout
}

/** Props of {@link ForcedPasswordChange}. */
interface ForcedPasswordChangeProps {
  /** The build's raw `VITE_SOURCE_COMMIT`. */
  readonly sourceCommit: string | undefined
  /** Sends the change: the auth provider's `changePassword`. */
  readonly changePassword: PasswordChangeSource["changePassword"]
}

/**
 * The screen: the password form, the sign-out and the source link.
 *
 * @param props - see {@link ForcedPasswordChangeProps}.
 */
function ForcedPasswordChange({
  sourceCommit,
  changePassword,
}: ForcedPasswordChangeProps) {
  const t = useT()
  const { isClosed, signOut } = useSignOut()
  const logout = useLogout()
  return (
    <div className="flex min-h-svh flex-col">
      <main
        className="flex flex-1 items-center justify-center p-8"
        data-testid="forced-password-change"
      >
        <ChangePasswordCard
          intro="auth.change_password.forced_intro"
          changePassword={changePassword}
          // Nothing is left to end on the server.
          onSessionEnded={() => {
            void logout({}, undefined, false)
          }}
        >
          <Button
            type="button"
            variant="outline"
            className="cursor-pointer self-start"
            disabled={isClosed}
            onClick={signOut}
          >
            {t("ra.auth.logout")}
          </Button>
        </ChangePasswordCard>
      </main>
      <footer className="flex justify-center py-4 text-xs text-muted-foreground">
        <SourceLink
          className="underline-offset-4 hover:underline"
          sourceCommit={sourceCommit}
        >
          {t("app.footer.source_code")}
        </SourceLink>
      </footer>
      <Notification />
    </div>
  )
}
