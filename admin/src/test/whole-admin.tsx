/**
 * The whole admin over one sample record of every resource, for the tests that
 * go through all its forms or lists.
 */
import { cleanup, render, waitFor } from "@testing-library/react"
import { useResourceDefinitions } from "ra-core"
import { Route, RouterProvider, createMemoryRouter } from "react-router-dom"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { AccessAction } from "@/bindings/AccessAction"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

import type { SampleRecords } from "./sample-records"

/** Every action that the access map can name. */
const ACTIONS: AccessAction[] = [
  "list",
  "show",
  "create",
  "edit",
  "delete",
  "publish",
  "restore",
  "purge",
  "history",
]

/** The stored address of the signed-in account. */
export const OWN_EMAIL = "admin@example.test"

/** An invented admin, who may open every page. */
const ME: MeResponse = {
  pid: "0c9d1f5e-3b7a-4d28-9e61-5a8f2c4b7d10",
  name: "Próba Admin",
  email: OWN_EMAIL,
  scope: "admin",
  roles: ["admin"],
  permissions: ["edit posts", "publish posts"],
  is_admin: true,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: Object.fromEntries(
    Object.keys(createResourceHandlers()).map((name) => [name, ACTIONS])
  ),
}

/** The probe page's path below the admin's basename. */
const PROBE_PATH = "/screen-probe"

/** What the stub answers: a record of every resource, by its name. */
export type StubRecords = Readonly<Record<keyof SampleRecords, object>>

/** The records that the stub answers at a path of their own. */
const RECORD_PATHS: Readonly<Record<string, keyof SampleRecords>> = {
  "/media/trash": "media_trash",
}

/** A revision, with its fields. */
export type StubRevision = RevisionResponse & RevisionFieldsResponse

/** What a test wants otherwise than most do. */
export interface StubOptions {
  /**
   * The rows of a list, by its record and the list's query; the record alone
   * by default.
   */
  readonly rows?: (record: object, query: URLSearchParams) => readonly object[]
  /** The revisions of every record, newest first; none by default. */
  readonly revisions?: readonly StubRevision[]
  /**
   * The actions that the signed-in account may take, without the `admin` role;
   * by default it has the role and may take every one.
   */
  readonly actions?: readonly AccessAction[]
}

/**
 * The signed-in account.
 *
 * @param actions - the actions of an account without the `admin` role;
 *   `undefined` for the admin.
 * @returns what `/auth/me` answers.
 */
function accountWith(actions: readonly AccessAction[] | undefined): MeResponse {
  return actions === undefined
    ? ME
    : {
        ...ME,
        roles: ["writer"],
        is_admin: false,
        access: Object.fromEntries(
          Object.keys(ME.access).map((name) => [name, [...actions]])
        ),
      }
}

/** The screens that a registered resource has. */
export interface RegisteredScreens {
  /** The ra-core resource name. */
  readonly name: string
  /** Whether it has a list. */
  readonly hasList: boolean
  /** Whether it has a create page. */
  readonly hasCreate: boolean
  /** Whether it has an edit page. */
  readonly hasEdit: boolean
}

/**
 * Renders the screens of ra-core's resource definitions as JSON.
 *
 * @returns a `<pre>` with one {@link RegisteredScreens} per resource.
 */
function ScreenProbe() {
  const screens: RegisteredScreens[] = Object.values(
    useResourceDefinitions()
  ).map(({ name, hasList, hasCreate, hasEdit }) => ({
    name,
    hasList: hasList === true,
    hasCreate: hasCreate === true,
    hasEdit: hasEdit === true,
  }))
  return <pre data-testid="screen-probe">{JSON.stringify(screens)}</pre>
}

/** A mounted admin. */
export interface MountedAdmin {
  /** The page. */
  readonly container: HTMLElement
  /** The requests that the stub has no answer for, so far. */
  readonly unanswered: readonly string[]
}

/**
 * Mounts the admin at `entry`, instead of the one before, over a stub that
 * answers every read from `records`.
 *
 * @param entry - the page, below the admin's basename.
 * @param records - the records.
 * @param options - the lists' rows, the revisions and the account.
 * @returns the page.
 */
export function mountWholeAdmin(
  entry: string,
  records: StubRecords,
  { rows = (record) => [record], revisions = [], actions }: StubOptions = {}
): MountedAdmin {
  cleanup()
  const unanswered: string[] = []
  const page = (data: readonly object[]) =>
    Response.json({ data, total: data.length })
  const fetch: typeof globalThis.fetch = (input, init) => {
    const { pathname, searchParams } = new URL(
      String(input),
      "https://backend3.example"
    )
    const path = pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    const [segment = "", id, part, number] = path.slice(1).split("/")
    const own = RECORD_PATHS[path]
    const name = own ?? (segment.replaceAll("-", "_") as keyof SampleRecords)
    const answer = (): Response | undefined => {
      if (method !== "GET") {
        return undefined
      }
      if (path === "/auth/me") {
        return Response.json(accountWith(actions))
      }
      if (path === "/posts/defaults") {
        return Response.json({ date: "2026-07-15" })
      }
      if (path === "/dishes/picker") {
        return Response.json({ groups: [] })
      }
      if (path === "/activity/actors" || path === "/media/references") {
        return page([])
      }
      if (!Object.hasOwn(records, name)) {
        return undefined
      }
      const record: object = records[name]
      if (own !== undefined) {
        return page(rows(record, searchParams))
      }
      switch (part ?? (id === "1" ? "record" : id)) {
        case undefined:
          // The one record of the site settings has no list.
          return name === "site_settings"
            ? Response.json(record)
            : page(rows(record, searchParams))
        case "tree":
          return page([record])
        case "record":
          return Response.json(record)
        case "content":
          return Response.json({ content: "" })
        case "link":
          return Response.json({
            kind: "preview",
            url: "https://www.example.test/posts/proba",
          })
        case "revisions": {
          if (number === undefined) {
            return page(revisions)
          }
          const revision = revisions.find(
            ({ revision_no }) => String(revision_no) === number
          )
          return revision === undefined ? undefined : Response.json(revision)
        }
        case "activity":
        case "menu-items":
          return page([])
        default:
          return undefined
      }
    }
    const response = answer()
    if (response === undefined) {
      unanswered.push(`${method} ${path}`)
    }
    return Promise.resolve(
      response ??
        Response.json(
          { error: "not_found", description: "", field: null, params: {} },
          { status: 404 }
        )
    )
  }
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const providers = { apiBaseUrl: "/api/admin", fetch, sessionExpiry }
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          ...providers,
          resources: createResourceHandlers(),
        })}
        authProvider={createAuthProvider(providers)}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={createAdminQueryClient()}
        sourceCommit={undefined}
        developmentRoutes={
          <Route path={PROBE_PATH} element={<ScreenProbe />} />
        }
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [`/admin${entry}`] }
  )
  const { container } = render(<RouterProvider router={router} />)
  return { container, unanswered }
}

/**
 * The screens of every registered resource, read from ra-core.
 *
 * @param records - the records of the stub.
 * @returns the screens.
 */
export async function registeredScreens(
  records: StubRecords
): Promise<readonly RegisteredScreens[]> {
  const { container } = mountWholeAdmin(PROBE_PATH, records)
  const text = await waitFor(() => {
    const probe = container.querySelector('[data-testid="screen-probe"]')
    if (probe === null) {
      throw new Error("the probe page is not on screen yet")
    }
    return probe.textContent
  })
  return JSON.parse(text) as RegisteredScreens[]
}
