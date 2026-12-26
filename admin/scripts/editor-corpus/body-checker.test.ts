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

let checker: BodyChecker | null = null

/** Settles when the thread that the checker started last has ended. */
let ended: Promise<unknown> = Promise.resolve()

afterEach(() => checker?.close())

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
