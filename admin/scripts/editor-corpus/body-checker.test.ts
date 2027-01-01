// @vitest-environment node
/**
 * Tests of the thread's handling with small threads in place of the editor's:
 * its time, its death and what it prints. `program.build.test.ts` runs the
 * real one.
 */
import type { WorkerOptions } from "node:worker_threads"
import { Worker } from "node:worker_threads"

import { afterEach, describe, expect, it, vi } from "vitest"

import type { Finish, Verdict } from "./body-checker"
import {
  BODY_TIME_LIMIT_MS,
  BodyChecker,
  CHECKS,
  EditorStartError,
  FINISH_TIME_LIMIT_MS,
  READY,
  TAKEN,
  WORKER_MEMORY_MB,
  WORKER_OPTIONS,
} from "./body-checker"

/** Text that stands for a piece of a body. */
const MARKER = "Titkos-Piszkozat-7f3a"

/** Bodies that make the thread below misbehave. */
const HANGS = "hangs"
const THROWS = "throws"
const EXITS = "exits"
const GROWS = "grows"
const THROWS_LATER = "throws later"
const EXITS_LATER = "exits later"
const HANGS_LATER = "hangs later"
const NEVER_STOPS = "never stops"

/**
 * A thread that prints every body, passes most and misbehaves over those
 * above. It answers with how many bodies it has seen, to tell a new one from
 * the old. Like `worker.ts`, it takes what it was sent only after the timers
 * without a delay that the last body left.
 */
const THREAD = `
  const { parentPort } = require("node:worker_threads")
  let seen = 0
  const take = (body) => {
    parentPort.postMessage("${TAKEN}")
    if (body === null) return parentPort.unref()
    seen += 1
    console.log("${MARKER}", body)
    console.error("${MARKER}", body)
    process.emitWarning("${MARKER}")
    if (body === "${HANGS}") for (;;);
    if (body === "${THROWS}") throw new RangeError("${MARKER}")
    if (body === "${EXITS}") process.exit(1)
    if (body === "${GROWS}") for (const all = [];;) all.push(Array(1e5).fill(0.5))
    parentPort.postMessage({ failed: [], exception: null, seen })
    if (body === "${THROWS_LATER}") {
      setTimeout(() => { throw new RangeError("${MARKER}") })
    }
    if (body === "${EXITS_LATER}") setTimeout(() => process.exit(0))
    if (body === "${HANGS_LATER}") setTimeout(() => { for (;;); })
    if (body === "${NEVER_STOPS}") setInterval(() => {}, 1)
  }
  parentPort.on("message", (body) => setTimeout(take, 0, body))
  parentPort.postMessage("${READY}")
`

/** The verdicts on a body that broke the thread or held it for too long. */
const RANGE_ERROR: Verdict = { failed: ["error"], exception: "RangeError" }
const UNKNOWN: Verdict = { failed: ["error"], exception: "unknown" }
const TOO_LONG: Verdict = { failed: ["time"], exception: null }

/** What a body gets that passes in the thread above as its `seen`th one. */
function passes(seen: number, before: Verdict | null = null) {
  return { before, verdict: { failed: [], exception: null, seen } }
}

/**
 * Gates between a test and the threads below: a wait at one lasts until the
 * other side opens it, so what comes first never depends on the machine.
 */
const GATES = {
  /** The test's reader has a line of the thread's stdout. */
  READING: 0,
  /** The thread may go on after its verdict. */
  GO_ON: 1,
  /** The thread has thrown, and Node.js has sent its error. */
  THROWN: 2,
  /** The thread may end. */
  END: 3,
} as const

/** Ends a wait at a gate that never opens; the test then fails by itself. */
const GATE_LIMIT_MS = 30_000

/**
 * The start of a thread that throws and then does not end until the test lets
 * it or ends it. `process.reallyExit` is the last that a thread's own code can
 * reach, after Node.js has sent the error. It is undocumented, so every test
 * with this code also looks at the events that came.
 */
