/**
 * The whole admin over a fake admin API with labels, for the tests of the
 * label screens: `AdminApp` as `main.tsx` mounts it, on a memory router
 * built from the same route table, with the real auth provider and the data
 * provider with the handlers of `src/resources/handlers.ts`, all over one
 * `fetch` stub.
 *
 * The stub keeps the labels it is given and lists all of them, in that
 * order, whatever the sort and the search term: ordering, searching,
 * trimming and the field rules are the server's
 * (`tests/requests/admin_labels.rs`, `admin_labels_write.rs`, and the
 * Playwright suite against backend3). It stores every save but the one
 * that a test refuses with `refuseNext`. Every Hungarian key a screen looks
 * up must exist: the test setup fails a test on a missing one.
 */
import { QueryClient } from "@tanstack/react-query"
import { render } from "@testing-library/react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { vi } from "vitest"

import { AdminApp } from "@/App"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { LabelRequest } from "@/bindings/LabelRequest"
import type { LabelResponse } from "@/bindings/LabelResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

/** An invented account that may list, read, create and edit labels. */
export const LABEL_EDITOR: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit labels"],
  is_admin: false,
  access: { labels: ["list", "show", "create", "edit"] },
}

/**
 * How long a test waits for what follows a navigation: the page after a
 * save, or the list after a new page, sort or search term, which are in its
 * address. React renders a navigation as a transition, which other work may
 * hold back until it expires after five seconds, as long as the suite's
 * default wait; a loaded machine comes that far.
 */
export const AFTER_NAVIGATION = { timeout: 15_000 }

/**
 * A JSON answer.
 *
 * @param status - the HTTP status.
 * @param body - the body.
 * @returns a `Response`.
 */
function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), {
    status,
    headers: { "Content-Type": "application/json" },
  })
}

/** A label save that the fake API received. */
export interface ReceivedSave {
  /** `POST /labels` or `PUT /labels/7`, below the API base path. */
  readonly request: string
  /** The parsed body. */
  readonly body: unknown
}

/** A stored revision: what the list answers, and the label's fields. */
export interface StoredRevision extends RevisionResponse {
  /** The name and the colour that the label had. */
  readonly label: LabelRequest
}

/** The admin API as the label screens see it. */
export class FakeLabelsApi {
  /** Every save received, the refused ones included, in order. */
  readonly saves: ReceivedSave[] = []

  /**
   * Every label's revisions, newest first; none at the start. A `PUT` adds
   * one by {@link LABEL_EDITOR}.
   */
  readonly revisions: StoredRevision[] = []

  /** Every label's activity entries, newest first; none at the start. */
  readonly activity: ActivityEntryResponse[] = []

  /** The answer to the next label record or save request, if refused. */
  private refusal: (() => Response) | undefined

  /** What the next save waits for, if a test holds it. */
  private hold: Promise<void> | undefined

  /** The stored labels. */
  private readonly labels: LabelResponse[]

  /** The account `/auth/me` answers. */
  private readonly me: MeResponse

