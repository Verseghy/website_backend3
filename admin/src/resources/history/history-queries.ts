/**
 * The history panel's queries: react-query over the data provider's history
 * methods (`src/data-provider/history-methods.ts`), which ra-core has no
 * hooks for.
 *
 * A list loads page by page, newest first, so any revision can be reached
 * and a long history costs nothing until somebody asks for it. None of the
 * queries is retried by itself: react-query's three attempts would hide a
 * failure for seconds, and the panel has a button for it.
 */
import {
  useInfiniteQuery,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query"
import { useDataProvider, type Identifier } from "ra-core"
import { use, useState } from "react"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import type { RevisionFieldResponse } from "@/bindings/RevisionFieldResponse"
import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import type { HistoryPageParams } from "@/data-provider/history-methods"
import type { ListPage } from "@/data-provider/list-handlers"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { useNotifyRejection } from "@/resources/notify-rejection"

import {
  ConfirmedRefusalContext,
  RevisionLoaderContext,
} from "./LoadedRevision"
import { refusedReasons } from "./revision-values"

/** A record whose history is shown. */
export interface HistoryRecord {
  /** The ra-core resource. */
  readonly resource: string
  /** The record's id. */
  readonly id: Identifier
}

/** One of the two lists of a history, as far as it is loaded. */
export interface HistoryList<Row> {
  /** The loaded rows, newest first; `undefined` before the first answer. */
  readonly rows: readonly Row[] | undefined
  /** Whether the last request failed. */
  readonly failed: boolean
  /** Whether a request is under way. */
  readonly loading: boolean
  /** Whether older rows are left to load. */
  readonly hasOlder: boolean
  /** Loads the next page of older rows. */
  readonly loadOlder: () => void
  /** Asks again after a failure. */
  readonly retry: () => void
}

/**
 * The key that both lists of a record's history are cached under.
 *
 * @param record - the record.
 * @returns the key's start. The id is text: ra-core has it as text from the
 *   address and as a number from the record.
 */
function historyKey({ resource, id }: HistoryRecord): readonly string[] {
  return [resource, "history", String(id)]
}

/**
 * One list of a record's history.
 *
 * @param record - the record.
 * @param name - the list's part of the cache key.
 * @param getPage - asks for one page.
 * @param keyOf - a row's number, which no other row of the list has.
 * @returns the list.
 */
function useHistoryList<Row>(
  record: HistoryRecord,
  name: string,
  getPage: (params: HistoryPageParams) => Promise<ListPage<Row>>,
  keyOf: (row: Row) => number
): HistoryList<Row> {
  const query = useInfiniteQuery({
    queryKey: [...historyKey(record), name],
    queryFn: async ({ pageParam, signal }) => {
      const { data, total } = await getPage({
        id: record.id,
        page: pageParam,
        signal,
      })
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider), while the page is being left.
      return Array.isArray(data) ? { data, total } : { data: [], total: 0 }
    },
    initialPageParam: 1,
    getNextPageParam: (last, pages) =>
      last.data.length > 0 &&
      pages.reduce((sum, page) => sum + page.data.length, 0) < last.total
        ? pages.length + 1
        : undefined,
    retry: false,
  })
  // A row written between two pages moves the rest on, so the next page
  // starts with a row that is already loaded.
  const rows = query.data && [
    ...new Map(
      query.data.pages
        .flatMap((page) => page.data)
        .map((row) => [keyOf(row), row])
    ).values(),
  ]
  return {
    rows,
    failed: query.isError,
    loading: query.isFetching,
    hasOlder: query.hasNextPage,
    loadOlder: () => void query.fetchNextPage(),
    retry: () =>
      void (query.isFetchNextPageError
        ? query.fetchNextPage()
        : query.refetch()),
  }
}

/**
 * A record's revisions.
 *
 * @param record - the record.
 * @returns the list.
 */
export function useRevisions(record: HistoryRecord) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useHistoryList(
    record,
    "revisions",
    (params) => dataProvider.getRevisions(record.resource, params),
    ({ revision_no }) => revision_no
  )
}

/**
 * The activity entries about a record.
 *
 * @param record - the record.
 * @returns the list.
 */
export function useActivity(record: HistoryRecord) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useHistoryList(
    record,
    "activity",
    (params) => dataProvider.getActivity(record.resource, params),
    ({ id }) => id
  )
}

/**
 * The fields that a record had at one revision. A revision never changes, so
 * it is asked for once.
 *
 * @param record - the record.
 * @param revisionNo - the revision's number.
 * @returns the react-query result.
 */
