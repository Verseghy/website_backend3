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
 * Playwright suite against backend3). It gives every label a version, a
 * new one at each save and restore as the server does (ADR 0064), and
 * refuses an update based on another with `409 record_changed` unless it
 * overwrites on purpose. It stores every other save but the one that a test
 * refuses with `refuseNext`, and moves labels in and out of its
 * trash, which the global trash lists too, in front of the records of other
 * types that a test adds to `otherTrash`. The activity log of all records
 * lists what a test adds to `log`. It answers how many live posts use a live
 * label, or at least one of several, each post once, from the posts of each
 * label in `usage`, before and apart from the refusal of `refuseNext`,
 * which a test aims at the delete that the question leads to;
 * `refuseNextUsage` refuses the next such read and `holdNextUsage` holds it
 * back. `holdNextRead` holds the answer to any other read back, which the
 * stub makes before that: it says what was stored when the read was asked.
 * Every Hungarian key a screen looks up must exist: the test setup fails a
 * test on a missing one.
 */
import { render } from "@testing-library/react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { vi } from "vitest"

import { AdminApp } from "@/App"
import { invalidateAccessChecks } from "@/auth/access-checks"
import { createAuthProvider } from "@/auth/auth-provider"
import { createSessionExpiry } from "@/auth/session-expiry"
import type { ActivityEntryResponse } from "@/bindings/ActivityEntryResponse"
import type { DeletionResponse } from "@/bindings/DeletionResponse"
import type { LabelRequest } from "@/bindings/LabelRequest"
import type { LabelResponse } from "@/bindings/LabelResponse"
import type { LogActorResponse } from "@/bindings/LogActorResponse"
import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import type { MeResponse } from "@/bindings/MeResponse"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"
import type { RevisionResponse } from "@/bindings/RevisionResponse"
import type { TrashIdsRequest } from "@/bindings/TrashIdsRequest"
import type { TrashRecordRef } from "@/bindings/TrashRecordRef"
import type { TrashRecordResponse } from "@/bindings/TrashRecordResponse"
import type { TrashStepRequest } from "@/bindings/TrashStepRequest"
import type { UpdateRequest } from "@/bindings/UpdateRequest"
import { createAdminQueryClient } from "@/data-provider/admin-query-client"
import { createDataProvider } from "@/data-provider/data-provider"
import { createI18nProvider } from "@/i18n/provider"
import { createResourceHandlers } from "@/resources/handlers"
import { adminRoutes } from "@/router"

/**
 * An invented account that may list, read, create and edit labels, and no
 * more.
 */
export const LABEL_EDITOR: MeResponse = {
  pid: "0b7c4a52-7e3d-4c55-9a7f-4b3c2d1e0f9a",
  name: "Próba Szerkesztő",
  email: "proba@example.test",
  scope: "admin",
  roles: [],
  permissions: ["edit labels"],
  is_admin: false,
  totp_enabled: false,
  version: "2026-12-09T08:00:00.000001Z",
  access: { labels: ["list", "show", "create", "edit"] },
}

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

/**
 * A label as a test stores it in {@link FakeLabelsApi}: a label without a
 * version gets one of its own, as every stored row has.
 */
export type LabelFixture = Omit<LabelResponse, "version"> & {
  readonly version?: string
}

/** A label save that the fake API received. */
export interface ReceivedSave {
  /** `POST /labels` or `PUT /labels/7`, below the API base path. */
  readonly request: string
  /** The parsed body. */
  readonly body: unknown
}

/**
 * When and by whom the labels that {@link FakeLabelsApi} trashes were
 * deleted: 15 November 2026, 9:30 in Budapest.
 */
export const DELETION: DeletionResponse = {
  at: "2026-11-15T08:30:00Z",
  by: { kind: "user", name: LABEL_EDITOR.name, active: true },
}

/** A stored revision: what the list answers, and the label's fields. */
export interface StoredRevision extends RevisionResponse {
  /** The name and the colour that the label had. */
  readonly label: LabelRequest
  /** The fields that the server sends, where they are not just those two. */
  readonly fields?: readonly RevisionFieldResponse[]
}

