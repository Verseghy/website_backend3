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
 * **What a body leaves for later.** A thread can also die, or hang, after its
 * verdict, over something that the editor left for later, such as a timer. The
 * verdict stands, and the body fails as `error` or `time` beside it:
 *
 * - The thread says {@link TAKEN} before it begins with a body. A thread that
 *   ends or hangs before that word did so over the body before, and the body
 *   that it did not take is checked in a new thread ({@link BodyChecker.check}).
 * - After the last body the thread is asked to end by itself, so that what is
 *   left still runs ({@link BodyChecker.finish}). When it does not end in time,
 *   the rest is not seen, and {@link Finish.stillRunning} says so.
 *
 * Such an end counts for the body that the thread took last. A rejected promise
 * and a timer without a delay always come before the next body is taken when
 * the body itself left them (`worker.ts`), so they count for that body. A timer
 * with a delay, or one that another timer set, may go off later. It then counts
 * for the body that the thread has by that time, because nothing says whose it
 * is.
 *
 * **The order of a thread's events.** Node.js brings a thread's messages over
 * one port and its `error` over another one, which also carries its stdout and
 * stderr. So the `error` can come before a message that was sent first, for
 * example when this process is slow to take that output. Two things hold in
 * Node.js 24 (`lib/internal/worker.js` and `lib/internal/main/worker_thread.js`
 * of its source): every `error` is followed by `exit`, and `exit` comes after
 * every message, because both ports are emptied first. So an `error` says that
 * the thread is dying, and only `exit` that nothing more comes from it: a
 * {@link TAKEN} that has not come by then was never sent.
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
 * which the editor or its thread broke. Both also stand for what the body left
 * for later: it held the thread for as long, or ended it.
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

/** What came of giving out a body. */
export interface Checked {
  /**
   * What the body before fails beside its own verdict, because of something
   * that it left for later; null when nothing came of that.
   */
  readonly before: Verdict | null
  /** What the checks found about this body. */
  readonly verdict: Verdict
}

/** What came of the thread after the last body. */
export interface Finish {
  /** What the last body fails beside its verdict, as {@link Checked.before}. */
  readonly before: Verdict | null
  /**
   * Whether the thread was still there after {@link FINISH_TIME_LIMIT_MS}, so
   * that it had to be ended from here. What it had left to do is then not
   * known.
   */
  readonly stillRunning: boolean
}

/** The worker's first message: it has loaded the editor. */
export const READY = "ready"

/**
 * The worker's word that it now begins with what it was sent. What ends or
 * holds it before this word is the work of the body before.
 */
export const TAKEN = "taken"

/**
 * Asks the worker to end by itself once nothing is left to do. No body, since
 * those are strings.
 */
export const FINISH = null

/**
 * How long one body may take, in milliseconds. jsdom is slow: a body of one
 * megabyte in thousands of paragraphs takes one to two minutes on a busy
 * machine, and most bodies a few milliseconds. The bound lies well above that,
 * because a body that it stops counts as a failure.
 */
export const BODY_TIME_LIMIT_MS = 600_000

/**
 * How long the thread may go on after the last body, in milliseconds. It ends
 * within some milliseconds when the editor left nothing. The longest delay that
 * the editor's packages give a timer is 5 seconds, so what one of them left
 * goes off well within the bound, also on a slow machine. What keeps a thread
 * for longer most likely has no end, such as an interval, and nobody can wait
 * for that.
 */
export const FINISH_TIME_LIMIT_MS = 30_000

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
  /**
   * The class of what ended it (`class-name.ts`), or null while it lives and
   * when it ended by itself as {@link FINISH} asked. Set as soon as it has
   * thrown, which is before its end.
   */
  death: string | null
  /** Whether it has taken {@link FINISH}, so that its end is no death. */
  mayEnd: boolean
}

/** What came of waiting for a thread. */
type Answer =
  | { readonly kind: "message"; readonly value: unknown }
  | {
      /** It did not answer in time, or it has ended. */
      readonly kind: "late" | "dead"
      /** Whether it had said {@link TAKEN}. */
      readonly taken: boolean
    }

/**
 * Waits for the next message of a thread, or for its end.
 *
 * {@link TAKEN} is no answer. It starts the clock anew, so that a body has its
 * whole time, whatever the one before it still did.
 *
 * An `error` is no answer either: a message may still come after it (see the
 * module's documentation). It only stops the clock, because the thread has
 * broken in time, however long its end then takes.
 *
 * @param worker - the thread.
 * @param limit - how long to wait, in milliseconds.
 */
function answerOf(worker: Worker, limit: number): Promise<Answer> {
  return new Promise((resolve) => {
    let taken = false
    let broken = false
    const settle = (answer: Answer) => {
      clearTimeout(timer)
      worker.off("message", onMessage)
      worker.off("error", onError)
      worker.off("exit", onExit)
      resolve(answer)
    }
    const onMessage = (value: unknown) => {
      if (value !== TAKEN) {
        settle({ kind: "message", value })
        return
      }
      taken = true
      if (!broken) {
        timer.refresh()
      }
    }
    const onError = () => {
      broken = true
      clearTimeout(timer)
    }
    const onExit = () => settle({ kind: "dead", taken })
    const timer = setTimeout(() => settle({ kind: "late", taken }), limit)
    worker.on("message", onMessage)
    worker.on("error", onError)
    worker.on("exit", onExit)
  })
}

/**
 * What a body fails that ended its thread, or held it for too long.
 *
 * @param thread - the thread.
 * @param answer - what came of waiting for it.
 */