export function useRevisionFields(record: HistoryRecord, revisionNo: number) {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery({
    queryKey: [
      record.resource,
      "revision-fields",
      String(record.id),
      revisionNo,
    ],
    queryFn: async ({ signal }): Promise<readonly RevisionFieldResponse[]> => {
      const { data } = await dataProvider.getRevisionFields(record.resource, {
        id: record.id,
        revisionNo,
        signal,
      })
      // `{}` after a refusal that signed the user out, as above.
      return data.fields ?? []
    },
    staleTime: Infinity,
    retry: false,
  })
}

/** A revision whose loading waits for the editor's answer. */
export interface RefusedRevision {
  /** The revision as the server sent it. */
  readonly revision: RevisionFieldsResponse
  /**
   * Why the server refused the stored body of its rich-text fields, each
   * reason once (`refusedReasons`).
   */
  readonly reasons: readonly ContentRefusal[]
}

/** What {@link useLoadRevision} returns. */
export interface LoadRevisionState {
  /**
   * Loads a revision into the edit form, or asks first: see
   * {@link LoadRevisionState.asking}.
   *
   * @param revisionNo - the revision's number.
   */
  readonly load: (revisionNo: number) => void
  /** Whether the server's answer is awaited. */
  readonly isPending: boolean
  /**
   * A revision with a body that the server refused, and so sent as `""`
   * with the reason beside it, which waits until the editor confirms or
   * cancels: loaded, it would put the empty body in place of the form's
   * (research: DECISIONS R70 (D327)). `undefined` while nothing waits.
   */
  readonly asking: RefusedRevision | undefined
  /**
   * Loads the revision that waits, and asks no more: the edit page keeps
   * the answer, so the body editor does not ask about the loaded `""`
   * before a save either.
   */
  readonly confirm: () => void
  /** Drops the revision that waits: the form stays as it is. */
  readonly cancel: () => void
}

/**
 * Reads a revision for the edit form.
 *
 * It asks the server every time: the cached fields of {@link useRevisionFields}
 * never go stale, but a row that a field names can be purged meanwhile. A
 * refusal is a notification, and the form stays as it is. A revision with a
 * rich-text body that the server refused is not loaded at once: it waits in
 * {@link LoadRevisionState.asking} for the editor's answer, whatever the form
 * keeps, since no form keeps its body (ADR 0063). The edit page keeps a
 * confirmed answer (`ConfirmedRefusalContext`), which spares the body editor
 * its own question about that `""` (research: DECISIONS R70 (D327)).
 *
 * @param record - the record.
 * @returns see {@link LoadRevisionState}.
 */
export function useLoadRevision(record: HistoryRecord): LoadRevisionState {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const notifyRejection = useNotifyRejection()
  const loader = use(RevisionLoaderContext)
  const confirmedRefusal = use(ConfirmedRefusalContext)
  const [asking, setAsking] = useState<RefusedRevision>()
  const { mutate, isPending } = useMutation({
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    mutationFn: async (revisionNo: number) => {
      const { data } = await dataProvider.getRevisionFields(record.resource, {
        id: record.id,
        revisionNo,
      })
      return data
    },
  })
  return {
    load: (revisionNo) =>
      // react-query drops these callbacks with the panel, so an answer that
      // comes late never reaches the next record's form.
      mutate(revisionNo, {
        onSuccess: (revision) => {
          // `{}` after a refusal that signed the user out, as above.
          if (revision.fields === undefined) {
            return
          }
          const reasons = refusedReasons(revision.fields)
          if (reasons.length === 0) {
            loader?.current?.(revision)
          } else {
            setAsking({ revision, reasons })
          }
        },
        onError: notifyRejection,
      }),
    isPending,
    asking,
    confirm: () => {
      if (asking !== undefined) {
        // Kept before the load, in the same event, so the body editor never
        // sees the loaded `""` without the answer that covers it.
        confirmedRefusal?.confirm(record, asking.revision)
        // The loader moves the focus to its notice above the form, which the
        // closing dialog leaves there.
        loader?.current?.(asking.revision)
        setAsking(undefined)
      }
    },
    cancel: () => setAsking(undefined),
  }
}

/**
 * Reads a record's history again after a save that stays on the edit page:
 * ra-core refreshes only its own queries.
 *
 * @returns a function of the saved record.
 */
export function useRefreshHistory(): (record: HistoryRecord) => void {
  const queryClient = useQueryClient()
  return (record) => {
    void queryClient.invalidateQueries({ queryKey: historyKey(record) })
  }
}
