/**
 * The admin's query client (`./admin-query-client.ts`): an answer to a question
 * that was asked before a write ended is never kept as fresh. Every answer here
 * comes when the test says so, so nothing depends on speed.
 *
 * The first group shows what TanStack Query's own client does, which is why the
 * module exists. When it fails after an update of the library, read whether the
 * library keeps the rule by itself now, and the module can go.
 *
 * What each write of the admin asks again is tested with the write, through
 * `src/test/overtaken-read.ts`.
 */
import {
  QueryClient,
  QueryObserver,
  onlineManager,
  type QueryKey,
  type QueryObserverResult,
} from "@tanstack/react-query"
import { act, renderHook, waitFor } from "@testing-library/react"
import {
  CoreAdminContext,
  useCreate,
  useDelete,
  useGetMany,
  useGetManyAggregate,
  useUpdate,
  type DataProvider,
} from "ra-core"
import type { ReactNode } from "react"
import { afterEach, describe, expect, it, onTestFinished, vi } from "vitest"

import { overtakenRead } from "@/test/overtaken-read"
import { held } from "@/test/saved-form"

import {
  createAdminQueryClient,
  madeOf,
  readFirstReadsAgain,
  replaceCached,
} from "./admin-query-client"

/** The key of the list that the tests read. */
const LIST: QueryKey = ["labels", "getList", { page: 1 }]

/** One request of a {@link server}: the test answers or refuses it. */
interface Asked {
  readonly answer: (data: string) => void
  readonly refuse: (error: Error) => void
  readonly signal: AbortSignal
}

/**
 * A server that answers when the test says so, in any order. It answers a
 * cancelled request too, as one does that has already sent its answer.
 *
 * @returns the query function, and its requests in the order of the questions.
 */
function server() {
  const asked: Asked[] = []
  const queryFn = ({ signal }: { readonly signal: AbortSignal }) =>
    new Promise<string>((resolve, reject) => {
      asked.push({ answer: resolve, refuse: reject, signal })
    })
  return { asked, queryFn }
}

/**
 * Opens a page that shows one query, and notes every state that it shows.
 *
 * @param client - the query client.
 * @param queryFn - reads the query.
 * @param queryKey - its key.
 * @returns the page.
 */
function open(
  client: QueryClient,
  queryFn: (context: { readonly signal: AbortSignal }) => Promise<string>,
  queryKey: QueryKey = LIST
) {
  const page = new QueryObserver(client, { queryKey, queryFn, retry: false })
  const shown: QueryObserverResult<string>[] = []
  const close = page.subscribe((result) => shown.push(result))
  onTestFinished(close)
  return { page, shown, close, now: () => page.getCurrentResult() }
}

/**
 * The admin's client as it is on a page: it hears of the network.
 *
 * @returns the client, which stops listening with the test.
 */
function mountedClient(): QueryClient {
  const client = createAdminQueryClient()
  client.mount()
  onTestFinished(() => client.unmount())
  return client
}

/** Lets every promise and notification that waits for no answer run. */
async function settle(): Promise<void> {
  await new Promise((resolve) => setTimeout(resolve, 0))
  await new Promise((resolve) => setTimeout(resolve, 0))
}

afterEach(() => {
  onlineManager.setOnline(true)
})

describe("TanStack Query's own client", () => {
  it("joins a first read that is asked again, and keeps its older answer as fresh", async () => {
    const client = new QueryClient()
    const { asked, queryFn } = server()
    const { now } = open(client, queryFn)
    const again = client.invalidateQueries({ queryKey: LIST })
    asked[0].answer("before the write")
    await again
    expect(asked).toHaveLength(1)
    expect(now()).toMatchObject({ data: "before the write", isFetching: false })
    expect(client.getQueryState(LIST)?.isInvalidated).toBe(false)
  })

  it("repeats a read of a query that has data", async () => {
    const client = new QueryClient()
    const { asked, queryFn } = server()
    client.setQueryData(LIST, "cached")
    const { now } = open(client, queryFn)
    const again = client.invalidateQueries({ queryKey: LIST })
    expect(asked).toHaveLength(2)
    asked[1].answer("after the write")
    asked[0].answer("before the write")
    await again
    expect(now()).toMatchObject({ data: "after the write", isFetching: false })
  })

  it("keeps the older answer of a read that no page waits for, also with data", async () => {
    const client = new QueryClient()
    const { asked, queryFn } = server()
    client.setQueryData(LIST, "cached")
    const read = client.fetchQuery({ queryKey: LIST, queryFn })
    await client.invalidateQueries({ queryKey: LIST })
    asked[0].answer("before the write")
    expect(await read).toBe("before the write")
    expect(asked).toHaveLength(1)
    expect(client.getQueryState(LIST)?.isInvalidated).toBe(false)
  })
})

