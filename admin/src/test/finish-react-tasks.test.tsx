/**
 * What a test leaves to React's scheduler is done before the next test, and so
 * before the window of the last one goes (`finish-react-tasks.ts`). The first
 * test leaves a page half rendered, and the second finds it finished: neither
 * waits for it.
 */
import { startTransition, useEffect } from "react"
import { createRoot } from "react-dom/client"
import { describe, expect, it } from "vitest"

/** What became of the page, in order. */
const log: string[] = []

/** Takes a millisecond to render: React needs many tasks for a page of many. */
function Slow() {
  const end = performance.now() + 1
  while (performance.now() < end);
  return null
}

/** A page that notes when its effect runs, which is a task after the last one. */
function Page() {
  useEffect(() => {
    log.push("shown")
  }, [])
  return Array.from({ length: 100 }, (_, index) => <Slow key={index} />)
}

describe("the work that a test leaves to React", () => {
  it("is not awaited by the test itself", () => {
    const root = createRoot(document.createElement("div"))
    startTransition(() => {
      root.render(<Page />)
    })
    expect(log).toEqual([])
  })

  it("is done before the next test", () => {
    expect(log).toEqual(["shown"])
  })
})