const HELD = `
  const { parentPort, workerData: gates } = require("node:worker_threads")
  const wait = (gate) => Atomics.wait(gates, gate, 0, ${GATE_LIMIT_MS})
  const { reallyExit } = process
  process.reallyExit = (code) => {
    Atomics.store(gates, ${GATES.THROWN}, 1)
    Atomics.notify(gates, ${GATES.THROWN})
    wait(${GATES.END})
    reallyExit.call(process, code)
  }
  const verdict = { failed: ["bytes"], exception: null }
`

/** The verdict of a thread with the code above. */
const BYTES: Verdict = { failed: ["bytes"], exception: null }

/** What came of a thread that ended by itself after the last body. */
const ENDED: Finish = { before: null, stillRunning: false }

let checker: BodyChecker | null = null

/**
 * What happened to the checker's threads so far, in this order: `start`,
 * `send` (a body, or the request to end), `taken`, `error` and `exit`, with
 * the exit code, which is 0 only when a thread ended by itself.
 */
let events: string[] = []

/** Waits until something has happened so many times. No timer: some are fake. */
async function until(event: string, times = 1): Promise<void> {
  while (events.filter((one) => one === event).length < times) {
    await new Promise((resolve) => setImmediate(resolve))
  }
}

/** Stops this process's clock, which every bound of the checker runs on. */
function stopClock(): void {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] })
}

afterEach(async () => {
  vi.useRealTimers()
  await checker?.close()
})

/** Starts a thread with this code and notes in {@link events} what happens. */
function startOf(code: string, options: WorkerOptions = {}): Worker {
  const worker = new Worker(code, {
    ...WORKER_OPTIONS,
    ...options,
    eval: true,
  })
  events.push("start")
  const post = worker.postMessage.bind(worker)
  worker.postMessage = (message: unknown) => {
    post(message)
    events.push("send")
  }
  worker.on("message", (message) => {
    if (message === TAKEN) {
      events.push("taken")
    }
  })
  worker.on("error", () => events.push("error"))
  worker.on("exit", (code) => events.push(`exit ${code}`))
  return worker
}

/** A checker whose threads run {@link THREAD}. */
function checkerOf(code: string, options?: WorkerOptions): BodyChecker {
  events = []
  checker = new BodyChecker(() => startOf(code, options))
  return checker
}

/**
 * A checker whose first thread runs {@link HELD} and this code, and every
 * later one {@link THREAD}.
 *
 * The reader of the first thread's stdout is slow: it holds this process until
 * that thread has thrown. Node.js brings the error over the port of that output
 * and the thread's messages over another one, so the error comes first,
 * whatever the thread sent before it.
 *
 * @returns the checker, and `open`, which opens a gate.
 */
function checkerOfHeld(code: string) {
  const gates = new Int32Array(new SharedArrayBuffer(4 * 4))
  const open = (gate: number) => {
    Atomics.store(gates, gate, 1)
    Atomics.notify(gates, gate)
  }
  events = []
  const bodies = new BodyChecker(() => {
    if (events.length > 0) {
      return startOf(THREAD)
    }
    const worker = startOf(HELD + code, { workerData: gates })
    worker.stdout.once("data", () => {
      open(GATES.READING)
      Atomics.wait(gates, GATES.THROWN, 0, GATE_LIMIT_MS)
    })
    return worker
  })
  checker = bodies
  return { bodies, open }
}