describe("a query that is asked again while it is read", () => {
  it.each([
    ["before", [0, 1]],
    ["after", [1, 0]],
  ])(
    "keeps the newer answer when the older one comes %s it",
    async (_when, order) => {
      const client = createAdminQueryClient()
      const { asked, queryFn } = server()
      const { now } = open(client, queryFn)
      const again = client.invalidateQueries({ queryKey: LIST })
      expect(asked).toHaveLength(2)
      for (const request of order) {
        asked[request].answer(["before the write", "after the write"][request])
        await settle()
      }
      await again
      expect(now()).toMatchObject({
        data: "after the write",
        isFetching: false,
        isStale: true,
      })
      expect(asked).toHaveLength(2)
    }
  )

  it("goes on loading, without an error, and ends the older request", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { now, shown } = open(client, queryFn)
    void client.invalidateQueries({ queryKey: LIST })
    expect(asked[0].signal.aborted).toBe(true)
    // As `fetch` does with a request that was ended.
    asked[0].refuse(new DOMException("Aborted", "AbortError"))
    await settle()
    expect(now()).toMatchObject({ status: "pending", isFetching: true })
    asked[1].answer("after the write")
    await settle()
    expect(now()).toMatchObject({ status: "success", data: "after the write" })
    // No state between the two that a page would show as an error, or as a
    // page that loads for ever.
    expect(shown.filter(({ isError }) => isError)).toEqual([])
    expect(
      shown.filter(({ isPending, isFetching }) => isPending && !isFetching)
    ).toEqual([])
  })

  it("shows the failure of the newer read, not that of the older one", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { now } = open(client, queryFn)
    void client.invalidateQueries({ queryKey: LIST })
    asked[1].refuse(new Error("the newer read"))
    asked[0].refuse(new Error("the older read"))
    await settle()
    expect(now()).toMatchObject({
      status: "error",
      isFetching: false,
      error: new Error("the newer read"),
    })
  })

  it("keeps the answer that was asked after the last of two writes", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { now } = open(client, queryFn)
    const first = client.invalidateQueries({ queryKey: LIST })
    const second = client.invalidateQueries({ queryKey: LIST })
    expect(asked).toHaveLength(3)
    asked[1].answer("between the writes")
    asked[2].answer("after both")
    asked[0].answer("before the writes")
    await Promise.all([first, second])
    await settle()
    expect(now()).toMatchObject({ data: "after both", isFetching: false })
    // And no read asks for another one.
    expect(asked).toHaveLength(3)
  })

  it("is asked again by its own `refetch` too", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { page, now } = open(client, queryFn)
    const again = page.refetch()
    asked[0].answer("before the write")
    await settle()
    expect(now().data).toBeUndefined()
    asked[1].answer("after the write")
    expect((await again).data).toBe("after the write")
  })

  it("waits for the network as before, and then asks once", async () => {
    const client = mountedClient()
    const { asked, queryFn } = server()
    onlineManager.setOnline(false)
    const { now } = open(client, queryFn)
    void client.invalidateQueries({ queryKey: LIST })
    expect(now()).toMatchObject({ status: "pending", fetchStatus: "paused" })
    expect(asked).toHaveLength(0)
    onlineManager.setOnline(true)
    await settle()
    expect(asked).toHaveLength(1)
    asked[0].answer("after the write")
    await settle()
    expect(now()).toMatchObject({ data: "after the write", isFetching: false })
  })

  it("gives whoever waits for a read of no page the newer answer", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    client.setQueryData(LIST, "cached")
    const read = client.fetchQuery({ queryKey: LIST, queryFn })
    void client.invalidateQueries({ queryKey: LIST })
    expect(asked).toHaveLength(2)
    asked[0].answer("before the write")
    asked[1].answer("after the write")
    expect(await read).toBe("after the write")
    expect(client.getQueryData(LIST)).toBe("after the write")
  })
})

