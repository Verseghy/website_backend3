/**
 * The admin root: the kit's `<Admin>` configured for backend3.
 *
 * Every dependency (providers, source commit) arrives as a prop from the
 * composition root (`main.tsx`), so tests mount the same component with stubs
 * and a memory router.
 *
 * Every page needs a session (`requireAuth`, ADR 0006): before it renders
 * the layout, ra-core asks the auth provider's `checkAuth`, and without a
 * session it sends the visitor to the Hungarian sign-in screen
 * (`/admin/login`). After the sign-in it returns to the page the visitor
 * asked for. Only that screen and the page of a reset link
 * (`src/auth/ResetPasswordPage.tsx`), which is for someone who cannot sign
 * in, are outside the session.
 *
 * The signed-in pages keep the session alive while the user types or
 * clicks (ADR 0006 §1): the layout mounts the activity tracker, which calls
 * the auth provider's `refreshSession`, with the event target and the clock
 * that `main.tsx` passes.
 *
 * A session that ends under a signed-in page is renewed in place (ADR 0006,
 * "Follow-up work"): the layout mounts the session-expiry dialog over the
 * retry queue that `main.tsx` passes, the same queue that both providers
 * send through, and signs in again with the auth provider's
 * `resumeSession`. The page, and any form on it, stays mounted behind it.
 *
 * A sign-out puts the sign-in page on screen before ra-core empties its
 * caches, so the page being left never checks the session again: the router
 * provider of `src/auth/sign-in-navigation.ts`.
 *
 * The sidebar lists only the resources whose list the account may open: the
 * kit's `app-sidebar.tsx` asks `canAccess` for `list`, which the auth
 * provider answers from the access map of `/auth/me` (ADR 0007 §7). The
 * dashboard and the custom routes (the about page, the own account and the
 * own password change) are not resources and ask nothing. A resource page that the map
 * refuses goes to the Hungarian access-denied page, and one whose question
 * could not be answered to the authentication-error page
 * (`src/auth/AccessPages.tsx`).
 *
 * The resources are registered here, each with its screens from
 * `src/resources/<resource>/`; their data-provider handlers come from
 * `src/resources/handlers.ts`. So far the list, the page and the create and
 * edit forms of the posts („Bejegyzések”) and of the accounts
 * („Felhasználók”), the list and the create and edit forms of the labels
 * („Címkék”), of the authors („Szerzők”), of the pages („Oldalak”), of the
 * events („Események”), of the home page's notices („Értesítések”), of the
 * menu items („Információk menü”, a tree with the forms beside it), of the
 * canteen's dishes („Ételek”), of the colleagues („Munkatársak”) and of the
 * Diáktoll issues („Diáktoll-számok”), the list and the create and edit
 * forms of the partner banners („Partnerbannerek”), with „Fel” and „Le” in
 * the list, the list and the single-day create and edit form of the canteen
 * days („Menzanapok”), the canteen's week view („Heti étlap”), one ISO week
 * of days at a time, the lists of the roles („Szerepkörök”) and the
 * permissions („Jogosultságok”), the media library („Médiatár”), the global
 * trash („Lomtár”), the activity log („Tevékenységnapló”), and the site
 * settings („Oldalbeállítások”), one record that its list page edits.
 */
import type { QueryClient } from "@tanstack/react-query"
import { useCallback, useMemo, type ReactNode } from "react"
import {
  CustomRoutes,
  Resource,
  type DataProvider,
  type I18nProvider,
} from "ra-core"
import { Route } from "react-router-dom"

