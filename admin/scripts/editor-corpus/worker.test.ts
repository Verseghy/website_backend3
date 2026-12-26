// @vitest-environment node
/**
 * Tests of the editor's thread, in this thread, with a stand-in for the port
 * and one for `J`: what it answers when the editor breaks over a body. The
 * environment is Node.js's, so that `dom.ts` has to bring the DOM itself.
 */
import { EventEmitter } from "node:events"

import { beforeAll, describe, expect, it, vi } from "vitest"

import { READY } from "./body-checker"

/** Text that stands for a piece of a body. */
const MARKER = "Titkos-Piszkozat-7f3a"

const { answers, editors, port } = vi.hoisted(() => ({
  /** What the thread sent. */
  answers: [] as unknown[],
  /** How many editors it made. */
  editors: { made: 0 },
  /** The thread's port, which the mock below fills in. */
  port: { current: null as EventEmitter | null },
}))

vi.mock("node:worker_threads", () => {
  const parentPort = Object.assign(new EventEmitter(), {
    postMessage: (value: unknown) => answers.push(value),
  })
  port.current = parentPort
  return { parentPort, Worker: class {}, default: { parentPort } }
})

vi.mock("@/rich-text/headless-editor", () => ({
  headlessEditor: (page: Document) => {
    editors.made += 1
    return {
      J: (html: string) => {
        if (html.includes("breaks")) {
          const error = new RangeError(html)
          error.name = html
          throw error
        }
        // A parse in the page that the editor was given.
        const element = page.createElement("div")
        element.innerHTML = html
        return element.innerHTML
      },
    }
  },
}))

/**
 * Sends one body and returns the answer, which must come in a later turn, when
 * a rejected promise of the body would have ended the thread.
 */
async function send(body: string): Promise<unknown> {
  const before = answers.length
  port.current?.emit("message", body)
  await Promise.resolve()
  expect(answers).toHaveLength(before)
  await new Promise((resolve) => setImmediate(resolve))
  expect(answers).toHaveLength(before + 1)
  return answers.at(-1)
}

beforeAll(async () => {
  await import("./worker")
})

describe("worker", () => {
  it("says that it is ready, then judges the bodies", async () => {
    expect(answers).toEqual([READY])
    expect(await send("<p>a</p>")).toEqual({ failed: [], exception: null })
    expect(await send("<p>a")).toEqual({ failed: ["bytes"], exception: null })
    expect(editors.made).toBe(1)
  })

  it("answers with the class of an exception alone, and takes a new editor", async () => {
    const answer = await send(`<p>${MARKER} breaks</p>`)
    expect(answer).toEqual({ failed: ["error"], exception: "RangeError" })
    expect(editors.made).toBe(2)
    expect(await send("<p>b</p>")).toEqual({ failed: [], exception: null })
  })
})
