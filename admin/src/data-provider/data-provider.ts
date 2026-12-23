/**
 * backend3's hand-written ra-core data provider (ADR 0004 §1).
 *
 * Why hand-written: backend3's admin API (`/api/admin`) has its own paging,
 * filter, error and concurrency contracts (ADR 0005, ADR 0018, ADR 0021 §4),
 * and the generic REST providers (`ra-data-json-server`, `ra-data-simple-rest`)
 * would hide them. Those packages are never installed.
 *
 * Shape: the provider is a dispatch table. Each vertical slice registers
 * `ResourceHandlers` for its resource, typed against the ts-rs bindings in
 * `src/bindings/`, in `src/resources/handlers.ts`. Every stored
 * resource reads through the shared admin list contract, so its `getList`,
 * `getOne` and `getMany` come from `createListHandlers`
 * (`./list-handlers.ts`), and a slice writes only the reader of one row of
 * its binding; a list that the server's code defines, such as the roles',
 * has only the `getList` of `createFixedListHandlers`. Until a slice
 * registers a method, calling it rejects with
 * {@link DataProviderNotImplementedError}, whose message is a key of `hu.ts`,
 * so ra-core's error notification shows Hungarian text.
 *
 * Every handler talks to the API through {@link DataProviderContext.request},
 * never through `fetch` itself. That is the data provider's `401` handler
 * (ADR 0006, "Follow-up work"): a request whose session has ended waits for
 * the layout's in-place sign-in dialog and is sent again, unchanged, after
 * the sign-in, so the form that started it stays open with what the user
 * typed (`src/auth/session-expiry.ts`). A handler sees a `401 unauthorized`
 * only when the wait was given up, and rejects it with `refusalError` like
 * any refusal; ra-core's `checkError` then signs out. A `401` with another
 * code never waits: it is the request's own answer.
 *
 * A call that began before a sign-out never settles after it
 * (`answerUnlessLeft`): its page is gone, and ra-core would sign out again
 * on its `401`, or cache its record behind the sign-in page. The provider
 * does this for every handler.
 *
 * The provider declares `supportAbortSignal`, so ra-core's query hooks pass
 * react-query's `signal` in a query's params. A handler passes it on in
 * `request`'s options: it cancels the request, and its wait for the
 * sign-in, when the screen that asked unmounts. ra-core gives mutations
 * (`create`, `update`, `delete`) no signal.
 *
 * Beside ra-core's methods the provider has backend3's own, the custom
 * methods of ADR 0011 §8: a record's history, `HISTORY_METHODS`
 * (`./history-handlers.ts`), the actors of the activity log,
 * `ACTIVITY_LOG_METHODS` (`src/resources/activity/activity-handlers.ts`), the
 * trash's restore and permanent delete, `TRASH_METHODS`
 * (`./trash-handlers.ts`), and the trash steps of several records,
 * `BULK_TRASH_METHODS` (there, and for the global trash in
 * `src/resources/trash/global-trash-handlers.ts`).
 * They are registered and dispatched like the rest, so they share the sign-in
 * wait, the sign-out rule and the signal. A screen calls them through
 * `useDataProvider<AdminDataProvider>()`. The values that a form fills in and
 * only the server knows are a method like these too, `DEFAULTS_METHODS`
 * (`./defaults-methods.ts`), and so are the issue of a credential for another
 * account, `CREDENTIAL_METHODS` (`./credential-methods.ts`), the steps that
 * deactivate an account and activate it, `ACCOUNT_STATE_METHODS`
 * (`./account-state-methods.ts`), the reset of another account's two-factor
 * sign-in, `TWO_FACTOR_RESET_METHODS` (`./two-factor-reset-methods.ts`), a
 * post's address outside the admin and a draft's new preview link,
 * `POST_LINK_METHODS` (`./post-link-methods.ts`), a record's rich-text body
 * as the editor loads it and the images uploaded into it, `CONTENT_METHODS`
 * (`./content-methods.ts`), the copy of a record,
 * `CLONE_METHODS` (`./clone-methods.ts`), how many live posts use a label,
 * or at least one of several, which the question of a delete shows,
 * `LABEL_USAGE_METHODS` (`./label-usage-methods.ts`), what the dish picker
 * of a canteen day's slots offers and its inline create,
 * `DISH_PICKER_METHODS` (`./dish-picker-methods.ts`), the live menu items
 * that link a page, which the page form's warning names before the page is
 * hidden, `PAGE_MENU_ITEMS_METHODS` (`./page-menu-items-methods.ts`), an
 * account's sign-in lock and its end, `SIGN_IN_LOCK_METHODS`
 * (`./sign-in-lock-methods.ts`), a resource's whole tree, `TREE_METHODS`
 * (`./tree-methods.ts`, `./tree-handlers.ts`), the move of a record in a
 * list whose order the editors set by hand, `LIST_ORDER_METHODS`
 * (`./list-order-methods.ts`, `./list-order-handlers.ts`), one ISO week of
 * the canteen's days, `CANTEEN_WEEK_METHODS` (`./canteen-week-methods.ts`),
 * the rename and the move of a media library entry with the posts and
 * pages that name it, `MEDIA_METHODS` (`./media-methods.ts`), and the figures
 * of the dashboard, `DASHBOARD_METHODS` (`./dashboard-methods.ts`), the one
 * method of a name that is no resource.
 *
 * Configuration arrives as explicit arguments ({@link DataProviderOptions}),
 * never from globals, so tests build a provider against stubs.
 */