import { AboutPage } from "@/about/AboutPage"
import { AccessDeniedPage, AuthenticationErrorPage } from "@/auth/AccessPages"
import { ACCOUNT_PATH, AccountPage } from "@/auth/AccountPage"
import type { ActivityEventTarget } from "@/auth/activity-refresh"
import type { BackendAuthProvider } from "@/auth/auth-provider"
import {
  CHANGE_PASSWORD_PATH,
  ChangePasswordPage,
} from "@/auth/ChangePasswordPage"
import {
  RESET_PASSWORD_PATH,
  ResetPasswordPage,
} from "@/auth/ResetPasswordPage"
import type { SessionExpiry } from "@/auth/session-expiry"
import { withForcedPasswordChange } from "@/auth/ForcedPasswordChange"
import { useAdminRouterProvider } from "@/auth/sign-in-navigation"
import { createSignInPage } from "@/auth/SignInPage"
import { Admin } from "@/components/admin"
import { Dashboard } from "@/dashboard/Dashboard"
import { ABOUT_PATH } from "@/layout/AppFooter"
import { createAppLayout } from "@/layout/AppLayout"
import { ACTIVITY_RESOURCE } from "@/resources/activity/activity-handlers"
import { ActivityLogList } from "@/resources/activity/ActivityLogList"
import { AUTHORS_RESOURCE } from "@/resources/authors/author-handlers"
import { AuthorCreate, AuthorEdit } from "@/resources/authors/AuthorForm"
import { AuthorList } from "@/resources/authors/AuthorList"
import { CANTEEN_DAYS_RESOURCE } from "@/resources/canteen-days/canteen-day-handlers"
import {
  CanteenDayCreate,
  CanteenDayEdit,
  canteenDayRepresentation,
} from "@/resources/canteen-days/CanteenDayForm"
import { CanteenDayList } from "@/resources/canteen-days/CanteenDayList"
import { CANTEEN_WEEKS_RESOURCE } from "@/resources/canteen-weeks/canteen-week-handlers"
import { CanteenWeekPage } from "@/resources/canteen-weeks/CanteenWeekPage"
import { COLLEAGUES_RESOURCE } from "@/resources/colleagues/colleague-handlers"
import {
  ColleagueCreate,
  ColleagueEdit,
} from "@/resources/colleagues/ColleagueForm"
import { ColleagueList } from "@/resources/colleagues/ColleagueList"
import { BANNERS_RESOURCE } from "@/resources/banners/banner-handlers"
import { BannerCreate, BannerEdit } from "@/resources/banners/BannerForm"
import { BannerList } from "@/resources/banners/BannerList"
import { DIAKTOLL_ISSUES_RESOURCE } from "@/resources/diaktoll/diaktoll-handlers"
import {
  DiaktollIssueCreate,
  DiaktollIssueEdit,
} from "@/resources/diaktoll/DiaktollIssueForm"
import { DiaktollIssueList } from "@/resources/diaktoll/DiaktollIssueList"
import { DISHES_RESOURCE } from "@/resources/dishes/dish-handlers"
import { DishCreate, DishEdit } from "@/resources/dishes/DishForm"
import { DishList } from "@/resources/dishes/DishList"
import { EventCreate, EventEdit } from "@/resources/events/EventForm"
import { EVENTS_RESOURCE } from "@/resources/events/event-handlers"
import { EventList } from "@/resources/events/EventList"
import { LABELS_RESOURCE } from "@/resources/labels/label-handlers"
import { LabelCreate, LabelEdit } from "@/resources/labels/LabelForm"
import { LabelList } from "@/resources/labels/LabelList"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"
import { MediaLibrary } from "@/resources/media/MediaLibrary"
import { MEDIA_TRASH_ROUTE, MediaTrash } from "@/resources/media/MediaTrash"
import { MENU_ITEMS_RESOURCE } from "@/resources/menu-items/menu-item-handlers"
import { MenuTree } from "@/resources/menu-items/MenuTree"
import { NOTICES_RESOURCE } from "@/resources/notices/notice-handlers"
import { NoticeCreate, NoticeEdit } from "@/resources/notices/NoticeForm"
import { NoticeList } from "@/resources/notices/NoticeList"
import { PERMISSIONS_RESOURCE } from "@/resources/permissions/permission-handlers"
import { PermissionList } from "@/resources/permissions/PermissionList"
import { PAGES_RESOURCE } from "@/resources/pages/page-handlers"
import { PageCreate, PageEdit } from "@/resources/pages/PageForm"
import { PageList } from "@/resources/pages/PageList"
import { POSTS_RESOURCE } from "@/resources/posts/post-handlers"
import { PostCreate, PostEdit } from "@/resources/posts/PostForm"
import { PostList } from "@/resources/posts/PostList"
import { PostShow } from "@/resources/posts/PostShow"
import { ROLES_RESOURCE } from "@/resources/roles/role-handlers"
import { SITE_SETTINGS_RESOURCE } from "@/resources/site-settings/site-settings-handlers"
import { SiteSettingsPage } from "@/resources/site-settings/SiteSettingsPage"
import { RoleList } from "@/resources/roles/RoleList"
import { TRASH_RESOURCE } from "@/resources/trash/global-trash-handlers"
import { GlobalTrashList } from "@/resources/trash/GlobalTrashList"
import { USERS_RESOURCE } from "@/resources/users/user-handlers"
import { UserCreate, UserEdit } from "@/resources/users/UserForm"
import { UserList } from "@/resources/users/UserList"
import { UserShow } from "@/resources/users/UserShow"
import { ADMIN_BASENAME } from "@/router"

