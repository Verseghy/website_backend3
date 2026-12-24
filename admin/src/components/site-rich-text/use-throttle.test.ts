/**
 * The throttle of the body editor's sends (editor.md §4.5, about 150 ms):
 * the first call goes out at once, the calls within the delay become one at
 * its end with the latest arguments, `flush` sends a waiting call now,
 * `cancel` drops it, and an unmount drops it too.
 */
import { act, renderHook } from "@testing-library/react"
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest"

import { useThrottle } from "./use-throttle"

beforeEach(() => {
  vi.useFakeTimers()
})

afterEach(() => {
  vi.useRealTimers()
})

/**
 * Mounts a throttle of 150 ms over a stub, on the fake clock.
 *
 * @returns the stub and the hook's result.
 */
function mountThrottle() {
  const callback = vi.fn<(value: string) => void>()
  // `Date.now`, the default clock, is the fake one.
  const hook = renderHook(() => useThrottle(callback, 150))
  return { callback, hook }
}

describe("useThrottle", () => {
  it("calls at once, then once at the end of the delay with the latest arguments", () => {
    vi.setSystemTime(10_000)
    const { callback, hook } = mountThrottle()
    act(() => hook.result.current.call("a"))
    expect(callback.mock.calls).toEqual([["a"]])
    act(() => {
      hook.result.current.call("b")
      hook.result.current.call("c")
    })
    expect(callback).toHaveBeenCalledTimes(1)
    act(() => {
      vi.advanceTimersByTime(149)
    })
    expect(callback).toHaveBeenCalledTimes(1)
    act(() => {
      vi.advanceTimersByTime(1)
    })
    expect(callback.mock.calls).toEqual([["a"], ["c"]])
  })

  it("sends a waiting call at once on flush, and nothing when none waits", () => {
    vi.setSystemTime(10_000)
    const { callback, hook } = mountThrottle()
    act(() => {
      hook.result.current.call("a")
      hook.result.current.call("b")
    })
    act(() => {
      expect(hook.result.current.flush()).toBe(true)
    })
    expect(callback.mock.calls).toEqual([["a"], ["b"]])
    act(() => {
      expect(hook.result.current.flush()).toBe(false)
    })
    act(() => {
      vi.advanceTimersByTime(1000)
    })
    expect(callback).toHaveBeenCalledTimes(2)
  })

  it("drops a waiting call on cancel and on unmount", () => {
    vi.setSystemTime(10_000)
    const { callback, hook } = mountThrottle()
    act(() => {
      hook.result.current.call("a")
      hook.result.current.call("b")
    })
    act(() => hook.result.current.cancel())
    act(() => {
      vi.advanceTimersByTime(1000)
    })
    expect(callback.mock.calls).toEqual([["a"]])
    act(() => hook.result.current.call("c"))
    act(() => hook.result.current.call("d"))
    hook.unmount()
    act(() => {
      vi.advanceTimersByTime(1000)
    })
    expect(callback.mock.calls).toEqual([["a"], ["c"]])
  })

  it("calls the latest callback and keeps its controls while the delay stays", () => {
    vi.setSystemTime(10_000)
    const first = vi.fn()
    const second = vi.fn()
    const hook = renderHook(({ callback }) => useThrottle(callback, 150), {
      initialProps: { callback: first },
    })
    const controls = hook.result.current
    hook.rerender({ callback: second })
    expect(hook.result.current).toBe(controls)
    act(() => hook.result.current.call())
    expect(first).not.toHaveBeenCalled()
    expect(second).toHaveBeenCalledTimes(1)
  })

  it.each([0, -1, Number.NaN, Number.POSITIVE_INFINITY])(
    "refuses the delay %s, naming it",
    (delay) => {
      // React reports the error of a render on the console.
      vi.spyOn(console, "error").mockImplementation(() => {})
      expect(() => renderHook(() => useThrottle(() => {}, delay))).toThrow(
        new RangeError(
          `useThrottle: delay must be a positive number of ms, not ${String(delay)}.`
        )
      )
    }
  )
})
