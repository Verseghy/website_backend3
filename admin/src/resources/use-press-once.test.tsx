/**
 * One press at a time (`use-press-once.ts`): when a button closes, and when it
 * opens again. The buttons that use it are tested where they are, and in
 * `second-press.test.tsx`.
 *
 * The next page is lazy, and the test holds it back: a navigation keeps the
 * page that it leaves until the next one is ready, as it does on a busy
 * computer.
 */
import { act, render, screen, waitFor } from "@testing-library/react"
import userEvent from "@testing-library/user-event"
import { Suspense, lazy } from "react"
import { RouterProvider, createMemoryRouter } from "react-router-dom"
import { beforeEach, describe, expect, it, vi } from "vitest"

import { holdBackQueryNews } from "@/test/query-news"

import { usePressOnce, type EndPress } from "./use-press-once"

/** The text that stands for the next page. */
const NEXT_PAGE = "a következő oldal"

/** The requests on their way, each with what ends its press. */
const send = vi.fn<(name: string, end: EndPress) => void>()

/** The button of one action. */
function ActionButton({ name }: { readonly name: string }) {
  const { isClosed, press } = usePressOnce()
  return (
    <button
      type="button"
      disabled={isClosed}
      onClick={() => {
        press((end) => {
          send(name, end)
        })
      }}
    >
      {name}
    </button>
  )
}

/** The page with the buttons. */
function ActionPage() {
  return (
    <>
      <ActionButton name="egyik" />
      <ActionButton name="másik" />
    </>
  )
}

/**
 * Mounts the buttons. The next page stays away until the test lets it come.
 *
 * @returns the two buttons, the current address, what leads to the next page
 *   as an answer does, a step back, and what lets the next page come.
 */
function mount() {
  let show: () => void = () => undefined
  const isReady = new Promise<void>((resolve) => {
    show = resolve
  })
  const NextPage = lazy(async () => {
    await isReady
    return { default: () => <p>{NEXT_PAGE}</p> }
  })
  const router = createMemoryRouter([
    { path: "/", element: <ActionPage /> },
    { path: "/next", element: <NextPage /> },
  ])
  render(
    <Suspense fallback="no page">
      <RouterProvider router={router} />
    </Suspense>
  )
  return {
    button: screen.getByRole("button", { name: "egyik" }),
    other: screen.getByRole("button", { name: "másik" }),
    address: () => router.state.location.pathname,
    leadOn: () => {
      void router.navigate("/next")
    },
    stepBack: () => act(() => router.navigate(-1)),
    showNextPage: () =>
      act(async () => {
        show()
        await isReady
      }),
  }
}

/**
 * Ends the press of a request, as its answer does.
 *
 * @param index - which request, in the order they were sent.
 * @param args - what the press ends with.
 */
async function answer(index: number, ...args: Parameters<EndPress>) {
  await act(async () => {
    send.mock.calls[index][1](...args)
    return Promise.resolve()
  })
}

/** Lets react-query's timers and what they render come to their end. */
const settled = () =>
  act(
    () =>
      new Promise<void>((resolve) => {
        setTimeout(resolve)
      })
  )

beforeEach(() => {
  send.mockReset()
})

describe("a button that takes one press at a time", () => {
  it("sends once, also when both presses come before React hears of the first", () => {
    const { button, other } = mount()
    act(() => {
      button.click()
      button.click()
    })
    expect(send).toHaveBeenCalledOnce()
    expect(button).toBeDisabled()
    // Each button counts its own presses.
    expect(other).toBeEnabled()
    act(() => {
      other.click()
    })
    expect(send.mock.calls.map(([name]) => name)).toEqual(["egyik", "másik"])
  })

  it("works again at once after a refusal", async () => {
    const { button } = mount()
    await userEvent.click(button)
    await answer(0, new Error("refused"), new Promise(() => undefined))
    expect(button).toBeEnabled()
    await userEvent.click(button)
    expect(send).toHaveBeenCalledTimes(2)
    expect(button).toBeDisabled()
  })

  it("works again after an answer that leads nowhere", async () => {
    const { button } = mount()
    await userEvent.click(button)
    await answer(0, null)
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    await userEvent.click(button)
    expect(send).toHaveBeenCalledTimes(2)
  })

  it("stays closed until the page that the answer leads to is there", async () => {
    const { button, address, leadOn, showNextPage } = mount()
    await userEvent.click(button)
    await act(async () => {
      leadOn()
      send.mock.calls[0][1](null)
      return Promise.resolve()
    })
    await settled()
    expect(address()).toBe("/next")
    expect(button).toBeInTheDocument()
    expect(button).toBeDisabled()
    act(() => {
      button.click()
    })
    expect(send).toHaveBeenCalledOnce()

    await showNextPage()
    expect(await screen.findByText(NEXT_PAGE)).toBeInTheDocument()
    expect(button).not.toBeInTheDocument()
  })

  it("works again after a step back before the next page was there", async () => {
    const { button, address, leadOn, stepBack } = mount()
    await userEvent.click(button)
    await act(async () => {
      leadOn()
      send.mock.calls[0][1](null)
      return Promise.resolve()
    })
    await settled()
    await stepBack()
    expect(address()).toBe("/")
    expect(button).toBeInTheDocument()
    expect(button).toBeEnabled()
    await userEvent.click(button)
    expect(send).toHaveBeenCalledTimes(2)
  })

  it.each([
    ["was read", (settle: (error?: Error) => void) => settle()],
    [
      "could not be read",
      (settle: (error?: Error) => void) => settle(new Error("no network")),
    ],
  ])("stays closed until what it did %s", async (_how, end) => {
    let settle: (error?: Error) => void = () => undefined
    const shown = new Promise<void>((resolve, reject) => {
      settle = (error) => {
        if (error === undefined) {
          resolve()
        } else {
          reject(error)
        }
      }
    })
    const { button } = mount()
    await userEvent.click(button)
    await answer(0, null, shown)
    await settled()
    expect(button).toBeDisabled()
    act(() => {
      button.click()
    })
    expect(send).toHaveBeenCalledOnce()
    end(settle)
    await waitFor(() => {
      expect(button).toBeEnabled()
    })
    await userEvent.click(button)
    expect(send).toHaveBeenCalledTimes(2)
  })

  it.each([
    ["what was read", Promise.resolve()],
    // What the answer itself said, as `setQueryData` keeps it.
    ["what was answered", undefined],
  ])("opens no sooner than the page hears of %s", async (_what, shown) => {
    const tell = holdBackQueryNews()
    const { button } = mount()
    await userEvent.click(button)
    await answer(0, null, shown)
    await settled()
    expect(button).toBeDisabled()
    tell()
    expect(button).toBeEnabled()
  })
})