/** Props of {@link AdminApp}. */
export interface AdminAppProps {
  /** The data provider (`createDataProvider`). */
  readonly dataProvider: DataProvider
  /**
   * The auth provider (`createAuthProvider`), with the session refresh that
   * the activity tracker calls.
   */
  readonly authProvider: BackendAuthProvider
  /** The Hungarian i18n provider (`createI18nProvider`). */
  readonly i18nProvider: I18nProvider
  /**
   * ra-core's react-query client. `main.tsx` makes it, so that the auth
   * provider's `onAccessChange` can invalidate the cached `canAccess`
   * answers in it (`src/auth/access-checks.ts`).
   */
  readonly queryClient: QueryClient
  /** The build's raw `VITE_SOURCE_COMMIT`, for the source links. */
  readonly sourceCommit: string | undefined
  /**
   * Extra `<Route>` elements that only development builds register, inside
   * the layout (the clipboard recorder). `main.tsx` builds them behind a
   * build-time constant, so a production build passes nothing and carries
   * none of their code.
   */
  readonly developmentRoutes?: ReactNode
  /**
   * Where the activity tracker listens for typing and clicking; `main.tsx`
   * passes `window`, tests a stub.
   */
  readonly activityTarget: ActivityEventTarget
  /** The current time in milliseconds; `main.tsx` passes `Date.now`. */
  readonly now: () => number
  /**
   * The retry queue of the in-place sign-in (`createSessionExpiry`): the
   * same queue that `main.tsx` passes to both providers, so that their
   * `401`s wait for the dialog that the layout mounts.
   */
  readonly sessionExpiry: SessionExpiry
}

/**
 * Renders the admin. It must be mounted inside a react-router 7 router (see
 * `router.tsx`); otherwise ra-core would fall back to a hash router.
 *
 * @param props - see {@link AdminAppProps}.
 */
