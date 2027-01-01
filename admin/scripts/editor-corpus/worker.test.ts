// @vitest-environment node
/**
 * Tests of the editor's thread, in this thread, with a stand-in for the port
 * and one for `J`: what it answers and when, also when the editor breaks over a
 * body. The environment is Node.js's, so that `dom.ts` has to bring the DOM
 * itself.
 */
import { EventEmitter } from "node:events"

import { beforeAll, describe, expect, it, vi } from "vitest"

import { FINISH, READY, TAKEN } from "./body-checker"

/** Text that stands for a piece of a body. */
const MARKER = "Titkos-Piszkozat-7f3a"

/** What stands among the answers for each load of a body by the editor. */
const LOADS = "the editor loads a body"
/** What stands there when a timer without a delay goes off that it left. */
const LEFT = "what the editor left"

const { answers, editors, port } = vi.hoisted(() => ({
  /** What the thread sent, and what the editor did, in order. */
  answers: [] as unknown[],
  /** How many editors it made. */
  editors: { made: 0 },
  port: {
    /** The thread's port, which the mock below fills in. */
    current: null as EventEmitter | null,
    /** What the program does with the next verdict. */
    onVerdict: null as (() => void) | null,
  },
}))

vi.mock("node:worker_threads", () => {
  const parentPort = Object.assign(new EventEmitter(), {
    postMessage: (value: unknown) => {
      answers.push(value)
      if (typeof value === "object") {
        const { onVerdict } = port
        port.onVerdict = null
        onVerdict?.()
      }
    },
    unref: () => answers.push("unref"),
  })
  port.current = parentPort
  return { parentPort, Worker: class {}, default: { parentPort } }
})

vi.mock("@/rich-text/headless-editor", () => ({
  headlessEditor: (page: Document) => {
    editors.made += 1
    return {
      J: (html: string) => {
        answers.push(LOADS)
        if (html.includes("later")) {
          setTimeout(() => answers.push(LEFT))
        }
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

/** Waits until the thread has answered so often, looking once in each turn. */
async function untilAnswers(count: number): Promise<void> {
  while (answers.length < count) {
    await new Promise((resolve) => setImmediate(resolve))
  }
}

/**
 * Sends one body and returns the verdict. It must come in a later turn than
 * the editor's work, when a rejected promise of the body would have ended the
 * thread, and the thread must have said before that work that it begins.
 */
async function send(body: string): Promise<unknown> {
  answers.length = 0
  port.current?.emit("message", body)
  expect(answers).toEqual([])
  await untilAnswers(1)
  await Promise.resolve()
  const loads = answers.slice(1)
  expect(answers[0]).toBe(TAKEN)
  expect(loads.length).toBeGreaterThan(0)
  expect(loads.every((answer) => answer === LOADS)).toBe(true)
  await untilAnswers(1 + loads.length + 1)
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

  it.each([
    ["a body", "<p>b</p>"],
    ["the request to end", FINISH],
  ])(
    "takes %s only after the timers without a delay that the last body left",
    async (_, next) => {
      answers.length = 0
      port.current?.emit("message", "<p>later</p>")
      // At once with the verdict, when those timers cannot have gone off yet.
      port.onVerdict = () => port.current?.emit("message", next)
      await untilAnswers(next === FINISH ? 8 : 10)
      expect(answers.slice(0, 7)).toEqual([
        ...[TAKEN, LOADS, LOADS, { failed: [], exception: null }],
        ...[LEFT, LEFT, TAKEN],
      ])
    }
  )

  it("lets go of its port when it is asked to end, and judges nothing", async () => {
    answers.length = 0
    port.current?.emit("message", FINISH)
    await untilAnswers(2)
    // The turn in which a verdict would come.
    await new Promise((resolve) => setImmediate(resolve))
    expect(answers).toEqual([TAKEN, "unref"])
    // One that is kept by something else still takes a body.
    expect(await send("<p>a</p>")).toEqual({ failed: [], exception: null })
  })
})