import type { DataProvider } from "ra-core"

import { basePathProblem } from "@/api/base-path"
import {
  answerUnlessLeft,
  sendWithSignIn,
  type SessionExpiry,
} from "@/auth/session-expiry"
import type { MessageKey } from "@/i18n/keys"

import {
  ACCOUNT_STATE_METHODS,
  type AccountStateMethods,
} from "./account-state-methods"
import {
  CREDENTIAL_METHODS,
  type CredentialMethods,
} from "./credential-methods"
import {
  CANTEEN_WEEK_METHODS,
  type CanteenWeekMethods,
} from "./canteen-week-methods"
import { CLONE_METHODS, type CloneMethods } from "./clone-methods"
import { CONTENT_METHODS, type ContentMethods } from "./content-methods"
import { DASHBOARD_METHODS, type DashboardMethods } from "./dashboard-methods"
import { DEFAULTS_METHODS, type DefaultsMethods } from "./defaults-methods"
import {
  DISH_PICKER_METHODS,
  type DishPickerMethods,
} from "./dish-picker-methods"
import {
  ACTIVITY_LOG_METHODS,
  HISTORY_METHODS,
  type ActivityLogMethods,
  type HistoryMethods,
} from "./history-methods"
import {
  LABEL_USAGE_METHODS,
  type LabelUsageMethods,
} from "./label-usage-methods"
import { LIST_ORDER_METHODS, type ListOrderMethods } from "./list-order-methods"
import { MEDIA_METHODS, type MediaMethods } from "./media-methods"
import {
  PAGE_MENU_ITEMS_METHODS,
  type PageMenuItemsMethods,
} from "./page-menu-items-methods"
import { POST_LINK_METHODS, type PostLinkMethods } from "./post-link-methods"
import {
  SIGN_IN_LOCK_METHODS,
  type SignInLockMethods,
} from "./sign-in-lock-methods"
import {
  BULK_TRASH_METHODS,
  TRASH_METHODS,
  type BulkTrashMethods,
  type TrashMethods,
} from "./trash-methods"
import { TREE_METHODS, type TreeMethods } from "./tree-methods"
import {
  TWO_FACTOR_RESET_METHODS,
  type TwoFactorResetMethods,
} from "./two-factor-reset-methods"