describe("what was not overtaken", () => {
  it("goes on: the read of a query that the write does not concern", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { now } = open(client, queryFn, ["posts", "getList"])
    await client.invalidateQueries({ queryKey: LIST })
    expect(asked).toHaveLength(1)
    expect(asked[0].signal.aborted).toBe(false)
    asked[0].answer("the posts")
    await settle()
    expect(now().data).toBe("the posts")
  })

  it("costs no request: a cached query is read as TanStack Query reads it", async () => {
    for (const client of [new QueryClient(), createAdminQueryClient()]) {
      const { asked, queryFn } = server()
      const { close } = open(client, queryFn)
      asked[0].answer("the list")
      await settle()
      // The open page reads once, the left one not at all.
      void client.invalidateQueries({ queryKey: LIST })
      expect(asked).toHaveLength(2)
      asked[1].answer("the list")
      await settle()
      close()
      await client.invalidateQueries({ queryKey: LIST })
      expect(asked).toHaveLength(2)
      expect(client.getQueryState(LIST)?.isInvalidated).toBe(true)
    }
  })

  it("is joined: a read that another page or a returning network asks for", async () => {
    const client = mountedClient()
    const { asked, queryFn } = server()
    const first = open(client, queryFn)
    const second = open(client, queryFn)
    onlineManager.setOnline(false)
    onlineManager.setOnline(true)
    await settle()
    expect(asked).toHaveLength(1)
    asked[0].answer("the list")
    await settle()
    expect(first.now().data).toBe("the list")
    expect(second.now().data).toBe("the list")
  })
})

describe("a page that is left, and a sign-out", () => {
  it("leaves nothing behind when the page is left during the repeated read", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { close } = open(client, queryFn)
    void client.invalidateQueries({ queryKey: LIST })
    close()
    expect(asked[1].signal.aborted).toBe(true)
    asked[0].answer("before the write")
    asked[1].answer("after the write")
    await settle()
    expect(client.getQueryState(LIST)).toMatchObject({
      data: undefined,
      fetchStatus: "idle",
    })
    // The next visit reads anew.
    const { now } = open(client, queryFn)
    expect(asked).toHaveLength(3)
    asked[2].answer("the next visit")
    await settle()
    expect(now().data).toBe("the next visit")
  })

  it("keeps and asks nothing after a sign-out has emptied the cache", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { close } = open(client, queryFn)
    client.fetchQuery({ queryKey: ["labels", "names"], queryFn }).catch(vi.fn())
    void client.invalidateQueries()
    expect(asked).toHaveLength(4)
    client.clear()
    close()
    for (const { answer, signal } of asked) {
      expect(signal.aborted).toBe(true)
      answer("of the account that signed out")
    }
    await client.invalidateQueries()
    await settle()
    expect(client.getQueryCache().getAll()).toEqual([])
    expect(asked).toHaveLength(4)
  })
})

describe("replaceCached", () => {
  it.each([
    ["first", undefined],
    ["later", "cached"],
  ])(
    "gives up a %s read, whose older answer would replace the data",
    async (_which, cached) => {
      const client = createAdminQueryClient()
      const { asked, queryFn } = server()
      client.setQueryData(LIST, cached)
      const { now, shown } = open(client, queryFn)
      expect(asked).toHaveLength(1)
      replaceCached(client, LIST, "the write's answer")
      expect(asked[0].signal.aborted).toBe(true)
      asked[0].answer("before the write")
      await settle()
      expect(now()).toMatchObject({
        status: "success",
        data: "the write's answer",
        isFetching: false,
      })
      expect(asked).toHaveLength(1)
      expect(shown.map(({ status }) => status)).not.toContain("error")
      expect(
        shown.filter(({ isPending, isFetching }) => isPending && !isFetching)
      ).toEqual([])
    }
  )

  it("leaves the reads of longer keys alone", async () => {
    const client = createAdminQueryClient()
    const { asked, queryFn } = server()
    const { now } = open(client, queryFn)
    replaceCached(client, ["labels", "getList"], "another query")
    asked[0].answer("the list")
    await settle()
    expect(now().data).toBe("the list")
  })
})

/**
 * Runs a hook of ra-core over the admin's client.
 *
 * @param dataProvider - the methods that the test calls.
 * @param useHook - the hook.
 * @returns the hook's result and the client.
 */
