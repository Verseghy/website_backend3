/**
 * One invented record of every resource, as the admin API answers it, for the
 * tests that open every form or every list (`src/resources/form-fields.test.tsx`,
 * `src/resources/list-cells.test.tsx`).
 *
 * Each text that a person writes comes from the caller's `text`, so a test
 * chooses how long it is, and finds it on the page by the name of its member.
 * A new member of an answer fails the type check here until it has a value; a
 * text of a person must then come from `text` too, which
 * `list-cells.test.tsx` checks.
 */
import type { BannerResponse } from "@/bindings/BannerResponse"
import type { CanteenDayResponse } from "@/bindings/CanteenDayResponse"
import type { ColleagueResponse } from "@/bindings/ColleagueResponse"
import type { DiaktollIssueResponse } from "@/bindings/DiaktollIssueResponse"
import type { DishResponse } from "@/bindings/DishResponse"
import type { EventResponse } from "@/bindings/EventResponse"
import type { AuthorResponse } from "@/bindings/AuthorResponse"
import type { LabelResponse } from "@/bindings/LabelResponse"
import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaTrashEntryResponse } from "@/bindings/MediaTrashEntryResponse"
import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import type { NoticeResponse } from "@/bindings/NoticeResponse"
import type { PageResponse } from "@/bindings/PageResponse"
import type { PermissionResponse } from "@/bindings/PermissionResponse"
import type { PostResponse } from "@/bindings/PostResponse"
import type { RoleResponse } from "@/bindings/RoleResponse"
import type { SiteSettingsResponse } from "@/bindings/SiteSettingsResponse"
import type { TrashRecordResponse } from "@/bindings/TrashRecordResponse"
import type { UserResponse } from "@/bindings/UserResponse"

/** The version of every sample. */
const version = "2026-11-30T08:00:00.000001Z"

/**
 * The samples, by ra-core resource; every id that is a number is 1.
 *
 * @param text - gives the text of a member, by its name.
 * @returns the records.
 */
export function sampleRecords(text: (member: string) => string) {
  const deleted = {
    at: "2026-12-01T08:00:00Z",
    by: { kind: "user", name: text("deleted.by"), active: true },
  } as const
  return {
    labels: { id: 1, name: text("name"), color: "#1E88E5", version },
    authors: {
      id: 1,
      name: text("name"),
      description: text("description"),
      image: null,
      version,
    },
    posts: {
      id: 1,
      title: text("title"),
      description: text("description"),
      color: "#1E88E5",
      index_image: "/storage/posts_images/index/2a3b.png",
      images: [],
      label_ids: [1],
      author_id: 1,
      author_name: text("author_name"),
      featured: false,
      date: "2026-10-24",
      published: false,
      version,
    },
    pages: {
      id: 1,
      title: text("title"),
      slug: text("slug"),
      internal_note: text("internal_note"),
      seo_description: text("seo_description"),
      published: true,
      public_url: "https://www.example.test/pages/proba",
      version,
      updated_at: "2026-11-30T08:00:00Z",
      has_menu_item: true,
    },
    menu_items: {
      id: 1,
      name: text("name"),
      kind: "internal_link",
      page_id: null,
      page_title: null,
      page_hidden: false,
      link: `/${text("link")}`,
      parent_id: null,
      parent_name: null,
      position: 0,
      version,
      updated_at: "2026-11-30T08:00:00Z",
    },
    colleagues: {
      id: 1,
      name: text("name"),
      jobs: text("jobs"),
      subjects: text("subjects"),
      roles: text("roles"),
      awards: text("awards"),
      image: null,
      category: "teachers",
      version,
    },
    events: {
      id: 1,
      title: text("title"),
      description: text("description"),
      color: "#1E88E5",
      starts_at: "2026-09-01 08:00:00",
      ends_at: "2026-09-01 09:00:00",
      version,
    },
    notices: {
      id: 1,
      message: text("message"),
      link: `/${text("link")}`,
      priority: "low",
      visible_until: null,
      version,
    },
    dishes: { id: 1, name: text("name"), course: "soup", version },
    canteen_days: {
      id: 1,
      date: "2026-09-01",
      weekday: "tuesday",
      dishes: [
        { id: 1, name: text("dishes.0.name"), course: "soup" },
        { id: 2, name: text("dishes.1.name"), course: "dessert" },
      ],
      dish_ids: [1, 2],
      version,
    },
    diaktoll_issues: {
      id: 1,
      title: text("title"),
      date: "2026-09-01",
      pdf: "uploads/diaktoll/proba.pdf",
      pdf_src: "/storage/uploads/diaktoll/proba.pdf",
      cover_image: null,
      cover_image_src: null,
      published: true,
      version,
    },
    banners: {
      id: 1,
      image: "uploads/partnerek/logo.png",
      image_src: "/storage/uploads/partnerek/logo.png",
      alt: text("alt"),
      link: `/${text("link")}`,
      height: null,
      visible: true,
      position: 0,
      version,
    },
    users: {
      id: 1,
      name: text("name"),
      email: text("email"),
      roles: ["writer"],
      extra_permissions: [],
      active: true,
      totp_enabled: false,
      last_login_at: null,
      deleted_at: null,
      version,
    },
    site_settings: {
      id: 1,
      address: text("address"),
      phones: [{ number: "56/123-456", label: text("phones.0.label") }],
      contact_email: text("contact_email"),
      footer_email: text("footer_email"),
      om_identifier: "001234",
      version,
    },
    media: {
      id: `uploads/${text("name")}`,
      name: text("name"),
      kind: "folder",
      size: null,
      modified_at: "2026-11-30T08:00:00Z",
      src: null,
      public_url: null,
    },
    media_trash: {
      id: 1,
      path: `uploads/${text("path")}`,
      name: text("name"),
      kind: "folder",
      size: null,
      deleted,
    },
    trash: { resource: "labels", id: 1, label: text("label"), deleted },
    activity: {
      id: 1,
      occurred_at: "2026-11-30T08:00:00Z",
      actor: { kind: "user", name: text("actor"), active: true },
      action: "update",
      entity_type: "labels",
      entity_id: 1,
      label: text("label"),
      record_state: "live",
      old_path: null,
      new_path: null,
      client_address: null,
      changed_fields: ["name"],
      revision_no: 1,
      parent_change: null,
    },
    roles: {
      id: 1,
      name: "writer",
      permissions: ["edit posts"],
      user_count: 1,
    },
    permissions: { id: "edit posts", roles: ["writer"], extra_user_count: 0 },
  } satisfies {
    labels: LabelResponse
    authors: AuthorResponse
    posts: PostResponse
    pages: PageResponse
    menu_items: MenuItemResponse
    colleagues: ColleagueResponse
    events: EventResponse
    notices: NoticeResponse
    dishes: DishResponse
    canteen_days: CanteenDayResponse
    diaktoll_issues: DiaktollIssueResponse
    banners: BannerResponse
    users: UserResponse
    site_settings: SiteSettingsResponse
    media: MediaEntryResponse
    media_trash: MediaTrashEntryResponse
    trash: TrashRecordResponse
    activity: LogEntryResponse
    roles: RoleResponse
    permissions: PermissionResponse
  }
}

/** The samples of {@link sampleRecords}. */
export type SampleRecords = ReturnType<typeof sampleRecords>