/**
 * Names a record by its type and id.
 *
 * @param record - the record.
 * @returns the name, as in `labels/7`.
 */
function keyOf({ resource, id }: TrashRecordRef): string {
  return `${resource}/${id}`
}

/**
 * Reads the records that the body of a step of several names.
 *
 * @param body - the body: records, or ids of labels.
 * @returns the records.
 */
function namedRecords(body: string): readonly TrashRecordRef[] {
  const request = JSON.parse(body) as TrashStepRequest | TrashIdsRequest
  return "records" in request
    ? request.records
    : request.ids.map((id) => ({ resource: "labels", id }))
}

/** The admin API as the label screens see it. */
export class FakeLabelsApi {
  /** Every save received, the refused ones included, in order. */
  readonly saves: ReceivedSave[] = []

  /**
   * Every label's revisions, newest first; none at the start. A `PUT` adds
   * one by {@link LABEL_EDITOR}, a revert if it has a `revert_of`.
   */
  readonly revisions: StoredRevision[] = []

  /** Every label's activity entries, newest first; none at the start. */
  readonly activity: ActivityEntryResponse[] = []

  /** The entries of the activity log of all records; none at the start. */
  readonly log: LogEntryResponse[] = []

  /** The accounts that the log names; `undefined` refuses the request. */
  logActors: readonly LogActorResponse[] | undefined = []

  /**
   * Every trash step received, the refused ones included, in order:
   * `DELETE /labels/7`, `POST /labels/7/restore` or `POST /labels/7/purge`;
   * for several labels `POST /labels/delete labels/7 labels/8` or
   * `POST /labels/restore ...`; and for the global trash
   * `POST /trash/restore labels/7 users/5`.
   */
  readonly steps: string[] = []

  /** The trashed records of other types; none at the start. */
  readonly otherTrash: TrashRecordResponse[] = []

  /**
   * The envelopes with which a step of several records refuses single ones,
   * by type and id, as in `labels/7`; none at the start.
   */
  readonly refusedRecords = new Map<string, unknown>()

  /**
   * The ids of the live posts that carry each live label, by the label's id,
   * from which the usage routes count; a label without an entry has none.
   */
  readonly usage = new Map<number, readonly number[]>()

  /** The answer to the next label record, save or step, if refused. */
  private refusal: (() => Response) | undefined

  /** The answer to the next usage read, if refused. */
  private usageRefusal: (() => Response) | undefined

  /** What the next usage read waits for, if a test holds it. */
  private usageHold: Promise<void> | undefined

  /** What the next save or step waits for, if a test holds it. */
  private hold: Promise<void> | undefined

  /** What the answer to the next read of a path waits for, by the path. */
  private readonly readHolds = new Map<string, Promise<void>>()

  /** How many versions the fake has given so far. */
  private versions = 0

  /** The stored live labels. */
  private readonly labels: LabelResponse[]

  /** The stored labels in the trash, with their `deleted`. */
  private readonly trash: LabelResponse[]

  /** The account `/auth/me` answers; a test may change its access. */
  me: MeResponse

  /** The `fetch` stub both providers call. */
  readonly fetch = vi.fn<typeof globalThis.fetch>(async (input, init) => {
    const { pathname } = new URL(String(input), "https://backend3.example")
    const path = pathname.replace(/^\/api\/admin/, "")
    const isRead = (init?.method ?? "GET") === "GET"
    const hold = isRead ? this.readHolds.get(path) : undefined
    if (hold !== undefined) {
      this.readHolds.delete(path)
    }
    // Made before the wait, as the server does whose answer is slow to come.
    const answer = await this.answer(input, init)
    await hold
    return answer
  })

