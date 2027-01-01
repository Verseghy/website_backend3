/**
 * The thread that holds the editor: it gets one body at a time and answers
 * with the checks that the body fails. It is a thread of its own because one
 * that runs a body for too long can be ended from outside only
 * (`body-checker.ts`).
 *
 * It says {@link TAKEN} before it begins with a body, which tells whose work
 * ended or held it: a death before that word is the body's before.
 *
 * What the editor or the DOM throws stays here: its text can quote the body,
 * so only the name of its class goes out.
 */
import { parentPort } from "node:worker_threads"

import "./dom"
import type { HeadlessEditor } from "@/rich-text/headless-editor"
import { headlessEditor } from "@/rich-text/headless-editor"

import type { Verdict } from "./body-checker"
import { FINISH, READY, TAKEN } from "./body-checker"
import { failedChecks } from "./checks"
import { className } from "./class-name"

if (parentPort === null) {
  throw new Error("editor-corpus: worker.ts runs in a worker thread only")
}
const port = parentPort

/** The editor, which keeps the last body until the next one, as `J(J(x))` needs. */
let editor: HeadlessEditor = headlessEditor(document)

/**
 * Checks one body.
 *
 * @param body - the stored body.
 */
function verdictOn(body: string): Verdict {
  try {
    return { failed: failedChecks(body, editor.J, document), exception: null }
  } catch (error) {
    // The next body must not meet what this one left behind.
    editor = headlessEditor(document)
    return { failed: ["error"], exception: className(error) }
  }
}

/**
 * Takes a body and answers with its verdict, or ends the thread.
 *
 * @param message - the stored body, or {@link FINISH}.
 */
function take(message: string | typeof FINISH): void {
  port.postMessage(TAKEN)
  if (message === FINISH) {
    // Only what the editor left keeps the thread now. The port stays open, so
    // that a thread which does not end can still be asked whether it hangs.
    port.unref()
    return
  }
  const verdict = verdictOn(message)
  // In the next turn: a promise that the editor left rejected ends the thread
  // before that, so it fails this body in the place of its verdict.
  setImmediate(() => port.postMessage(verdict))
}

port.on("message", (message: string | typeof FINISH) => {
  // Not at once: Node.js runs timers of one length in the order in which they
  // were set, so one without a delay that the last body set goes off first.
  // TipTap sets such a timer at every load, to look for deleted content.
  setTimeout(() => take(message))
})
port.postMessage(READY)