function renderWithRaCore<T>(
  dataProvider: Readonly<Record<string, unknown>>,
  useHook: () => T
) {
  const client = createAdminQueryClient()
  const hook = renderHook(useHook, {
    wrapper: ({ children }: { readonly children: ReactNode }) => (
      <CoreAdminContext
        dataProvider={dataProvider as unknown as DataProvider}
        queryClient={client}
      >
        {children}
      </CoreAdminContext>
    ),
  })
  return { ...hook, client }
}

/** The label that the writes of ra-core's hooks answer. */
const SAVED = { id: 7, name: "Új név" }

describe("ra-core's own writes", () => {
  it.each(["getList", "getInfiniteList", "getMany", "getManyReference"])(
    "read %s again that an update overtook",
    async (read) => {
      const update = vi.fn(async () => ({ data: SAVED }))
      const { result, client } = renderWithRaCore({ update }, () => useUpdate())
      const list = overtakenRead(client, ["labels", read, {}])
      const other = overtakenRead(client, ["posts", read, {}])
      await act(() =>
        result.current[0](
          "labels",
          { id: 7, data: SAVED },
          { returnPromise: true }
        )
      )
      await list.expectNewAnswer()
      expect(list.asked()).toBe(2)
      expect(other.asked()).toBe(1)
    }
  )

  it("read the updated record again, and no other one", async () => {
    const update = vi.fn(async () => ({ data: SAVED }))
    const { result, client } = renderWithRaCore({ update }, () => useUpdate())
    const { asked, queryFn } = server()
    const record = open(client, queryFn, ["labels", "getOne", { id: "7" }])
    const other = open(client, queryFn, ["labels", "getOne", { id: "8" }])
    await act(() =>
      result.current[0](
        "labels",
        { id: 7, data: SAVED },
        { returnPromise: true }
      )
    )
    expect(asked).toHaveLength(3)
    // ra-core has put the saved record into the cache meanwhile, and the
    // answer that was asked before the save does not replace it.
    asked[0].answer("before the save")
    asked[1].answer("the other record")
    await settle()
    expect(record.now().data).toMatchObject(SAVED)
    asked[2].answer("after the save")
    await settle()
    expect(record.now().data).toBe("after the save")
    expect(other.now().data).toBe("the other record")
  })

  it("read a list again that was opened and answered during a create", async () => {
    const { promise, letGo } = held<{ data: typeof SAVED }>()
    const { result, client } = renderWithRaCore({ create: () => promise }, () =>
      useCreate()
    )
    const pressed = result.current[0](
      "labels",
      { data: { name: "Új név" } },
      { returnPromise: true }
    )
    await settle()
    const { asked, queryFn } = server()
    const list = open(client, queryFn)
    asked[0].answer("without the new label")
    await settle()
    expect(list.now()).toMatchObject({ isFetching: false })
    await act(async () => {
      letGo({ data: SAVED })
      await pressed
    })
    expect(asked).toHaveLength(2)
    asked[1].answer("with the new label")
    await settle()
    expect(list.now().data).toBe("with the new label")
  })

  it("read a list again whose first read a create overtook", async () => {
    const create = vi.fn(async () => ({ data: SAVED }))
    const { result, client } = renderWithRaCore({ create }, () => useCreate())
    const list = overtakenRead(client, LIST)
    await act(() =>
      result.current[0](
        "labels",
        { data: { name: "Új név" } },
        { returnPromise: true }
      )
    )
    await list.expectNewAnswer()
  })

  it("read a list again that a delete overtook, but not the deleted record", async () => {
    const remove = vi.fn(async () => ({ data: SAVED }))
    const { result, client } = renderWithRaCore({ delete: remove }, () =>
      useDelete()
    )
    const list = overtakenRead(client, LIST)
    const record = overtakenRead(client, ["labels", "getOne", { id: "7" }])
    await act(() =>
      result.current[0](
        "labels",
        { id: 7 },
        { returnPromise: true, mutationMode: "pessimistic" }
      )
    )
    await list.expectNewAnswer()
    expect(record.asked()).toBe(1)
  })

  it("read nothing again when no read was on its way, or when the write failed", async () => {
    // ra-core logs the refusal.
    vi.spyOn(console, "error").mockImplementation(() => undefined)
    const update = vi.fn(async () => ({ data: SAVED }))
    const { result, client } = renderWithRaCore({ update }, () => useUpdate())
    const { asked, queryFn } = server()
    const read = open(client, queryFn)
    asked[0].answer("the list")
    await settle()
    const save = () =>
      act(() =>
        result.current[0](
          "labels",
          { id: 7, data: SAVED },
          { returnPromise: true }
        )
      )
    // The press comes later than the answer, as an editor's does.
    await new Promise((resolve) => setTimeout(resolve, 5))
    await save()
    expect(asked).toHaveLength(1)
    expect(read.now().data).toBe("the list")

    const running = open(client, queryFn, [...LIST, "another page"])
    expect(asked).toHaveLength(2)
    update.mockRejectedValueOnce(new Error("refused"))
    await expect(save()).rejects.toThrow("refused")
    expect(asked).toHaveLength(2)
    expect(asked[1].signal.aborted).toBe(false)
    asked[1].answer("another page")
    await settle()
    expect(running.now().data).toBe("another page")
  })
})