describe("BodyChecker", () => {
  it("keeps one thread for all bodies", async () => {
    const bodies = checkerOf(THREAD)
    expect(await bodies.check("a")).toEqual(passes(1))
    expect(await bodies.check("b")).toEqual(passes(2))
  })

  it("ends a body that takes too long and goes on in a new thread", async () => {
    stopClock()
    const bodies = checkerOf(THREAD)
    const hangs = bodies.check(HANGS)
    await until("taken")
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS)
    expect(await hangs).toEqual({ before: null, verdict: TOO_LONG })
    expect(await bodies.check("b")).toEqual(passes(1))
  })

  it.each([
    [THROWS, RANGE_ERROR],
    [EXITS, UNKNOWN],
  ])(
    "counts a death over a body that the thread has taken for that body: %s",
    async (body, verdict) => {
      const bodies = checkerOf(THREAD)
      expect(await bodies.check(body)).toEqual({ before: null, verdict })
      expect(await bodies.check("a")).toEqual(passes(1))
      // The same in a thread that had a body before.
      expect(await bodies.check(body)).toEqual({ before: null, verdict })
      expect(await bodies.finish()).toEqual(ENDED)
    }
  )

  it("counts a death of a new thread before its first body for that body", async () => {
    const bodies = checkerOf(`
      const { parentPort } = require("node:worker_threads")
      parentPort.on("message", () => { throw new RangeError("${MARKER}") })
      parentPort.postMessage("${READY}")
    `)
    // The first thread of a run, and the one after a thread that broke: neither
    // holds anything of another body, so neither body gets a second thread.
    for (const body of ["a", "b"]) {
      events = []
      expect(await bodies.check(body)).toEqual({
        before: null,
        verdict: RANGE_ERROR,
      })
      expect(events).toEqual(["start", "send", "error", "exit 1"])
    }
  })

  it("ends a body that needs too much memory and goes on in a new thread", async () => {
    // The mechanism, with a small limit; that every thread of the program has
    // one is the last expectation's.
    const bodies = checkerOf(THREAD, {
      resourceLimits: { maxOldGenerationSizeMb: 64 },
    })
    expect(await bodies.check(GROWS)).toEqual({
      before: null,
      verdict: { failed: ["error"], exception: "ERR_WORKER_OUT_OF_MEMORY" },
    })
    expect(await bodies.check("b")).toEqual(passes(1))
    expect(WORKER_OPTIONS.resourceLimits).toEqual({
      maxOldGenerationSizeMb: WORKER_MEMORY_MB,
    })
  }, 60_000)

  it.each([
    [THROWS_LATER, RANGE_ERROR, "exit 1"],
    [EXITS_LATER, UNKNOWN, "exit 0"],
  ])(
    "counts a death after the verdict for that body: %s",
    async (body, broken, exit) => {
      const bodies = checkerOf(THREAD)
      expect(await bodies.check(body)).toEqual(passes(1))
      // Known before the next body goes out, which then gets no dead thread.
      await until(exit)
      expect(await bodies.check(body)).toEqual(passes(1, broken))
      // Two in a row, whenever this one becomes known.
      expect(await bodies.check("b")).toEqual(passes(1, broken))
      expect(await bodies.check("c")).toEqual(passes(2))
      expect(await bodies.finish()).toEqual(ENDED)
    }
  )

  it("counts a death that comes after the next body went out for the one before", async () => {
    const { bodies, open } = checkerOfHeld(`
      parentPort.on("message", () => {
        parentPort.postMessage("${TAKEN}")
        parentPort.postMessage(verdict)
        wait(${GATES.GO_ON})
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    open(GATES.END)
    expect(await bodies.check("a")).toEqual({ before: null, verdict: BYTES })
    const next = bodies.check("b")
    expect(events).toEqual(["start", "send", "taken", "send"])
    open(GATES.GO_ON)
    expect(await next).toEqual(passes(1, RANGE_ERROR))
    // Never two threads at a time: each may take WORKER_MEMORY_MB.
    expect(events.slice(4)).toEqual([
      ...["error", "exit 1"],
      ...["start", "send", "taken"],
    ])
    expect(await bodies.finish()).toEqual(ENDED)
  })

  it("counts a hang after the verdict for that body and checks the next one", async () => {
    stopClock()
    const bodies = checkerOf(THREAD)
    expect(await bodies.check(HANGS_LATER)).toEqual(passes(1))
    const next = bodies.check("b")
    await until("send", 2)
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS)
    expect(await next).toEqual(passes(1, TOO_LONG))
  })

  it("gives a body its whole time from when the thread takes it", async () => {
    stopClock()
    const { bodies, open } = checkerOfHeld(`
      parentPort.on("message", () => {
        parentPort.postMessage("${TAKEN}")
        parentPort.postMessage(verdict)
        // Still at work for the body before when the next one is sent.
        wait(${GATES.GO_ON})
        parentPort.removeAllListeners("message")
        parentPort.on("message", () => {
          parentPort.postMessage("${TAKEN}")
          wait(${GATES.END})
          parentPort.postMessage(verdict)
        })
      })
      parentPort.postMessage("${READY}")
    `)
    await bodies.check("a")
    const next = bodies.check("b")
    await until("send", 2)
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS - 1)
    open(GATES.GO_ON)
    await until("taken", 2)
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS - 1)
    open(GATES.END)
    expect(await next).toEqual({ before: null, verdict: BYTES })
  })

  it("keeps a verdict that comes after the error of its thread", async () => {
    const { bodies } = checkerOfHeld(`
      parentPort.on("message", () => {
        console.log("${MARKER}")
        wait(${GATES.READING})
        parentPort.postMessage("${TAKEN}")
        parentPort.postMessage(verdict)
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    expect(await bodies.check("a")).toEqual({ before: null, verdict: BYTES })
    expect(events).toEqual(["start", "send", "error", "taken"])
    expect(await bodies.finish()).toEqual({
      before: RANGE_ERROR,
      stillRunning: false,
    })
  })

  it("gives no body to a thread that has thrown and not ended yet", async () => {
    const { bodies, open } = checkerOfHeld(`
      parentPort.on("message", () => {
        parentPort.postMessage("${TAKEN}")
        parentPort.postMessage(verdict)
        wait(${GATES.GO_ON})
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    await bodies.check("a")
    open(GATES.GO_ON)
    await until("error")
    expect(await bodies.check("b")).toEqual(passes(1, RANGE_ERROR))
    expect(events).toEqual([
      ...["start", "send", "taken", "error", "exit 1"],
      ...["start", "send", "taken"],
    ])
  })

  it("does not take a thread for started whose error came before its word", async () => {
    const { bodies } = checkerOfHeld(`
      console.log("${MARKER}")
      wait(${GATES.READING})
      parentPort.postMessage("${READY}")
      throw new RangeError("${MARKER}")
    `)
    await expect(bodies.check("a")).rejects.toThrow(
      new EditorStartError("the editor's thread did not start (RangeError)")
    )
    expect(events).toEqual(["start", "error", "exit 1"])
  })

  it("does not call a body late whose thread threw in time and ended late", async () => {
    stopClock()
    const { bodies, open } = checkerOfHeld(`
      parentPort.on("message", () => {
        console.log("${MARKER}")
        wait(${GATES.READING})
        parentPort.postMessage("${TAKEN}")
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    const checked = bodies.check("a")
    await until("taken")
    // The word came after the error, and must not start the clock again.
    expect(events).toEqual(["start", "send", "error", "taken"])
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS)
    open(GATES.END)
    expect(await checked).toEqual({ before: null, verdict: RANGE_ERROR })
    expect(events.slice(4)).toEqual(["exit 1"])
  })

  describe("after the last body", () => {
    it("lets the thread end by itself", async () => {
      const bodies = checkerOf(THREAD)
      expect(await bodies.finish()).toEqual(ENDED)
      expect(events).toEqual([])
      await bodies.check("a")
      expect(await bodies.finish()).toEqual(ENDED)
      expect(events.slice(3)).toEqual(["send", "taken", "exit 0"])
    })

    it("counts a death that is still to come for that body", async () => {
      const { bodies, open } = checkerOfHeld(`
        parentPort.on("message", (body) => {
          parentPort.postMessage("${TAKEN}")
          if (body === null) return parentPort.unref()
          parentPort.postMessage(verdict)
          setTimeout(() => {
            wait(${GATES.GO_ON})
            throw new RangeError("${MARKER}")
          }, 50)
        })
        parentPort.postMessage("${READY}")
      `)
      open(GATES.END)
      expect(await bodies.check("a")).toEqual({ before: null, verdict: BYTES })
      const finish = bodies.finish()
      expect(events).toEqual(["start", "send", "taken", "send"])
      open(GATES.GO_ON)
      expect(await finish).toEqual({ before: RANGE_ERROR, stillRunning: false })
    })

    it.each([
      [THROWS_LATER, RANGE_ERROR, "exit 1"],
      [EXITS_LATER, UNKNOWN, "exit 0"],
    ])(
      "counts a death for that body, known already or not: %s",
      async (body, before, exit) => {
        for (const isKnown of [true, false]) {
          const bodies = checkerOf(THREAD)
          await bodies.check(body)
          if (isKnown) {
            await until(exit)
          }
          expect(await bodies.finish()).toEqual({ before, stillRunning: false })
          // It never began to finish, so its end is not the one asked for.
          expect(events.filter((event) => event === "taken")).toHaveLength(1)
        }
      }
    )

    it("counts an end with a code for that body, also once it may end", async () => {
      const bodies = checkerOf(`
        const { parentPort } = require("node:worker_threads")
        parentPort.on("message", (body) => {
          parentPort.postMessage("${TAKEN}")
          if (body === null) return setTimeout(() => process.exit(3))
          parentPort.postMessage({ failed: [], exception: null, seen: 1 })
        })
        parentPort.postMessage("${READY}")
      `)
      expect(await bodies.check("a")).toEqual(passes(1))
      expect(await bodies.finish()).toEqual({
        before: UNKNOWN,
        stillRunning: false,
      })
      expect(events.slice(3)).toEqual(["send", "taken", "exit 3"])
    })

    it("ends a thread that something harmless keeps, and says so", async () => {
      stopClock()
      const bodies = checkerOf(THREAD)
      await bodies.check(NEVER_STOPS)
      const finish = bodies.finish()
      await until("taken", 2)
      vi.advanceTimersByTime(FINISH_TIME_LIMIT_MS)
      expect(await finish).toEqual({ before: null, stillRunning: true })
      expect(events.at(-1)).toBe("exit 1")
    })

    it("does not call that body late when the thread was only held for long", async () => {
      stopClock()
      const { bodies, open } = checkerOfHeld(`
        parentPort.on("message", (body) => {
          parentPort.postMessage("${TAKEN}")
          if (body === null) return parentPort.unref()
          parentPort.postMessage(verdict)
          wait(${GATES.GO_ON})
        })
        parentPort.postMessage("${READY}")
      `)
      await bodies.check("a")
      const finish = bodies.finish()
      vi.advanceTimersByTime(FINISH_TIME_LIMIT_MS)
      await until("send", 3)
      vi.advanceTimersByTime(BODY_TIME_LIMIT_MS - 1)
      open(GATES.GO_ON)
      expect(await finish).toEqual({ before: null, stillRunning: true })
    })

    it("counts a hang for that body", async () => {
      stopClock()
      const bodies = checkerOf(THREAD)
      await bodies.check(HANGS_LATER)
      const finish = bodies.finish()
      vi.advanceTimersByTime(FINISH_TIME_LIMIT_MS)
      await until("send", 3)
      vi.advanceTimersByTime(BODY_TIME_LIMIT_MS)
      expect(await finish).toEqual({ before: TOO_LONG, stillRunning: false })
    })
  })

  it("prints nothing of what the thread prints", async () => {
    const written: string[] = []
    const keep = (text: string | Uint8Array) => {
      written.push(String(text))
      return true
    }
    vi.spyOn(process.stdout, "write").mockImplementation(keep)
    vi.spyOn(process.stderr, "write").mockImplementation(keep)
    const bodies = checkerOf(THREAD)
    for (const body of ["a", THROWS, "b"]) {
      await bodies.check(body)
    }
    await bodies.close()
    expect(written.join("")).not.toContain(MARKER)
  })

  it("says that the editor did not start, without the reason's text", async () => {
    const error: unknown = await checkerOf(`throw new TypeError("${MARKER}")`)
      .check("a")
      .catch((thrown: unknown) => thrown)
    expect(error).toBeInstanceOf(EditorStartError)
    expect((error as Error).message).toBe(
      "the editor's thread did not start (TypeError)"
    )
  })

  it("reports the checks of a body before those of its thread", () => {
    expect(CHECKS).toEqual([
      "bytes",
      "stable",
      "style_facts",
      "inventory",
      "time",
      "error",
    ])
  })
})
