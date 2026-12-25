/**
 * The limit of the unit tests' waits, which `setup.ts` sets.
 *
 * React renders a change of page as a transition: in slices of 5 ms, which
 * any urgent update throws away. It stops putting a transition off after five
 * seconds, and then renders it in one go. On a busy machine a test gets its
 * page only then, so a wait of five seconds gives up in the same moment. The
 * test holds a page back like that and waits for it as every test does.
 */
import { startTransition, useEffect, useState } from "react"
import { flushSync } from "react-dom"
import { render, screen } from "@testing-library/react"
import { expect, it } from "vitest"

/** Takes a millisecond to render, so that a page of many takes many slices. */
function Slow() {
  const end = performance.now() + 1
  while (performance.now() < end);
  return null
}

/**
 * Changes its page in a transition, beside an urgent update every 4 ms until
 * the new page shows.
 */
function PageHeldBack() {
  const [page, setPage] = useState("the first page")
  const [, setTick] = useState(0)
  useEffect(() => {
    // From a timer, so outside `act`, which would render it at once.
    const change = setTimeout(() => {
      startTransition(() => setPage("the second page"))
    })
    return () => clearTimeout(change)
  }, [])
  useEffect(() => {
    if (page === "the second page") {
      return
    }
    const urgent = setInterval(() => {
      flushSync(() => setTick((tick) => tick + 1))
    }, 4)
    return () => clearInterval(urgent)
  }, [page])
  return (
    <>
      <p>{page}</p>
      {page === "the second page" &&
        Array.from({ length: 50 }, (_, index) => <Slow key={index} />)}
    </>
  )
}

it("a wait outlasts the five seconds for which React puts off a change of page", async () => {
  render(<PageHeldBack />)
  const start = performance.now()
  expect(await screen.findByText("the second page")).toBeInTheDocument()
  // Held back until React's limit, or the test would show nothing.
  expect(performance.now() - start).toBeGreaterThan(4_500)
})