/** The ra-core data provider methods backend3 implements, in ra-core's order. */
export const DATA_PROVIDER_METHODS = [
  "getList",
  "getOne",
  "getMany",
  "getManyReference",
  "create",
  "update",
  "updateMany",
  "delete",
  "deleteMany",
] as const

/** Every method of the provider: ra-core's, then backend3's own. */
export const ALL_METHODS = [
  ...DATA_PROVIDER_METHODS,
  ...DEFAULTS_METHODS,
  ...HISTORY_METHODS,
  ...ACTIVITY_LOG_METHODS,
  ...TRASH_METHODS,
  ...BULK_TRASH_METHODS,
  ...CREDENTIAL_METHODS,
  ...ACCOUNT_STATE_METHODS,
  ...TWO_FACTOR_RESET_METHODS,
  ...POST_LINK_METHODS,
  ...CONTENT_METHODS,
  ...CLONE_METHODS,
  ...LABEL_USAGE_METHODS,
  ...DISH_PICKER_METHODS,
  ...PAGE_MENU_ITEMS_METHODS,
  ...SIGN_IN_LOCK_METHODS,
  ...TREE_METHODS,
  ...LIST_ORDER_METHODS,
  ...CANTEEN_WEEK_METHODS,
  ...MEDIA_METHODS,
  ...DASHBOARD_METHODS,
] as const

/** One of {@link ALL_METHODS}. */
export type DataProviderMethod = (typeof ALL_METHODS)[number]

/** ra-core's data provider with backend3's own methods. */
export type AdminDataProvider = DataProvider &
  DefaultsMethods &
  HistoryMethods &
  ActivityLogMethods &
  TrashMethods &
  BulkTrashMethods &
  CredentialMethods &
  AccountStateMethods &
  TwoFactorResetMethods &
  PostLinkMethods &
  ContentMethods &
  CloneMethods &
  LabelUsageMethods &
  DishPickerMethods &
  PageMenuItemsMethods &
  SignInLockMethods &
  TreeMethods &
  ListOrderMethods &
  CanteenWeekMethods &
  MediaMethods &
  DashboardMethods

/**
 * A request body that can be sent a second time, after the in-place
 * sign-in: everything `fetch` takes but a stream, which can be read once.
 */
export type ResendableBody =
  | string
  | Blob
  | ArrayBuffer
  | ArrayBufferView<ArrayBuffer>
  | FormData
  | URLSearchParams

/**
 * The options of one admin API request: `fetch`'s, with a body that can be
 * sent again. `credentials` is always `same-origin` (the session cookie).
 */
export type ApiRequestInit = Omit<RequestInit, "body" | "credentials"> & {
  /** The request body, if the method has one. */
  readonly body?: ResendableBody | null
}

/** What every handler receives besides ra-core's parameters. */
export interface DataProviderContext {
  /** The same-origin base path of the admin API, for example `/api/admin`. */
  readonly apiBaseUrl: string
  /**
   * Sends one request to the admin API, with the session cookie.
   *
   * @param path - the path below `apiBaseUrl`, starting with `/`, with any
   *   query, for example `/labels?page=1`.
   * @param init - `fetch`'s options, without `credentials`; its `signal`
   *   (ra-core's `params.signal` for a query) also ends a wait for the
   *   sign-in.
   * @returns the first answer that does not say the session ended: a
   *   `401 unauthorized` waits for the in-place sign-in, and the request is
   *   sent again after it. That `401` itself comes back only when the wait
   *   was given up or no dialog is mounted; the handler rejects it with
   *   `refusalError`, and `checkError` signs out, unless a sign-out is what
   *   ended the wait: then ra-core never sees the handler's answer. A `401`
   *   with another code comes back at once.
   * @throws {TypeError} when `path` does not start with `/` or the body is a
   *   stream, which could not be sent again.
   * Rejects with `fetch`'s rejection (a network failure, an abort).
   */
  readonly request: (path: string, init?: ApiRequestInit) => Promise<Response>
}

/**
 * The handlers a slice registers for one resource. Each takes the method's
 * parameters plus the {@link DataProviderContext}, and returns what the method
 * promises.
 */