function brokenBy(
  thread: Thread,
  answer: Exclude<Answer, { kind: "message" }>
): Verdict {
  return answer.kind === "late"
    ? { failed: ["time"], exception: null }
    : { failed: ["error"], exception: thread.death }
}

/** Checks bodies one after the other; see the module's documentation. */
export class BodyChecker {
  readonly #start: () => Worker
  /**
   * The thread for the next body, null before the first one and after one that
   * broke or held it. So a thread that stands here has judged a body, and one
   * that is dead or dying broke after its verdict.
   */
  #thread: Thread | null = null

  /**
   * @param start - starts the thread of `worker.ts` with
   *   {@link WORKER_OPTIONS}.
   */
  constructor(start: () => Worker) {
    this.#start = start
  }

  /**
   * Checks one body. Wait for the answer before the next call, and call
   * {@link finish} after the last one.
   *
   * @param body - the stored body.
   * @returns its verdict, and what the body before it still broke.
   * @throws {EditorStartError} when a thread does not come up.
   */
  async check(body: string): Promise<Checked> {
    // A new thread holds nothing of an earlier body, so its end is never the
    // work of one, also when it comes before the thread has taken this one.
    const isNew = this.#thread === null
    const { verdict, taken } = await this.#judged(body)
    if (taken || isNew) {
      return { before: null, verdict }
    }
    return { before: verdict, verdict: (await this.#judged(body)).verdict }
  }

  /**
   * Lets the thread end by itself after the last body, so that what this one
   * left for later still runs, and ends it when that takes too long.
   *
   * A thread that is still there after the bound is no failure as long as it
   * takes a body: something like an interval may keep it, which a healthy
   * editor may have. Something that held it for longer than the bound and then
   * let it go looks the same from here, so neither is followed any further. A
   * thread that takes no body hangs, and the last body fails as `time`, as it
   * does in {@link check} when another body comes after it.
   *
   * @returns what the last body still broke, and whether the thread was still
   *   running.
   */
  async finish(): Promise<Finish> {
    const thread = this.#thread
    if (thread === null) {
      return { before: null, stillRunning: false }
    }
    // Its next message is the word that it has taken the request. An end before
    // that is still the last body's work, also one without an error.
    thread.worker.once("message", () => {
      thread.mayEnd = true
    })
    let answer = await this.#send(thread, FINISH, FINISH_TIME_LIMIT_MS)
    if (answer.kind === "late") {
      // The empty body, because the editor has nothing to do for it.
      answer = await this.#send(thread, "", BODY_TIME_LIMIT_MS)
    }
    // Asked before the thread is ended from here, which counts as a death too.
    const endedByItself = answer.kind === "dead" && thread.death === null
    await this.close()
    if (answer.kind === "message") {
      return { before: null, stillRunning: true }
    }
    return {
      before: endedByItself ? null : brokenBy(thread, answer),
      stillRunning: false,
    }
  }

  /** Ends the thread, if there is one, also in the middle of a body. */
  async close(): Promise<void> {
    const thread = this.#thread
    this.#thread = null
    await thread?.worker.terminate()
  }

  /**
   * Sends a thread something and waits for what comes of it. One that has
   * thrown gets nothing any more, although its end is still to come.
   *
   * @param thread - the thread.
   * @param message - a body, or {@link FINISH}.
   * @param limit - how long to wait, in milliseconds.
   */
  async #send(
    thread: Thread,
    message: string | typeof FINISH,
    limit: number
  ): Promise<Answer> {
    if (thread.death !== null) {
      return { kind: "dead", taken: false }
    }
    thread.worker.postMessage(message)
    return answerOf(thread.worker, limit)
  }

  /**
   * Gives the thread a body, a new thread when there is none.
   *
   * @param body - the stored body.
   * @returns the verdict, and whether the thread took the body: when it did
   *   not, the verdict is about what the thread still had to do.
   */
  async #judged(body: string): Promise<{ verdict: Verdict; taken: boolean }> {
    const thread = (this.#thread ??= await this.#started())
    const answer = await this.#send(thread, body, BODY_TIME_LIMIT_MS)
    if (answer.kind === "message") {
      return { verdict: answer.value as Verdict, taken: true }
    }
    // Before a new one starts: two at a time could take twice the memory.
    await this.close()
    return { verdict: brokenBy(thread, answer), taken: answer.taken }
  }

  /** Starts a thread and waits until it has loaded the editor. */
  async #started(): Promise<Thread> {
    const worker = this.#start()
    const thread: Thread = { worker, death: null, mayEnd: false }
    // These two stay, because `answerOf` listens only while it waits. An
    // `error` event without a listener would end this process with the error's
    // text, and a body for a thread that is gone would wait for its whole time.
    // They come before those of `answerOf`, so `death` is set when it answers.
    worker.on("error", (error) => {
      thread.death ??= className(error)
    })
    worker.on("exit", (code) => {
      if (!thread.mayEnd || code !== 0) {
        thread.death ??= "unknown"
      }
    })
    worker.stdout.resume()
    worker.stderr.resume()
    const answer = await answerOf(worker, START_TIME_LIMIT_MS)
    if (
      answer.kind === "message" &&
      answer.value === READY &&
      // It may have thrown before its word came, or died in the same turn.
      thread.death === null
    ) {
      return thread
    }
    const reason = thread.death ?? answer.kind
    await worker.terminate()
    throw new EditorStartError(`the editor's thread did not start (${reason})`)
  }
}
