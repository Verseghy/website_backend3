/**
 * Set-up of the unit tests under jsdom, beside `setup.ts`: a test ends only
 * once React has done everything that it had put off.
 *
 * Why it exists: outside `act`, React does its work in tasks of its scheduler,
 * which Node.js runs between other things (`setImmediate`): a page that comes
 * in a transition, and the effects of every update. A test ends without
 * waiting for them, and Vitest takes jsdom's `window` away as soon as the last
 * test of a file is over. On a busy machine tasks that were still waiting then
 * threw "ReferenceError: window is not defined", and the run failed although
 * every test had passed. `setup.test.tsx`, which updates its page every 4 ms
 * for five seconds, left the most behind.
 *
 * So the tasks run out while the window is still there. The wait guesses no
 * time: it is a task of the same queue, of the priority that comes after all
 * others.
 *
 * `vitest.config.ts` lists this file before `setup.ts`, because Vitest runs
 * the hooks that end a test in the reverse order: this one comes after the
 * `cleanup` there, when no page is left that could add another task. A real
 * browser (`vitest.browser.config.ts`) keeps its window and needs none of it.
 */
import {
  unstable_IdlePriority as IdlePriority,
  unstable_scheduleCallback as scheduleCallback,
} from "scheduler"
import { afterEach } from "vitest"

// Files that run in the `node` environment render nothing.
if (typeof window !== "undefined") {
  afterEach(
    () =>
      new Promise<void>((resolve) => {
        scheduleCallback(IdlePriority, () => {
          resolve()
        })
      })
  )
}
