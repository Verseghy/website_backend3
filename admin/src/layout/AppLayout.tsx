/**
 * backend3's layout: the kit's `Layout` with the footer below the page
 * content, and with backend3's own user menu in the header.
 *
 * The footer goes into the kit layout's `footer` slot, after its `<main>`,
 * not into the page content: a `<footer>` inside `<main>` is a generic element
 * for assistive technology (HTML-AAM), and the page footer must be the
 * contentinfo landmark. The slot is a local change in the kit's `layout.tsx`
 * (see `src/components/admin/LOCAL_CHANGES.md`).
 *
 * The user menu goes into the layout's `userMenu` slot, the kit layout's
 * other local change, in place of the kit's `UserMenu`: its „Kijelentkezés”
 * must end the session on the server (`POST /api/admin/auth/logout`, ADR 0006
 * §2), and the kit's could not ask for that (`AppUserMenu.tsx` says why).
 *
 * The layout also mounts the session's activity tracker
 * (`SessionKeepAlive`, ADR 0006 §1) and the in-place sign-in
 * (`SessionExpiryDialog`, ADR 0006, "Follow-up work"): ra-core renders the
 * layout only with a session, so the tracker runs, and a `401` waits for the
 * dialog, exactly while a signed-in page is shown. The dialog sits beside
 * the page, not inside it, so the page and its open form stay mounted
 * behind it. Its „Kilépés” signs out the confirmed way
 * (`useConfirmedSignOut`), which needs ra-core's context, so the layout
 * builds that one at render.
 *
 * The page content also stands inside `CalendarClockProvider`
 * (`src/components/day-calendar/`), with the clock of the activity tracker,
 * the browser's, which `main.tsx` passes: a date input's calendar reads it
 * to choose the month that it opens on over an empty field, and for nothing
 * else.
 *
 * The kit's layout stands inside `NotificationClearanceProvider`
 * (`src/components/notification-clearance/`), which its notices and the
 * bars at the bottom of the screen share: while a page shows the toolbar of
 * a list's selected rows at the bottom centre, or a form's toolbar sticks to
 * the bottom or comes close to it, the notices stand above that bar.
 *
 * The layout also shows the notice of a save whose body the server changed
 * (`BodyChangesNotices`, editor.md §7.7): the save's answer may come after its
 * form has gone, while the layout stays.
 *
 * When the signed-in pages are left, the layout closes every open notice.
 * sonner keeps them in its module and shows them again in the next
 * `Toaster`, the sign-in page's and then the next account's: a notice can
 * name a record, or have a button that sends a request (`admin/CLAUDE.md`,
 * "One sign-out").
 */
import type { CoreLayoutProps } from "ra-core"
import { useEffect } from "react"
import { toast } from "sonner"

import {
  SessionExpiryDialog,
  type SessionExpiryOptions,
} from "@/auth/SessionExpiryDialog"
import {
  SessionKeepAlive,
  type SessionKeepAliveProps,
} from "@/auth/SessionKeepAlive"
import { useConfirmedSignOut } from "@/auth/use-sign-out"
import { Layout } from "@/components/admin/layout"
import { CalendarClockProvider } from "@/components/day-calendar/CalendarClock"
import { NotificationClearanceProvider } from "@/components/notification-clearance/NotificationClearance"
import { BodyChangesNotices } from "@/resources/BodyChangesNotice"

import { AccountMenuItem } from "./AccountMenuItem"
import { AppFooter } from "./AppFooter"
import { AppUserMenu } from "./AppUserMenu"
import { ChangePasswordMenuItem } from "./ChangePasswordMenuItem"

/**
 * Builds the layout component for one build's source commit, the session's
 * activity tracker and the in-place sign-in.
 *
 * ra-core expects a component type for `layout`, so all three are bound here
 * once at start-up instead of being read from the environment inside.
 *
 * @param sourceCommit - the build's raw `VITE_SOURCE_COMMIT`.
 * @param keepAlive - where the activity tracker listens, its clock, which a
 *   date input's calendar reads too, and the refresh it calls. The same
 *   values are passed to every render, so the tracker is not restarted
 *   while the layout stays mounted.
 * @param signInAgain - the retry queue and the auth provider's two calls
 *   that the in-place sign-in uses; the same values on every render, so the
 *   dialog stays registered with the queue while the layout is mounted. Its
 *   sign-out is ra-core's, built in the layout at render.
 * @returns a layout component for `<Admin layout>`.
 */
export function createAppLayout(
  sourceCommit: string | undefined,
  keepAlive: SessionKeepAliveProps,
  signInAgain: SessionExpiryOptions
) {
  function AppLayout({ children }: CoreLayoutProps) {
    const signOut = useConfirmedSignOut()
    // React runs this cleanup before the effects of the next page, in which
    // that page's `Toaster` would take the open notices over.
    useEffect(
      () => () => {
        toast.dismiss()
      },
      []
    )
    return (
      <>
        <SessionKeepAlive
          target={keepAlive.target}
          now={keepAlive.now}
          refresh={keepAlive.refresh}
        />
        <SessionExpiryDialog
          expiry={signInAgain.expiry}
          account={signInAgain.account}
          resume={signInAgain.resume}
          signOut={signOut}
        />
        <BodyChangesNotices />
        <NotificationClearanceProvider>
          <Layout
            footer={<AppFooter sourceCommit={sourceCommit} />}
            userMenu={
              <AppUserMenu>
                <AccountMenuItem />
                <ChangePasswordMenuItem />
              </AppUserMenu>
            }
          >
            <CalendarClockProvider now={keepAlive.now}>
              {children}
            </CalendarClockProvider>
          </Layout>
        </NotificationClearanceProvider>
      </>
    )
  }
  return AppLayout
}
