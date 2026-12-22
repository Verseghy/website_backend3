/**
 * The data-provider handlers of every resource the admin registers, by
 * ra-core resource name: what `main.tsx` passes to `createDataProvider` as
 * its `resources`.
 *
 * Why one function: the provider needs every resource's handlers in one
 * table, and `main.tsx`, the tests of the whole admin and the resource
 * coverage check (`resource-coverage.test.tsx`) must all build the same
 * one. The handlers take no `fetch` of their own: they send through the
 * provider's `request`, which calls the `fetch` that `main.tsx` gives the
 * provider and holds a `401` for the in-place sign-in (admin/CLAUDE.md,
 * "Data provider"). A slice that adds a resource adds its line here, next
 * to its `<Resource>` in `src/App.tsx`. The dashboard is the one name here that
 * is no resource: it has a handler and no `<Resource>`.
 */
import type { ResourceHandlers } from "@/data-provider/data-provider"

import {
  DASHBOARD,
  createDashboardHandlers,
} from "@/dashboard/dashboard-handlers"
import {
  ACTIVITY_RESOURCE,
  createActivityHandlers,
} from "./activity/activity-handlers"
import {
  AUTHORS_RESOURCE,
  createAuthorHandlers,
} from "./authors/author-handlers"
import {
  BANNERS_RESOURCE,
  createBannerHandlers,
} from "./banners/banner-handlers"
import {
  CANTEEN_DAYS_RESOURCE,
  createCanteenDayHandlers,
} from "./canteen-days/canteen-day-handlers"
import {
  CANTEEN_WEEKS_RESOURCE,
  createCanteenWeekHandlers,
} from "./canteen-weeks/canteen-week-handlers"
import {
  COLLEAGUES_RESOURCE,
  createColleagueHandlers,
} from "./colleagues/colleague-handlers"
import {
  DIAKTOLL_ISSUES_RESOURCE,
  createDiaktollIssueHandlers,
} from "./diaktoll/diaktoll-handlers"
import { DISHES_RESOURCE, createDishHandlers } from "./dishes/dish-handlers"
import { LABELS_RESOURCE, createLabelHandlers } from "./labels/label-handlers"
import { MEDIA_RESOURCE, createMediaHandlers } from "./media/media-handlers"
import {
  MENU_ITEMS_RESOURCE,
  createMenuItemHandlers,
} from "./menu-items/menu-item-handlers"
import { EVENTS_RESOURCE, createEventHandlers } from "./events/event-handlers"
import {
  NOTICES_RESOURCE,
  createNoticeHandlers,
} from "./notices/notice-handlers"
import { PAGES_RESOURCE, createPageHandlers } from "./pages/page-handlers"
import {
  PERMISSIONS_RESOURCE,
  createPermissionHandlers,
} from "./permissions/permission-handlers"
import { POSTS_RESOURCE, createPostHandlers } from "./posts/post-handlers"
import { ROLES_RESOURCE, createRoleHandlers } from "./roles/role-handlers"
import {
  SITE_SETTINGS_RESOURCE,
  createSiteSettingsHandlers,
} from "./site-settings/site-settings-handlers"
import {
  TRASH_RESOURCE,
  createGlobalTrashHandlers,
} from "./trash/global-trash-handlers"
import { USERS_RESOURCE, createUserHandlers } from "./users/user-handlers"

/**
 * Builds the handlers of every resource.
 *
 * @returns the handlers by resource name.
 */
export function createResourceHandlers(): Readonly<
  Record<string, ResourceHandlers>
> {
  return {
    [POSTS_RESOURCE]: createPostHandlers(),
    [LABELS_RESOURCE]: createLabelHandlers(),
    [AUTHORS_RESOURCE]: createAuthorHandlers(),
    [PAGES_RESOURCE]: createPageHandlers(),
    [MENU_ITEMS_RESOURCE]: createMenuItemHandlers(),
    [COLLEAGUES_RESOURCE]: createColleagueHandlers(),
    [EVENTS_RESOURCE]: createEventHandlers(),
    [NOTICES_RESOURCE]: createNoticeHandlers(),
    [DISHES_RESOURCE]: createDishHandlers(),
    [CANTEEN_WEEKS_RESOURCE]: createCanteenWeekHandlers(),
    [CANTEEN_DAYS_RESOURCE]: createCanteenDayHandlers(),
    [DIAKTOLL_ISSUES_RESOURCE]: createDiaktollIssueHandlers(),
    [BANNERS_RESOURCE]: createBannerHandlers(),
    [ROLES_RESOURCE]: createRoleHandlers(),
    [PERMISSIONS_RESOURCE]: createPermissionHandlers(),
    [USERS_RESOURCE]: createUserHandlers(),
    [MEDIA_RESOURCE]: createMediaHandlers(),
    [TRASH_RESOURCE]: createGlobalTrashHandlers(),
    [ACTIVITY_RESOURCE]: createActivityHandlers(),
    [SITE_SETTINGS_RESOURCE]: createSiteSettingsHandlers(),
    [DASHBOARD]: createDashboardHandlers(),
  }
}
