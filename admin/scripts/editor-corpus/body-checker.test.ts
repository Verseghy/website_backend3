// @vitest-environment node
/**
 * Tests of the thread's handling with small threads in place of the editor's:
 * its time, its death and what it prints. `program.build.test.ts` runs the
 * real one.
 */
import type { WorkerOptions } from "node:worker_threads"
import { Worker } from "node:worker_threads"

import { afterEach, describe, expect, it, vi } from "vitest"

import {
  BODY_TIME_LIMIT_MS,
  BodyChecker,
  CHECKS,
  EditorStartError,
  READY,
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

/**
 * A thread that prints every body, passes most and misbehaves over those
 * above. It answers with how many bodies it has seen, to tell a new one from
 * the old.
 */
const THREAD = `
  const { parentPort } = require("node:worker_threads")
  let seen = 0
  parentPort.on("message", (body) => {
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
  })
  parentPort.postMessage("${READY}")
`

/**
 * Gates between a test and the threads below: a wait at one lasts until the
 * other side opens it, so what comes first never depends on the machine.
 */
const GATES = {
  /** The test's reader has a line of the thread's stdout. */
  READING: 0,
  /** The test has the verdict. */
  JUDGED: 1,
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

let checker: BodyChecker | null = null

/** Settles when the thread that the checker started last has ended. */
let ended: Promise<unknown> = Promise.resolve()

afterEach(async () => {
  vi.useRealTimers()
  await checker?.close()
})

/** A checker whose thread runs this code. */
function checkerOf(
  code: string,
  timeLimit?: number,
  options: WorkerOptions = {}
): BodyChecker {
  checker = new BodyChecker(() => {
    const worker = new Worker(code, {
      ...WORKER_OPTIONS,
      ...options,
      eval: true,
    })
    ended = new Promise((resolve) => worker.on("exit", resolve))
    return worker
  }, timeLimit)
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
 * @returns the checker; `events`, the starts, errors and ends of its threads
 *   so far; `thrown`, which settles with the first error; and `open`, which
 *   opens a gate.
 */
function checkerOfHeld(code: string) {
  const gates = new Int32Array(new SharedArrayBuffer(4 * 4))
  const open = (gate: number) => {
    Atomics.store(gates, gate, 1)
    Atomics.notify(gates, gate)
  }
  const events: string[] = []
  let tell: () => void
  const thrown = new Promise<void>((resolve) => {
    tell = resolve
  })
  const bodies = new BodyChecker(() => {
    const isHeld = events.length === 0
    const worker = new Worker(isHeld ? HELD + code : THREAD, {
      ...WORKER_OPTIONS,
      workerData: gates,
      eval: true,
    })
    events.push("start")
    worker.on("error", () => {
      events.push("error")
      tell()
    })
    worker.on("exit", () => events.push("exit"))
    if (isHeld) {
      worker.stdout.once("data", () => {
        open(GATES.READING)
        Atomics.wait(gates, GATES.THROWN, 0, GATE_LIMIT_MS)
      })
    }
    return worker
  })
  checker = bodies
  return { bodies, events, thrown, open }
}

describe("BodyChecker", () => {
  it("keeps one thread for all bodies", async () => {
    const bodies = checkerOf(THREAD)
    expect(await bodies.check("a")).toMatchObject({ failed: [], seen: 1 })
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 2 })
  })

  it("ends a body that takes too long and goes on in a new thread", async () => {
    const bodies = checkerOf(THREAD, 1_000)
    expect(await bodies.check(HANGS)).toEqual({
      failed: ["time"],
      exception: null,
    })
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
  })

  it.each([
    [THROWS, "RangeError"],
    [EXITS, "unknown"],
  ])("goes on after a body over which the thread %s", async (body, name) => {
    const bodies = checkerOf(THREAD)
    expect(await bodies.check(body)).toEqual({
      failed: ["error"],
      exception: name,
    })
    expect(bodies.lateDeath()).toBeNull()
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
  })

  it("ends a body that needs too much memory and goes on in a new thread", async () => {
    // The mechanism, with a small limit; that every thread of the program has
    // one is the last expectation's.
    const bodies = checkerOf(THREAD, undefined, {
      resourceLimits: { maxOldGenerationSizeMb: 64 },
    })
    expect(await bodies.check(GROWS)).toEqual({
      failed: ["error"],
      exception: "ERR_WORKER_OUT_OF_MEMORY",
    })
    expect(bodies.lateDeath()).toBeNull()
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
    expect(WORKER_OPTIONS.resourceLimits).toEqual({
      maxOldGenerationSizeMb: WORKER_MEMORY_MB,
    })
  }, 60_000)

  it("tells once that the thread died after its verdict", async () => {
    const bodies = checkerOf(THREAD)
    expect(bodies.lateDeath()).toBeNull()
    expect(await bodies.check(THROWS_LATER)).toMatchObject({ failed: [] })
    await ended
    expect(bodies.lateDeath()).toBe("RangeError")
    expect(bodies.lateDeath()).toBeNull()
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
  })

  it("never gives a body to a thread that died after its verdict", async () => {
    // Without its new thread the body would fail as `time`.
    const bodies = checkerOf(THREAD, 10_000)
    await bodies.check(THROWS_LATER)
    await ended
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
    expect(bodies.lateDeath()).toBeNull()
  })

  it("keeps a verdict that comes after the error of its thread", async () => {
    const { bodies, events } = checkerOfHeld(`
      parentPort.on("message", () => {
        console.log("${MARKER}")
        wait(${GATES.READING})
        parentPort.postMessage(verdict)
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    expect(await bodies.check("a")).toEqual({
      failed: ["bytes"],
      exception: null,
    })
    expect(events).toEqual(["start", "error"])
    expect(bodies.lateDeath()).toBe("RangeError")
  })

  it("gives no body to a thread that has thrown and not ended yet", async () => {
    const { bodies, events, thrown, open } = checkerOfHeld(`
      parentPort.on("message", () => {
        parentPort.postMessage(verdict)
        wait(${GATES.JUDGED})
        throw new RangeError("${MARKER}")
      })
      parentPort.postMessage("${READY}")
    `)
    await bodies.check("a")
    open(GATES.JUDGED)
    await thrown
    expect(events).toEqual(["start", "error"])
    // The death is the body's before, not that of the next one.
    expect(bodies.lateDeath()).toBe("RangeError")
    expect(bodies.lateDeath()).toBeNull()
    expect(await bodies.check("b")).toMatchObject({ failed: [], seen: 1 })
    expect(bodies.lateDeath()).toBeNull()
    // Never two threads at a time: each may take WORKER_MEMORY_MB.
    expect(events).toEqual(["start", "error", "exit", "start"])
  })

  it("does not take a thread for started whose error came before its word", async () => {
    const { bodies, events } = checkerOfHeld(`
      console.log("${MARKER}")
      wait(${GATES.READING})
      parentPort.postMessage("${READY}")
      throw new RangeError("${MARKER}")
    `)
    await expect(bodies.check("a")).rejects.toThrow(
      new EditorStartError("the editor's thread did not start (RangeError)")
    )
    expect(events).toEqual(["start", "error", "exit"])
  })

  it("does not call a body late whose thread threw in time and ended late", async () => {
    vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] })
    const { bodies, events, thrown, open } = checkerOfHeld(`
      parentPort.on("message", () => { throw new RangeError("${MARKER}") })
      parentPort.postMessage("${READY}")
    `)
    const verdict = bodies.check("a")
    await thrown
    expect(events).toEqual(["start", "error"])
    vi.advanceTimersByTime(BODY_TIME_LIMIT_MS)
    open(GATES.END)
    expect(await verdict).toEqual({
      failed: ["error"],
      exception: "RangeError",
    })
    expect(events).toEqual(["start", "error", "exit"])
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
