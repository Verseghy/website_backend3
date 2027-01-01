/**
 * A throttled callback, forked from shadcn-admin-kit's
 * `rich-text-input/minimal-tiptap/hooks/use-throttle.ts` (v2.0.0, MIT; see
 * `LICENSE` here and `LOCAL_CHANGES.md`).
 *
 * The body editor sends its stored HTML to the form at most about every
 * 150 ms (editor.md §4.5): typing calls `onUpdate` on every key, and each
 * value that the form gets renders the input again. The kit's hook calls at
 * once when the delay has passed and otherwise once at its end, so a letter
 * that comes after a longer pause than that is sent before it is painted.
 * This fork adds what a form needs of it: `flush`, which makes the waiting
 * call now, and `cancel`, which drops it (`use-site-editor.ts` says when it
 * does which); and it drops a waiting call when the component unmounts, so no
 * form is changed after the page has gone.
 */
import { useCallback, useEffect, useMemo, useRef } from "react"

/** A throttled function with the controls a form needs. */
export interface Throttled<Args extends unknown[]> {
  /** Calls the callback now, or at the end of the delay. */
  readonly call: (...args: Args) => void
  /**
   * Makes the waiting call now; does nothing when none waits.
   *
   * @returns whether one waited.
   */
  readonly flush: () => boolean
  /** Drops the waiting call. */
  readonly cancel: () => void
}

/**
 * Throttles a callback.
 *
 * @param callback - what to call; the latest one is called, so it need not
 *   be stable.
 * @param delay - the least time between two calls, in ms; a positive number.
 * @param now - the clock, `Date.now` by default; tests pass their own.
 * @returns the throttled function and its controls, stable while `delay`
 *   stays.
 * @throws {RangeError} when `delay` is not a positive finite number.
 */
export function useThrottle<Args extends unknown[]>(
  callback: (...args: Args) => void,
  delay: number,
  now: () => number = Date.now
): Throttled<Args> {
  if (!Number.isFinite(delay) || delay <= 0) {
    throw new RangeError(
      `useThrottle: delay must be a positive number of ms, not ${String(delay)}.`
    )
  }
  const latest = useRef(callback)
  const clock = useRef(now)
  useEffect(() => {
    latest.current = callback
    clock.current = now
  })
  // 0, not the time of the first render as in the kit: the first call of a
  // fresh editor goes out at once.
  const lastRan = useRef(0)
  const timeout = useRef<ReturnType<typeof setTimeout> | null>(null)
  const waiting = useRef<Args | null>(null)

  const run = useCallback((args: Args) => {
    if (timeout.current !== null) {
      clearTimeout(timeout.current)
      timeout.current = null
    }
    waiting.current = null
    lastRan.current = clock.current()
    latest.current(...args)
  }, [])

  const cancel = useCallback(() => {
    if (timeout.current !== null) {
      clearTimeout(timeout.current)
      timeout.current = null
    }
    waiting.current = null
  }, [])

  const flush = useCallback(() => {
    if (waiting.current === null) {
      return false
    }
    run(waiting.current)
    return true
  }, [run])

  const call = useCallback(
    (...args: Args) => {
      const elapsed = clock.current() - lastRan.current
      if (elapsed >= delay && timeout.current === null) {
        run(args)
        return
      }
      waiting.current = args
      if (timeout.current === null) {
        timeout.current = setTimeout(
          () => {
            timeout.current = null
            flush()
          },
          Math.max(0, delay - elapsed)
        )
      }
    },
    [delay, flush, run]
  )

  useEffect(() => cancel, [cancel])

  return useMemo(() => ({ call, flush, cancel }), [call, flush, cancel])
}