  /** The `fetch` stub both providers call. */
  readonly fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (path === "/auth/me") {
      return json(200, this.me)
    }
    if (path === "/labels" && method === "GET") {
      const page = Number(url.searchParams.get("page") ?? "1")
      const perPage = Number(url.searchParams.get("perPage") ?? "25")
      return json(200, {
        data: this.labels.slice((page - 1) * perPage, page * perPage),
        total: this.labels.length,
      })
    }
    if (method !== "GET") {
      const body: unknown = JSON.parse(String(init?.body))
      this.saves.push({ request: `${method} ${path}`, body })
      const hold = this.hold
      this.hold = undefined
      await hold
    }
    const refusal = this.refusal
    if (refusal !== undefined) {
      this.refusal = undefined
      return refusal()
    }
    if (path === "/labels" && method === "POST") {
      const label = { id: this.labels.length + 1, ...this.lastRequest() }
      this.labels.push(label)
      return json(201, label)
    }
    const history = /^\/labels\/\d+\/(revisions|activity)(?:\/(\d+))?$/.exec(
      path
    )
    if (history !== null) {
      return this.historyAnswer(history[1], history[2], url.searchParams)
    }
    const index = this.labels.findIndex(({ id }) => path === `/labels/${id}`)
    if (index !== -1) {
      if (method === "PUT") {
        const { id } = this.labels[index]
        this.labels[index] = { id, ...this.lastRequest() }
        this.revisions.unshift({
          revision_no: this.revisions.length + 1,
          created_at: "2026-11-30T08:00:00Z",
          reason: "update",
          actor: { kind: "user", name: LABEL_EDITOR.name, active: true },
          label: this.lastRequest(),
        })
      }
      return json(200, this.labels[index])
    }
    return json(404, {
      error: "not_found",
      description: "d",
      field: null,
      params: {},
    })
  })

  /**
   * @param labels - the labels stored at the start, with the ids 1, 2, ….
   * @param me - the account `/auth/me` answers.
   */
  constructor(labels: readonly LabelResponse[], me: MeResponse) {
    this.labels = [...labels]
    this.me = me
  }

  /**
   * Refuses the next request for a label record or a save.
   *
   * @param answer - makes the refusal; it may throw, as `fetch` does when
   *   the server cannot be reached.
   */
  refuseNext(answer: () => Response): void {
    this.refusal = answer
  }

  /**
   * Holds the answer to the next save back.
   *
   * @returns lets the answer go.
   */
  holdNextSave(): () => void {
    let letGo = () => {}
    this.hold = new Promise((resolve) => {
      letGo = resolve
    })
    return () => letGo()
  }

  /**
   * Changes a stored label, as another editor's save would.
   *
   * @param label - the label as it is from now on.
   */
  changeElsewhere(label: LabelResponse): void {
    this.labels[this.labels.findIndex(({ id }) => id === label.id)] = label
  }

  /**
   * The query strings of the label list's requests so far, in order.
   *
   * @returns each request's query, without the `?`.
   */
  listQueries(): string[] {
    return this.fetch.mock.calls
      .filter(([, init]) => (init?.method ?? "GET") === "GET")
      .map(([input]) => new URL(String(input), "https://backend3.example"))
      .filter((url) => url.pathname === "/api/admin/labels")
      .map((url) => url.search.replace(/^\?/, ""))
  }

  /**
   * The answer of a history route.
   *
   * @param list - `revisions` or `activity`.
   * @param number - the revision number of `revisions/{no}`, if any.
   * @param query - the request's query.
   * @returns one page of 25 rows, or the revision's fields.
   */
  private historyAnswer(
    list: string,
    number: string | undefined,
    query: URLSearchParams
  ): Response {
    if (number !== undefined) {
      const { name, color } = this.revisions.find(
        ({ revision_no }) => revision_no === Number(number)
      )!.label
      return json(200, {
        revision_no: Number(number),
        fields: [
          { name: "name", value: name },
          { name: "color", value: color },
        ],
      })
    }
    const rows = list === "revisions" ? this.revisions : this.activity
    const start = (Number(query.get("page")) - 1) * 25
    return json(200, {
      data: rows.slice(start, start + 25),
      total: rows.length,
    })
  }

  /**
   * The last save's fields, trimmed as the server stores them.
   *
   * @returns the stored name and colour.
   */
  private lastRequest(): LabelRequest {
    const { name, color } = this.saves.at(-1)?.body as LabelRequest
    return { name: name.trim(), color: color.trim() }
  }
}

/**
 * An answer with the error envelope of ADR 0021 §4.
 *
 * @param status - the HTTP status.
 * @param error - the code.
 * @param field - the refused field, or `null`.
 * @param params - the message's values.
 * @returns what {@link FakeLabelsApi.refuseNext} takes.
 */
export function refusal(
  status: number,
  error: string,
  field: string | null = null,
  params: Readonly<Record<string, string | number>> = {}
): () => Response {
  return () =>
    json(status, { error, description: "English text", field, params })
}

/**
 * Mounts the admin at `entry`, signed in as `me`.
 *
 * @param entry - the initial path.
 * @param labels - the labels the fake API starts with.
 * @param me - the signed-in account.
 * @returns the fake API, the memory router and the query client that
 *   ra-core caches its answers in.
 */
export function mountLabelsAdmin(
  entry: string,
  labels: readonly LabelResponse[],
  me: MeResponse = LABEL_EDITOR
) {
  const api = new FakeLabelsApi(labels, me)
  const queryClient = new QueryClient()
  // One retry queue for both providers and the app, as main.tsx has it.
  const sessionExpiry = createSessionExpiry()
  const router = createMemoryRouter(
    adminRoutes(
      <AdminApp
        dataProvider={createDataProvider({
          apiBaseUrl: "/api/admin",
          resources: createResourceHandlers(),
          fetch: api.fetch,
          sessionExpiry,
        })}
        authProvider={createAuthProvider({
          apiBaseUrl: "/api/admin",
          fetch: api.fetch,
          sessionExpiry,
        })}
        i18nProvider={createI18nProvider({ reportMissingKeys: true })}
        queryClient={queryClient}
        sourceCommit={undefined}
        // A target that no test dispatches on, so the session's activity
        // tracker stays quiet.
        activityTarget={new EventTarget()}
        now={() => 0}
        sessionExpiry={sessionExpiry}
      />
    ),
    { initialEntries: [entry] }
  )
  render(<RouterProvider router={router} />)
  return { api, router, queryClient }
}
