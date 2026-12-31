/**
 * The admin's query client: TanStack Query's, with one rule more. When a write
 * says that a query is to be read again, an answer to a question that was
 * asked before the write ended is never kept as fresh.
 *
 * Why it exists: a write ends with „read this again” for the lists, counts,
 * trees and names that it may have changed. TanStack Query repeats a read that
 * is on its way then only when the query already has data. The first read of a
 * page is joined instead: no second request is sent, and its answer, which the
 * server may have written before the write, resets the mark of the
 * invalidation and counts as fresh. So a record that was deleted on its edit
 * page and brought back at once stayed missing from the list until a reload:
 * the list's first read had been asked before the restore, and was answered
 * after it. A read that no mounted page waits for has the same fate also with
 * data, such as the one request that ra-core makes of the names of several
 * pickers, because an invalidation asks only the queries of mounted pages
 * again.
 *
 * The rule has three parts, one for each way in which a write reaches the
 * cache:
 *
 * - **A query that is asked again** (`invalidateQueries`, `refetchQueries`, a
 *   query's own `refetch`) is really asked again: {@link AdminQuery}. All of
 *   them come together in the query itself, so a new write needs no thought
 *   and no other call. The read that is on its way is given up without a word:
 *   the page goes on loading, no error and no notice comes, and whoever waits
 *   for the first answer gets the second. An answer that comes late all the
 *   same is dropped, so nothing depends on the request really ending on the
 *   network.
 * - **ra-core's own create and update** do not ask everything again: the
 *   update asks nothing, and the create only what the cache held at the press.
 *   {@link readAgainAfterWrite} asks for the reads of the same resource that
 *   the write overtook.
 * - **A write whose answer goes into the cache by itself** calls
 *   {@link replaceCached}, which also gives up the read that would put the old
 *   data back. ESLint refuses `setQueryData` everywhere else in `src/`.
 *
 * What was not on its way costs nothing: no request is sent that TanStack
 * Query would not send, and the reads of other queries go on.
 *
 * The rule has two limits:
 *
 * - **Which queries a write concerns is the write's to say.** One whose key
 *   names another resource than the records that it shows is not among them.
 *   When its page must not begin with an older answer, the query says so in
 *   its `meta` ({@link madeOf}), as the week of „Heti étlap” does, which is
 *   made of canteen days.
 * - **A query is asked again by calling its function.** A function that shares
 *   a request which is on its way would hand out the older answer once more.
 *   Only the auth provider does that, with `/auth/me`, and a page that reads
 *   the own account after a write tells it first
 *   (`src/auth/use-own-identity.ts`).
 *
 * It is not a check of the data provider, which sees requests and not the
 * questions behind them: it would have to know which reads a write concerns,
 * which the writes say already.
 */
import {
  MutationCache,
  Query,
  QueryCache,
  QueryClient,
  type DefaultError,
  type Mutation,
  type QueryKey,
  type QueryMeta,
  type QueryOptions,
  type QueryState,
} from "@tanstack/react-query"

/**
 * A query whose running read is repeated, not joined, when it is asked again.
 */
class AdminQuery<
  TQueryFnData = unknown,
  TError = DefaultError,
  TData = TQueryFnData,
  TQueryKey extends QueryKey = QueryKey,
> extends Query<TQueryFnData, TError, TData, TQueryKey> {
  /**
   * Reads the query, as TanStack Query does, but for one case.
   *
   * @param options - the query's options from now on, if given.
   * @param fetchOptions - `cancelRefetch` says that the query is asked again.
   *   A mounting page, a returning network and the timer of a query do not set
   *   it: they join a read that is on its way.
   * @returns the answer.
   */
  override fetch(
    options?: QueryOptions<TQueryFnData, TError, TData, TQueryKey>,
    fetchOptions?: Parameters<
      Query<TQueryFnData, TError, TData, TQueryKey>["fetch"]
    >[1]
  ): Promise<TData> {
    if (fetchOptions?.cancelRefetch === true) {
      // TanStack Query does this itself, but only for a query with data.
      // `silent`, because a cancelled first read would otherwise end in an
      // error, or in a page that loads for ever.
      void this.cancel({ silent: true })
    }
    return super.fetch(options, fetchOptions)
  }

  /**
   * Marks the query's data as old, as TanStack Query does.
   *
   * A read that is on its way for no mounted page is repeated here, because
   * nobody asks such a query again after the mark, and its answer would take
   * the mark away.
   */
  override invalidate(): void {
    super.invalidate()
    if (this.state.fetchStatus !== "idle" && !this.isActive()) {
      this.fetch(undefined, { cancelRefetch: true }).catch(() => {
        // Whoever waits for the answer hears of the failure.
      })
    }
  }
}

