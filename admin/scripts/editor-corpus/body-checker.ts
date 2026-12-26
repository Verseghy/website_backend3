/**
 * Runs the checks of one body after the other in a worker thread, each with a
 * bound on its time.
 *
 * The editor is synchronous code, so nothing in its own thread can stop it. A
 * thread that does not answer in time is ended and the next body gets a new
 * one, so that one body cannot hang the run. A thread that dies, for example
 * because a body needs more memory than {@link WORKER_MEMORY_MB}, fails its
 * body in the same way and not the run.
 *
 * A thread can also die after its verdict, over something that the editor
 * left for later, such as a timer. The next body then gets a new thread too,
 * and {@link BodyChecker.lateDeath} tells of it, so that the run counts it for
 * the body before and never passes over it.
 *
 * The thread's stdout and stderr are read and dropped: TipTap warns about a
 * body that it cannot parse with the body itself, and so may Node.js.
 */
import type { WorkerOptions } from "node:worker_threads"
import { Worker } from "node:worker_threads"

import type { BodyCheck } from "./checks"
import { BODY_CHECKS } from "./checks"
import { className } from "./class-name"

/**
 * Everything that a body can fail, in report order: {@link BODY_CHECKS}, then
 * `time`, a body that was not done within the bound, and `error`, one over
 * which the editor or its thread broke.
 */
export const CHECKS = [...BODY_CHECKS, "time", "error"] as const

/** One of {@link CHECKS}. */
export type Check = BodyCheck | "time" | "error"

/** What the checks found about one body. */
export interface Verdict {
  /** The checks that it fails; empty for a body that passes. */
  readonly failed: readonly Check[]
  /** For `error`, the class of the exception (`class-name.ts`). */
  readonly exception: string | null
}

/** The worker's first message: it has loaded the editor. */
export const READY = "ready"

/**
 * How long one body may take, in milliseconds. jsdom is slow: a body of one
 * megabyte in thousands of paragraphs takes one to two minutes on a busy
 * machine, and most bodies a few milliseconds. The bound lies well above that,
 * because a body that it stops counts as a failure.
 */
export const BODY_TIME_LIMIT_MS = 600_000

/** How long a new thread may take to load the editor, in milliseconds. */
const START_TIME_LIMIT_MS = 120_000

/** The most memory that a thread's objects may take, in MiB. */
export const WORKER_MEMORY_MB = 2048

/** How every checking thread is started. */
export const WORKER_OPTIONS: WorkerOptions = {
  // Not written to this process's own, but read and dropped below.
  stdout: true,
  stderr: true,
  resourceLimits: { maxOldGenerationSizeMb: WORKER_MEMORY_MB },
}

/** The editor's thread could not be started, so no body can be judged. */
export class EditorStartError extends Error {}

/** A thread that has loaded the editor. */
interface Thread {
  readonly worker: Worker
  /** The class of what ended it (`class-name.ts`), or null while it lives. */
  death: string | null
}

/** What came of waiting for a thread. */
type Answer =
  | { readonly kind: "message"; readonly value: unknown }
  | { readonly kind: "late" }
  | { readonly kind: "dead"; readonly exception: string }

/**
 * Waits for the next message of a thread.
 *
 * @param worker - the thread.
 * @param limit - how long to wait, in milliseconds.
 */
function answerOf(worker: Worker, limit: number): Promise<Answer> {
  return new Promise((resolve) => {
    const settle = (answer: Answer) => {
      clearTimeout(timer)
      worker.off("message", onMessage)
      worker.off("error", onError)
      worker.off("exit", onExit)
      resolve(answer)
    }
    const onMessage = (value: unknown) => settle({ kind: "message", value })
    const onError = (error: unknown) =>
      settle({ kind: "dead", exception: className(error) })
    const onExit = () => settle({ kind: "dead", exception: "unknown" })
    const timer = setTimeout(() => settle({ kind: "late" }), limit)
    worker.on("message", onMessage)
    worker.on("error", onError)
    worker.on("exit", onExit)
  })
}

/** Checks bodies one after the other; see the module's documentation. */
export class BodyChecker {
  readonly #start: () => Worker
  readonly #timeLimit: number
  /**
   * The thread for the next body. One that a body ended is not kept here, so
   * a dead one died after it had answered.
   */
  #thread: Thread | null = null

  /**
   * @param start - starts the thread of `worker.ts` with
   *   {@link WORKER_OPTIONS}.
   * @param timeLimit - the bound on one body, in milliseconds;
   *   {@link BODY_TIME_LIMIT_MS} but in a test.
   */
  constructor(start: () => Worker, timeLimit: number = BODY_TIME_LIMIT_MS) {
    this.#start = start
    this.#timeLimit = timeLimit
  }

  /**
   * Checks one body. Wait for its verdict before the next call, and ask
   * {@link lateDeath} first: this call replaces a dead thread without a word.
   *
   * What an earlier body left for later and what goes off while this one is
   * checked counts for this one: the thread's end does not say whose it was.
   *
   * @param body - the stored body.
   * @throws {EditorStartError} when a thread does not come up.
   */
  async check(body: string): Promise<Verdict> {
    this.lateDeath()
    const { worker } = (this.#thread ??= await this.#started())
    worker.postMessage(body)
    const answer = await answerOf(worker, this.#timeLimit)
    if (answer.kind === "message") {
      return answer.value as Verdict
    }
    await this.close()
    return answer.kind === "late"
      ? { failed: ["time"], exception: null }
      : { failed: ["error"], exception: answer.exception }
  }

  /**
   * Tells, once, that the thread died after its last verdict.
   *
   * @returns the class of the exception that ended it, `unknown` when there
   *   was none; null when it lives or there is no thread.
   */
  lateDeath(): string | null {
    const death = this.#thread?.death ?? null
    if (death !== null) {
      this.#thread = null
    }
    return death
  }

  /** Ends the thread, if there is one, also in the middle of a body. */
  async close(): Promise<void> {
    const thread = this.#thread
    this.#thread = null
    await thread?.worker.terminate()
  }

  /** Starts a thread and waits until it has loaded the editor. */
  async #started(): Promise<Thread> {
    const worker = this.#start()
    const thread: Thread = { worker, death: null }
    // These two stay, because `answerOf` listens only while it waits. An
    // `error` event without a listener would end this process with the error's
    // text, and a body for a thread that is gone would wait for its whole time.
    let exception = "unknown"
    worker.on("error", (error) => {
      exception = className(error)
    })
    worker.on("exit", () => {
      thread.death = exception
    })
    worker.stdout.resume()
    worker.stderr.resume()
    const answer = await answerOf(worker, START_TIME_LIMIT_MS)
    if (
      answer.kind === "message" &&
      answer.value === READY &&
      // It may have died in the turn in which it said so.
      thread.death === null
    ) {
      return thread
    }
    const reason =
      answer.kind === "dead" ? answer.exception : (thread.death ?? answer.kind)
    await worker.terminate()
    throw new EditorStartError(`the editor's thread did not start (${reason})`)
  }
}