describe("a page that is made of the records of another resource", () => {
  /** A week of canteen days, whose key names the weeks. */
  const WEEK = {
    queryKey: ["canteen_weeks", "getCanteenWeek", 2026, 53],
    meta: madeOf("canteen_days"),
  }

  it.each(["read again by a trash step", "updated", "created"])(
    "is read again when its first read was overtaken: the records are %s",
    async (write) => {
      const dataProvider = {
        update: async () => ({ data: SAVED }),
        create: async () => ({ data: SAVED }),
      }
      const { result, client } = renderWithRaCore(dataProvider, () => ({
        update: useUpdate()[0],
        create: useCreate()[0],
      }))
      const { asked, queryFn } = server()
      const week = new QueryObserver(client, { ...WEEK, queryFn })
      onTestFinished(week.subscribe(() => {}))
      const other = open(client, queryFn, ["canteen_weeks", "getDefaults"])
      const take = async (resource: string) => {
        const options = { returnPromise: true } as const
        const params = { id: 7, data: SAVED }
        if (write === "updated") {
          await result.current.update(resource, params, options)
        } else if (write === "created") {
          await result.current.create(resource, params, options)
        } else {
          void readFirstReadsAgain(client, resource)
        }
      }
      await act(() => take("dishes"))
      expect(asked).toHaveLength(2)
      await act(() => take("canteen_days"))
      expect(asked).toHaveLength(3)
      asked[2].answer("with the day")
      asked[0].answer("without the day")
      await settle()
      expect(week.getCurrentResult().data).toBe("with the day")
      expect(other.now().isFetching).toBe(true)
      // What is shown stays: a form may hold what was typed over it.
      await act(() => take("canteen_days"))
      expect(asked).toHaveLength(3)
    }
  )
})

describe("the names of several pickers, which ra-core reads with one request", () => {
  it("are read again with one request, and the older names never stay", async () => {
    const answers: ((name: string) => void)[] = []
    const getMany = vi.fn(
      (_resource: string, { ids }: { readonly ids: readonly number[] }) =>
        new Promise((resolve) => {
          answers.push((name) =>
            resolve({ data: ids.map((id) => ({ id, name: `${name} ${id}` })) })
          )
        })
    )
    const { result, client } = renderWithRaCore({ getMany }, () => [
      useGetManyAggregate("labels", { ids: [1] }).data,
      useGetManyAggregate("labels", { ids: [2] }).data,
      useGetMany("labels", { ids: [3] }).data,
    ])
    await waitFor(() => expect(getMany).toHaveBeenCalledTimes(2))
    act(() => {
      void client.invalidateQueries({ queryKey: ["labels"] })
    })
    await waitFor(() => expect(getMany).toHaveBeenCalledTimes(4))
    await act(async () => {
      answers.slice(0, 2).forEach((answer) => answer("régi"))
      await settle()
    })
    await act(async () => {
      answers.slice(2).forEach((answer) => answer("új"))
      await settle()
    })
    expect(result.current).toEqual([
      [{ id: 1, name: "új 1" }],
      [{ id: 2, name: "új 2" }],
      [{ id: 3, name: "új 3" }],
    ])
    expect(getMany).toHaveBeenCalledTimes(4)
  })
})