  /** Answers a request from what is stored now. */
  private readonly answer: typeof globalThis.fetch = async (input, init) => {
    const url = new URL(String(input), "https://backend3.example")
    const path = url.pathname.replace(/^\/api\/admin/, "")
    const method = init?.method ?? "GET"
    if (path === "/auth/me") {
      return json(200, this.me)
    }
    if (path === "/dashboard") {
      return json(200, {})
    }
    if (path === "/labels" && method === "GET") {
      const page = Number(url.searchParams.get("page") ?? "1")
      const perPage = Number(url.searchParams.get("perPage") ?? "25")
      const listed =
        url.searchParams.get("trashed") === "true" ? this.trash : this.labels
      return json(200, {
        data: listed.slice((page - 1) * perPage, page * perPage),
        total: listed.length,
      })
    }
    if (path === "/trash" && method === "GET") {
      const perPage = Number(url.searchParams.get("perPage"))
      const start = (Number(url.searchParams.get("page")) - 1) * perPage
      const rows = this.globalTrash()
      return json(200, {
        data: rows.slice(start, start + perPage),
        total: rows.length,
      })
    }
    if (path === "/activity") {
      return json(200, { data: this.log, total: this.log.length })
    }
    if (path === "/activity/actors") {
      const data = this.logActors
      return data === undefined
        ? refusal(500, "internal_error")()
        : json(200, { data, total: data.length })
    }
    // Before the refusal of `refuseNext`, which is meant for the delete that
    // the question of the usage leads to.
    const usage = /^\/labels\/(\d+)\/usage$/.exec(path)
    if (usage !== null && method === "GET") {
      return this.usageAnswer([Number(usage[1])], false)
    }
    if (path === "/labels/usage" && method === "GET") {
      const ids = url.searchParams.getAll("id").map(Number)
      return this.usageAnswer(ids, true)
    }
    const bulkStep = /^\/(?:trash|labels)\/(delete|restore|purge)$/.exec(path)
    const step = /^\/labels\/(\d+)(?:\/(restore|purge))?$/.exec(path)
    const isStep = method === "DELETE" || step?.[2] !== undefined
    const stepped = bulkStep === null ? [] : namedRecords(String(init?.body))
    if (isStep || bulkStep !== null) {
      this.steps.push([`${method} ${path}`, ...stepped.map(keyOf)].join(" "))
    } else if (method !== "GET") {
      const body: unknown = JSON.parse(String(init?.body))
      this.saves.push({ request: `${method} ${path}`, body })
    }
    if (method !== "GET") {
      const hold = this.hold
      this.hold = undefined
      await hold
    }
    const refuse = this.refusal
    if (refuse !== undefined) {
      this.refusal = undefined
      return refuse()
    }
    if (bulkStep !== null) {
      return json(200, {
        results: stepped.map((record) => ({
          ...record,
          refusal: this.bulkStepRefusal(record, bulkStep[1]),
        })),
      })
    }
    if (isStep) {
      return this.stepAnswer(Number(step?.[1]), step?.[2])
    }
    if (path === "/labels" && method === "POST") {
      const label = {
        id: this.labels.length + 1,
        ...this.lastRequest(),
        version: this.nextVersion(),
      }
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
        const { id, version: stored } = this.labels[index]
        const { revert_of, version, overwrite } = this.saves.at(-1)
          ?.body as UpdateRequest<LabelRequest>
        if (version !== stored && overwrite !== true) {
          return refusal(409, "record_changed")()
        }
        this.labels[index] = {
          id,
          ...this.lastRequest(),
          version: this.nextVersion(),
        }
        this.revisions.unshift({
          revision_no: this.revisions.length + 1,
          created_at: "2026-11-30T08:00:00Z",
          reason: revert_of === undefined ? "update" : "revert",
          actor: { kind: "user", name: LABEL_EDITOR.name, active: true },
          label: this.lastRequest(),
        })
      }
      return json(200, this.labels[index])
    }
    return refusal(404, "not_found")()
  }

  /**
   * @param labels - the labels stored at the start, with the ids 1, 2, …;
   *   those with a `deleted` are in the trash.
   * @param me - the account `/auth/me` answers.
   */
  constructor(labels: readonly LabelFixture[], me: MeResponse) {
    const stored = labels.map((label) => this.versioned(label))
    this.labels = stored.filter(({ deleted }) => deleted === undefined)
    this.trash = stored.filter(({ deleted }) => deleted !== undefined)
    this.me = me
  }

  /**
   * Refuses the next request for a label record, a save or a trash step.
   *
   * @param answer - makes the refusal; it may throw, as `fetch` does when
   *   the server cannot be reached.
   */
  refuseNext(answer: () => Response): void {
    this.refusal = answer
  }

  /**
   * Refuses the next read of how many live posts use a label, or at least
   * one of several.
   *
   * @param answer - makes the refusal; it may throw, as `fetch` does when
   *   the server cannot be reached.
   */
  refuseNextUsage(answer: () => Response): void {
    this.usageRefusal = answer
  }

  /**
   * Holds the answer to the next read of how many live posts use a label, or
   * at least one of several, back.
   *
   * @returns lets the answer go.
   */
  holdNextUsage(): () => void {
    let letGo = () => {}
    this.usageHold = new Promise((resolve) => {
      letGo = resolve
    })
    return () => letGo()
  }

  /**
   * The labels whose usage was read so far, one at a time, in order.
   *
   * @returns their ids.
   */
  usageReads(): number[] {
    return this.fetch.mock.calls
      .map(([input]) => new URL(String(input), "https://backend3.example"))
      .map((url) => /^\/api\/admin\/labels\/(\d+)\/usage$/.exec(url.pathname))
      .filter((match) => match !== null)
      .map((match) => Number(match[1]))
  }

  /**
   * The reads of how many live posts use at least one of several labels so
   * far, in order.
   *
   * @returns the ids of each read's labels, as the request sent them.
   */
  usageOfManyReads(): number[][] {
    return this.fetch.mock.calls
      .map(([input]) => new URL(String(input), "https://backend3.example"))
      .filter((url) => url.pathname === "/api/admin/labels/usage")
      .map((url) => url.searchParams.getAll("id").map(Number))
  }

  /**
   * Holds the answer to the next save or trash step back.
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
   * Holds the answer to the next `GET` of a path back. It is made at once, so
   * it says what was stored when the read was asked, and a read that is
   * cancelled gets it too: this `fetch` ends no request.
   *
   * @param path - the path below the API's base path, as in `/labels`.
   * @returns lets the answer go.
   */
  holdNextRead(path: string): () => void {
    let letGo = () => {}
    this.readHolds.set(
      path,
      new Promise((resolve) => {
        letGo = resolve
      })
    )
    return () => letGo()
  }

  /**
   * Changes a stored label, as another editor's save would, with a new
   * version.
   *
   * @param label - the label's fields from now on.
   * @returns the label as stored, with its new version.
   */
  changeElsewhere(label: LabelFixture): LabelResponse {
    const saved = { ...label, version: this.nextVersion() }
    this.labels[this.labels.findIndex(({ id }) => id === label.id)] = saved
    return saved
  }

  /**
   * The stored live label.
   *
   * @param id - its id.
   * @returns the label, with its version, or `undefined`.
   */
  stored(id: number): LabelResponse | undefined {
    return this.labels.find((label) => label.id === id)
  }

  /**
   * The query strings of a list's requests so far, in order.
   *
   * @param list - the list's name; the labels' by default.
   * @returns each request's query, without the `?`.
   */
  listQueries(list = "labels"): string[] {
    return this.fetch.mock.calls
      .filter(([, init]) => (init?.method ?? "GET") === "GET")
      .map(([input]) => new URL(String(input), "https://backend3.example"))
      .filter((url) => url.pathname === `/api/admin/${list}`)
      .map((url) => url.search.replace(/^\?/, ""))
  }

  /**
   * Takes a trash step, as the server does: only a live label is deleted,
   * and only a trashed one restored or purged.
   *
   * @param id - the label.
   * @param step - `restore` or `purge`; none is the delete.
   * @returns the label, `204` for a purge, or `404`.
   */
  private stepAnswer(id: number, step: string | undefined): Response {
    const from = step === undefined ? this.labels : this.trash
    const index = from.findIndex((label) => label.id === id)
    if (index === -1) {
      return refusal(404, "not_found")()
    }
    const [{ name, color, version: kept }] = from.splice(index, 1)
    if (step === "purge") {
      return new Response(null, { status: 204 })
    }
    // A restore saves the label anew; a delete leaves its version.
    const version = step === "restore" ? this.nextVersion() : kept
    if (step === "restore") {
      this.labels.push({ id, name, color, version })
    } else {
      this.trash.push({ id, name, color, version, deleted: DELETION })
    }
    return json(200, { id, name, color, version })
  }

  /**
   * Answers how many live posts use a label, or at least one of several, as
   * the server does: each post once, from the live labels only; the read of
   * one label answers `404` for a label that is not live.
   *
   * @param ids - the labels.
   * @param ofMany - whether it is the read of several labels.
   * @returns `{ live_posts }`, the refusal of `refuseNextUsage`, or `404`,
   *   once a hold of `holdNextUsage` lets it go.
   */
  private async usageAnswer(
    ids: readonly number[],
    ofMany: boolean
  ): Promise<Response> {
    const hold = this.usageHold
    this.usageHold = undefined
    await hold
    const refuse = this.usageRefusal
    if (refuse !== undefined) {
      this.usageRefusal = undefined
      return refuse()
    }
    const live = ids.filter((id) => this.stored(id) !== undefined)
    if (!ofMany && live.length === 0) {
      return refusal(404, "not_found")()
    }
    const posts = new Set(live.flatMap((id) => this.usage.get(id) ?? []))
    return json(200, { live_posts: posts.size })
  }

  /**
   * The rows of the global trash.
   *
   * @returns the trashed labels, then `otherTrash`.
   */
  private globalTrash(): TrashRecordResponse[] {
    const labels = this.trash.map(({ id, name, deleted }) => ({
      resource: "labels",
      id,
      label: name,
      deleted: deleted!,
    }))
    return [...labels, ...this.otherTrash]
  }

  /**
   * Takes one record's part of a step of several.
   *
   * @param record - the record.
   * @param step - `delete`, `restore` or `purge`.
   * @returns `null` once it is done, or the envelope of its refusal.
   */
  private bulkStepRefusal(record: TrashRecordRef, step: string): unknown {
    const refused = this.refusedRecords.get(keyOf(record))
    if (refused !== undefined) {
      return refused
    }
    if (record.resource === "labels") {
      this.stepAnswer(record.id, step === "delete" ? undefined : step)
    } else {
      const index = this.otherTrash.findIndex(
        (other) => keyOf(other) === keyOf(record)
      )
      this.otherTrash.splice(index, 1)
    }
    return null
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
      const { label, fields } = this.revisions.find(
        ({ revision_no }) => revision_no === Number(number)
      )!
      return json(200, {
        revision_no: Number(number),
        fields: fields ?? [
          { name: "name", value: label.name, purged_ids: [] },
          { name: "color", value: label.color, purged_ids: [] },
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
   * A version that no label had before, later than every earlier one.
   *
   * @returns an instant as the server writes a version.
   */
  private nextVersion(): string {
    this.versions += 1
    return `2026-11-30T08:00:00.${String(this.versions).padStart(6, "0")}Z`
  }

  /**
   * A label as stored: with its own version, or a new one.
   *
   * @param label - the label as a test gives it.
   * @returns the label with a version.
   */
  private versioned(label: LabelFixture): LabelResponse {
    return { ...label, version: label.version ?? this.nextVersion() }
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
  labels: readonly LabelFixture[],
  me: MeResponse = LABEL_EDITOR
) {
  const api = new FakeLabelsApi(labels, me)
  const queryClient = createAdminQueryClient()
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
          onAccessChange: () => {
            void invalidateAccessChecks(queryClient)
          },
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
