/**
 * What react-query has to tell the components, held back, for the tests of the
 * moment between an answer and the screen that shows it.
 *
 * react-query tells its components in a timer: a change of its cache, such as
 * `setQueryData`, reaches the page a moment later than what React itself was
 * told in the same event. In a test that moment is over before anything can
 * be pressed in it.
 */
import { defaultScheduler, notifyManager } from "@tanstack/react-query"
import { act } from "@testing-library/react"
import { onTestFinished } from "vitest"

/**
 * Holds back what react-query has to tell from now on. The test's end puts
 * react-query's own timer back.
 *
 * @returns what tells the components everything so far, in its order, and
 *   lets what comes later through.
 */
export function holdBackQueryNews(): () => void {
  const untold: (() => void)[] = []
  notifyManager.setScheduler((tell) => {
    untold.push(tell)
  })
  const letThrough = () => {
    notifyManager.setScheduler(defaultScheduler)
  }
  onTestFinished(letThrough)
  return () => {
    letThrough()
    act(() => {
      for (const tell of untold) {
        tell()
      }
    })
  }
}
