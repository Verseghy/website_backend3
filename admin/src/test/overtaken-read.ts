/**
 * A page that a write overtakes, for the tests of the admin's writes: it reads
 * a list, a tree, a history or a name for the first time while the write runs,
 * and the answer, which says what was stored before the write, comes after the
 * write's own.
 *
 * It stands in for the page that an editor opens during the write, or that the
 * write itself leads to. The rule that it checks, and why TanStack Query alone
 * does not keep it, are in `src/data-provider/admin-query-client.ts`.
 */
import {
  QueryObserver,
  type QueryClient,
  type QueryKey,
} from "@tanstack/react-query"
import { waitFor } from "@testing-library/react"
import { expect, onTestFinished } from "vitest"

/** What the page shows of a read that was answered before the write. */
const BEFORE = ["before the write"]

/** What the page shows of a read that was asked after the write. */
const AFTER = ["after the write"]

/** The page, as {@link overtakenRead} opens it. */
export interface OvertakenRead {
  /**
   * How often the page has asked so far.
   *
   * @returns the number of requests, the first one included.
   */
  readonly asked: () => number
  /**
   * Lets the first answer come, with what was stored before the write, and
   * expects the page to end up with what is stored now. Call it once the write
   * has been answered.
   */
  readonly expectNewAnswer: () => Promise<void>
}

/**
 * Opens a page that reads a query for the first time. It closes with the test.
 *
 * @param queryClient - the client of the write under test.
 * @param queryKey - the key of the page's query, as the real page has it.
 * @returns the page, whose read has been sent.
 */
export function overtakenRead(
  queryClient: QueryClient,
  queryKey: QueryKey
): OvertakenRead {
  let answerFirst = () => {}
  let asked = 0
  const page = new QueryObserver(queryClient, {
    queryKey,
    queryFn: () => {
      asked += 1
      return asked > 1
        ? AFTER
        : new Promise<string[]>((resolve) => {
            answerFirst = () => resolve(BEFORE)
          })
    },
  })
  onTestFinished(page.subscribe(() => {}))
  expect(asked).toBe(1)
  return {
    asked: () => asked,
    expectNewAnswer: async () => {
      expect(page.getCurrentResult().data).not.toEqual(BEFORE)
      answerFirst()
      await waitFor(() => {
        expect(page.getCurrentResult().isFetching).toBe(false)
        expect(page.getCurrentResult().data).toEqual(AFTER)
      })
    },
  }
}