export function AdminApp({
  dataProvider,
  authProvider,
  i18nProvider,
  queryClient,
  sourceCommit,
  developmentRoutes,
  activityTarget,
  now,
  sessionExpiry,
}: AdminAppProps) {
  const refresh = useCallback(
    () => authProvider.refreshSession(),
    [authProvider]
  )
  const account = useCallback(
    () => authProvider.sessionAccount(),
    [authProvider]
  )
  const resume = useCallback(
    (password: string, code?: string) =>
      authProvider.resumeSession(password, code),
    [authProvider]
  )
  const layout = useMemo(
    () =>
      withForcedPasswordChange(
        createAppLayout(
          sourceCommit,
          { target: activityTarget, now, refresh },
          { expiry: sessionExpiry, account, resume }
        ),
        sourceCommit,
        authProvider
      ),
    [
      sourceCommit,
      activityTarget,
      now,
      refresh,
      sessionExpiry,
      account,
      resume,
      authProvider,
    ]
  )
  // Called here, in the data route's element, not below <Admin>: only here
  // does react-router honour the `flushSync` of its sign-in navigation
  // (`src/auth/sign-in-navigation.ts`).
  const routerProvider = useAdminRouterProvider(sessionExpiry)
  const signInPage = useMemo(
    () => createSignInPage(sourceCommit, () => authProvider.hadSession()),
    [sourceCommit, authProvider]
  )
  // The site settings' record has no field that names it, so it is named
  // by the resource's own name. One function for every render: ra-core
  // keeps it in the resource's definition.
  const siteSettingsName = useCallback(
    () =>
      i18nProvider.translate(`resources.${SITE_SETTINGS_RESOURCE}.name`, {
        smart_count: 1,
      }),
    [i18nProvider]
  )
  return (
    <Admin
      basename={ADMIN_BASENAME}
      routerProvider={routerProvider}
      dataProvider={dataProvider}
      authProvider={authProvider}
      i18nProvider={i18nProvider}
      queryClient={queryClient}
      layout={layout}
      loginPage={signInPage}
      // Without it ra-core would render the layout, the custom routes and
      // the not-found screen to a visitor without a session, and check
      // the session only on the dashboard and the resource pages.
      requireAuth
      // Where ra-core sends a page that canAccess refused, or could not
      // answer; without them both paths render nothing
      // (`src/auth/AccessPages.tsx`).
      accessDenied={AccessDeniedPage}
      authenticationError={AuthenticationErrorPage}
      dashboard={Dashboard}
      title={i18nProvider.translate("app.title")}
      // The kit otherwise loads a tracking image from marmelab's server in
      // production builds (admin.tsx, AdminUI): that would leak the admin's
      // host name and violate the admin CSP's `img-src 'self'` (ADR 0023 §6).
      disableTelemetry
    >
      {/* The resources: each one's handlers are registered in
          src/resources/handlers.ts, which main.tsx passes to the data
          provider. The sidebar lists one when canAccess lets the account
          list it. */}
      <Resource
        name={POSTS_RESOURCE}
        list={PostList}
        show={PostShow}
        create={PostCreate}
        edit={PostEdit}
        recordRepresentation="title"
      />
      <Resource
        name={LABELS_RESOURCE}
        list={LabelList}
        create={LabelCreate}
        edit={LabelEdit}
        recordRepresentation="name"
      />
      <Resource
        name={AUTHORS_RESOURCE}
        list={AuthorList}
        create={AuthorCreate}
        edit={AuthorEdit}
        recordRepresentation="name"
      />
      <Resource
        name={PAGES_RESOURCE}
        list={PageList}
        create={PageCreate}
        edit={PageEdit}
        recordRepresentation="title"
      />
      {/* The tree screen holds the create and edit forms in its pane
          (ADR 0018 §3.4), so it takes their addresses too: the flags tell
          ra-core that they exist without routes of their own, which would
          hide the tree. */}
      <Resource
        name={MENU_ITEMS_RESOURCE}
        list={MenuTree}
        hasCreate
        hasEdit
        recordRepresentation="name"
      />
      <Resource
        name={COLLEAGUES_RESOURCE}
        list={ColleagueList}
        create={ColleagueCreate}
        edit={ColleagueEdit}
        recordRepresentation="name"
      />
      <Resource
        name={EVENTS_RESOURCE}
        list={EventList}
        create={EventCreate}
        edit={EventEdit}
        recordRepresentation="title"
      />
      <Resource
        name={NOTICES_RESOURCE}
        list={NoticeList}
        create={NoticeCreate}
        edit={NoticeEdit}
        recordRepresentation="message"
      />
      <Resource
        name={DISHES_RESOURCE}
        list={DishList}
        create={DishCreate}
        edit={DishEdit}
        recordRepresentation="name"
      />
      {/* The sidebar lists the resources in the order of these children
          (ra-core registers each definition as it mounts), so the week view
          stands between the dishes and the canteen days, as the access table
          and hu.ts order them. */}
      <Resource name={CANTEEN_WEEKS_RESOURCE} list={CanteenWeekPage} />
      <Resource
        name={CANTEEN_DAYS_RESOURCE}
        list={CanteenDayList}
        create={CanteenDayCreate}
        edit={CanteenDayEdit}
        recordRepresentation={canteenDayRepresentation}
      />
      <Resource
        name={DIAKTOLL_ISSUES_RESOURCE}
        list={DiaktollIssueList}
        create={DiaktollIssueCreate}
        edit={DiaktollIssueEdit}
        recordRepresentation="title"
      />
      <Resource
        name={BANNERS_RESOURCE}
        list={BannerList}
        create={BannerCreate}
        edit={BannerEdit}
        recordRepresentation="alt"
      />
      <Resource name={ROLES_RESOURCE} list={RoleList} />
      <Resource name={PERMISSIONS_RESOURCE} list={PermissionList} />
      <Resource
        name={USERS_RESOURCE}
        list={UserList}
        show={UserShow}
        create={UserCreate}
        edit={UserEdit}
        recordRepresentation="name"
      />
      {/* An entry's id is its path, and a trashed item's its former path
          (the label of its „Fájl” row in the global trash): with the
          representation, the media trash is a type of record, which the
          type filters of the global trash and the activity log offer. The
          media trash's own screen is a route of the resource (ADR 0111). */}
      <Resource
        name={MEDIA_RESOURCE}
        list={MediaLibrary}
        recordRepresentation="id"
      >
        <Route path={MEDIA_TRASH_ROUTE} element={<MediaTrash />} />
      </Resource>
      <Resource name={TRASH_RESOURCE} list={GlobalTrashList} />
      <Resource name={ACTIVITY_RESOURCE} list={ActivityLogList} />
      {/* One record, which the list page edits: the flag tells ra-core,
          and so the activity log's links, that record 1 has an edit page,
          whose address the list route takes too. There is no create. The
          representation makes it a type of record, which the type filter
          of the activity log offers (recipe 14 step 3), and so does the
          trash's, where it finds nothing, as for any type without a trash;
          the page sets its own title and has no trail, so it shows there
          nowhere else. */}
      <Resource
        name={SITE_SETTINGS_RESOURCE}
        list={SiteSettingsPage}
        hasEdit
        recordRepresentation={siteSettingsName}
      />
      <CustomRoutes>
        <Route
          path={ABOUT_PATH}
          element={<AboutPage sourceCommit={sourceCommit} />}
        />
        <Route
          path={ACCOUNT_PATH}
          element={
            <AccountPage
              updateAccount={(request) => authProvider.updateAccount(request)}
              twoFactor={{
                startTotp: () => authProvider.startTotp(),
                confirmTotp: (request) => authProvider.confirmTotp(request),
                disableTotp: (request) => authProvider.disableTotp(request),
                regenerateRecoveryCodes: (request) =>
                  authProvider.regenerateRecoveryCodes(request),
              }}
            />
          }
        />
        <Route
          path={CHANGE_PASSWORD_PATH}
          element={
            <ChangePasswordPage
              changePassword={(request) => authProvider.changePassword(request)}
            />
          }
        />
        {developmentRoutes}
      </CustomRoutes>
      {/* Outside the layout, so ra-core shows it with and without a
          session. */}
      <CustomRoutes noLayout>
        <Route
          path={RESET_PASSWORD_PATH}
          element={
            <ResetPasswordPage
              sourceCommit={sourceCommit}
              resetPassword={(request) => authProvider.resetPassword(request)}
            />
          }
        />
      </CustomRoutes>
    </Admin>
  )
}