export type ResourceHandlers = {
  readonly [Method in DataProviderMethod]?: (
    params: Parameters<AdminDataProvider[Method]>[1],
    context: DataProviderContext
  ) => ReturnType<AdminDataProvider[Method]>
}

/** Options of {@link createDataProvider}. */
export interface DataProviderOptions {
  /**
   * Root-relative base path of the admin API: one or more `/segment` parts made
   * of letters, digits and `-._~` only, with no trailing `/`. The admin is
   * served from the same origin (ADR 0004 §3), so an absolute URL would break
   * the `SameSite=Strict` session cookie. The narrow character set also rules
   * out every spelling that a URL parser reads as another host, such as `//host`
   * or `/\host` (WHATWG URL parsing treats `\` like `/`).
   */
  readonly apiBaseUrl: string
  /**
   * Handlers per ra-core resource name: `createResourceHandlers` of
   * `src/resources/handlers.ts` in `main.tsx`, stubs in tests.
   */
  readonly resources: Readonly<Record<string, ResourceHandlers>>
  /**
   * The `fetch` that {@link DataProviderContext.request} calls. `main.tsx`
   * passes the browser's, bound to `window`; tests pass a stub.
   */
  readonly fetch: typeof globalThis.fetch
  /**
   * The retry queue of the in-place sign-in (`createSessionExpiry`), where
   * a `401` waits. `main.tsx` passes the one queue that the auth provider
   * and the app get too.
   */
  readonly sessionExpiry: SessionExpiry
}

/** The `hu.ts` key that a not-yet-implemented call reports. */
export const NOT_AVAILABLE_MESSAGE_KEY =
  "app.data_provider.not_available" satisfies MessageKey

/**
 * Rejection of a data provider call that no slice implements yet.
 *
 * `message` is the `hu.ts` key {@link NOT_AVAILABLE_MESSAGE_KEY}: ra-core's
 * notification translates an error's message, so the editor reads Hungarian
 * text. `resource` and `method` tell a developer which handler is missing.
 */
export class DataProviderNotImplementedError extends Error {
  /** The ra-core resource name of the failed call. */
  readonly resource: string
  /** The method of the failed call. */
  readonly method: DataProviderMethod

  /**
   * @param method - the method that was called.
   * @param resource - the ra-core resource it was called for.
   */
  constructor(method: DataProviderMethod, resource: string) {
    super(NOT_AVAILABLE_MESSAGE_KEY)
    this.name = "DataProviderNotImplementedError"
    this.method = method
    this.resource = resource
  }
}

/**
 * Thrown by {@link createDataProvider} when its options are invalid. The
 * message says which option is wrong and what it must look like.
 */
export class DataProviderConfigError extends Error {
  /**
   * @param message - the actionable description of the problem.
   */
  constructor(message: string) {
    super(message)
    this.name = "DataProviderConfigError"
  }
}

const KNOWN_METHODS: ReadonlySet<string> = new Set(ALL_METHODS)

/**
 * Checks the provider options and throws an actionable error for the first
 * problem it finds.
 *
 * @param options - the options passed to {@link createDataProvider}.
 * @throws {DataProviderConfigError} when `apiBaseUrl` is not a root-relative
 *   path, `fetch` is not a function, `sessionExpiry` is not a retry queue,
 *   or a resource name or handler name is invalid.
 */