/** A query cache whose queries are {@link AdminQuery}. */
class AdminQueryCache extends QueryCache {
  /**
   * The query of a key, made if there is none. Every query of the admin comes
   * from here, ra-core's too.
   *
   * @param client - the client of this cache.
   * @param options - the query's options, with its key.
   * @param state - the state of a new query, if it does not start empty.
   * @returns the query.
   */
  override build<
    TQueryFnData = unknown,
    TError = DefaultError,
    TData = TQueryFnData,
    TQueryKey extends QueryKey = QueryKey,
  >(
    client: QueryClient,
    options: QueryOptions<TQueryFnData, TError, TData, TQueryKey> & {
      queryKey: TQueryKey
    },
    state?: QueryState<TData, TError>
  ): Query<TQueryFnData, TError, TData, TQueryKey> {
    const { queryKey } = options
    // With the hash of the key, by which the cache finds a query.
    const defaulted = client.defaultQueryOptions(options)
    const { queryHash } = defaulted
    if (this.get(queryHash) === undefined) {
      this.add(
        new AdminQuery({
          client,
          queryKey,
          queryHash,
          options: defaulted,
          state,
          defaultOptions: client.getQueryDefaults(queryKey),
        })
      )
    }
    return super.build(client, defaulted, state)
  }
}

/**
 * The `meta` of a query whose page is made of the records of another resource
 * than its key names.
 *
 * @param resource - the ra-core resource of the records.
 * @returns the `meta`, by which {@link readFirstReadsAgain} finds the query.
 */
export function madeOf(resource: string): QueryMeta {
  return { madeOf: resource }
}

/**
 * Asks again for the pages that are made of a resource's records and are being
 * read for the first time ({@link madeOf}), once a write has changed such a
 * record. ra-core's own writes and `readListsAgain` call it.
 *
 * A page that shows its answer already is left alone: the week editor's form
 * holds what was typed over the week that it was filled with.
 *
 * @param client - the client of the write.
 * @param resource - the ra-core resource of the changed records.
 * @returns a promise that settles once the pages were read, or could not be.
 */
export function readFirstReadsAgain(
  client: QueryClient,
  resource: string
): Promise<void> {
  return client.invalidateQueries({
    predicate: ({ meta, state }) =>
      meta?.madeOf === resource &&
      state.data === undefined &&
      state.fetchStatus !== "idle",
  })
}

/** The writes of ra-core's hooks, as the second part of their key names them. */
const RA_CORE_WRITES: ReadonlySet<unknown> = new Set([
  "create",
  "update",
  "updateMany",
  "delete",
  "deleteMany",
])

/**
 * Asks again for what a write of ra-core's hooks overtook: the reads of its
 * resource that are on their way, or that were answered between the press and
 * the write's answer. ra-core puts the saved record into the rows that the
 * cache holds, which an older answer would then replace, and after a create it
 * reads the lists again that were there at the press, but not one that was
 * opened during the write. The pages that are made of the resource's records
 * are asked again too, while they show nothing yet.
 *
 * The record of another id, and that of a deleted one, whose read would be
 * refused, are left alone. A failed write asks nothing again: nothing changed.
 *
 * @param client - the client of the write.
 * @param mutation - the write, which was answered just now.
 */
function readAgainAfterWrite(
  client: QueryClient,
  mutation: Mutation<unknown, unknown, unknown, unknown>
): void {
  const write = mutation.options.mutationKey?.[1]
  if (!RA_CORE_WRITES.has(write)) {
    return
  }
  const { submittedAt } = mutation.state
  const written = mutation.state.variables as {
    readonly resource?: string
    readonly id?: unknown
  }
  if (written.resource !== undefined) {
    void readFirstReadsAgain(client, written.resource)
  }
  void client.invalidateQueries({
    predicate: ({ queryKey: [resource, read, params], state }) => {
      if (resource !== written.resource) {
        return false
      }
      if (read === "getOne") {
        const { id } = params as { readonly id: string }
        if (write !== "update" || id !== String(written.id)) {
          return false
        }
      }
      return state.fetchStatus !== "idle" || state.dataUpdatedAt >= submittedAt
    },
  })
}

/**
 * Makes the admin's one query client, which `main.tsx` hands to ra-core. The
 * defaults are the ones that ra-core would choose itself.
 *
 * @returns the client, with the rule of the module documentation.
 */
export function createAdminQueryClient(): QueryClient {
  return new QueryClient({
    queryCache: new AdminQueryCache(),
    mutationCache: new MutationCache({
      // Before ra-core's own `onSuccess`, which puts the write's answer into
      // the cache: what is asked here is answered later than that.
      onSuccess: (_answer, _variables, _result, mutation, { client }) => {
        readAgainAfterWrite(client, mutation)
      },
    }),
  })
}

/**
 * Puts data into the cache in place of what a query holds, for a write whose
 * answer is the new state of what a page shows, or for the state that a page
 * shows before the answer. A read of the query that is on its way is given up:
 * it was asked before, and would put the old data back.
 *
 * No request is sent. A write whose answer says only that something changed
 * calls `invalidateQueries` instead.
 *
 * @param queryClient - ra-core's query client.
 * @param queryKey - the key of the one query.
 * @param data - what it holds from now on.
 */
export function replaceCached<TData>(
  queryClient: QueryClient,
  queryKey: QueryKey,
  data: TData
): void {
  // In this order: a first read that is cancelled before there is data would
  // leave a page that loads for ever, if only for a moment.
  queryClient.setQueryData(queryKey, data)
  void queryClient.cancelQueries({ queryKey, exact: true })
}