function validateOptions(options: DataProviderOptions): void {
  const { apiBaseUrl, resources } = options
  // The same rule as the auth provider's (src/api/base-path.ts).
  const problem = basePathProblem("apiBaseUrl", apiBaseUrl)
  if (problem !== undefined) {
    throw new DataProviderConfigError(problem)
  }
  if (typeof options.fetch !== "function") {
    throw new DataProviderConfigError(
      "fetch must be a function; main.tsx passes window.fetch bound to window."
    )
  }
  if (typeof options.sessionExpiry?.waitForSignIn !== "function") {
    throw new DataProviderConfigError(
      "sessionExpiry must be the retry queue of createSessionExpiry(); main.tsx creates one and passes the same queue to both providers and to the app."
    )
  }
  for (const [resource, handlers] of Object.entries(resources)) {
    if (resource.trim() === "") {
      throw new DataProviderConfigError(
        "resources has an entry with an empty name; use the ra-core <Resource name> it serves."
      )
    }
    for (const method of Object.keys(handlers)) {
      if (!KNOWN_METHODS.has(method)) {
        throw new DataProviderConfigError(
          `resources.${resource} has a handler "${method}", which is not a data provider ` +
            `method. Use one of: ${ALL_METHODS.join(", ")}.`
        )
      }
    }
  }
}

/**
 * Builds backend3's data provider.
 *
 * @param options - the API base path, the handlers per resource, the `fetch`
 *   to call and the in-place sign-in's retry queue; see
 *   {@link DataProviderOptions}.
 * @returns the {@link AdminDataProvider} with `supportAbortSignal: true`. A
 *   call whose resource or method has no handler returns a promise rejected
 *   with {@link DataProviderNotImplementedError}, and a call that began
 *   before a sign-out never settles after it.
 * @throws {DataProviderConfigError} when the options are invalid.
 */
export function createDataProvider(
  options: DataProviderOptions
): AdminDataProvider {
  validateOptions(options)
  const { apiBaseUrl, fetch, sessionExpiry } = options
  const context: DataProviderContext = {
    apiBaseUrl,
    request(path, init = {}) {
      // Checked here, not by the type alone: a handler builds the path at run
      // time, and a path without its leading "/" would run into the base
      // path's last segment ("/api/adminlabels").
      if (typeof path !== "string" || !path.startsWith("/")) {
        throw new TypeError(
          `request expects a path below apiBaseUrl that starts with "/", such as "/labels"; got ${JSON.stringify(path)}.`
        )
      }
      if (init.body instanceof ReadableStream) {
        throw new TypeError(
          "request cannot send a stream body: a request is sent again after the in-place sign-in, and a stream can be read only once. Send a string, Blob or FormData."
        )
      }
      const signal = init.signal ?? undefined
      return sendWithSignIn(
        () =>
          fetch(`${apiBaseUrl}${path}`, {
            ...init,
            credentials: "same-origin",
          }),
        sessionExpiry,
        signal
      )
    },
  }

  const dispatch = (
    method: DataProviderMethod,
    resource: string,
    params: unknown
  ) => {
    const handler = Object.hasOwn(options.resources, resource)
      ? options.resources[resource][method]
      : undefined
    if (handler === undefined) {
      return Promise.reject(
        new DataProviderNotImplementedError(method, resource)
      )
    }
    // Read before the handler sends anything: what began before a sign-out
    // belongs to the page that the sign-out left.
    const began = sessionExpiry.round()
    // The handler table is typed per method above; `dispatch` is generic over
    // the method, so TypeScript cannot relate the parameter types here.
    const answer = (
      handler as (
        params: unknown,
        context: DataProviderContext
      ) => Promise<unknown>
    )(params, context)
    return answerUnlessLeft(answer, sessionExpiry, began)
  }

  const provider = {
    ...Object.fromEntries(
      ALL_METHODS.map((method) => [
        method,
        (resource: string, params: unknown) =>
          dispatch(method, resource, params),
      ])
    ),
    // Without it, ra-core's query hooks (`useGetList`, `useGetOne`,
    // `useGetMany` and the rest) leave `params.signal` undefined. With it,
    // they pass react-query's signal, which fires when the screen that asked
    // unmounts, so a query that waits for the in-place sign-in stops waiting
    // and the dialog closes once nothing else waits.
    supportAbortSignal: true,
  }
  // ra-core's DataProvider methods are generic over the record type; the
  // entries above satisfy every instantiation because they forward unchanged.
  return provider as unknown as AdminDataProvider
}
