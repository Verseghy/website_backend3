/**
 * The thread that holds the editor: it gets one body at a time and answers
 * with the checks that the body fails. It is a thread of its own because one
 * that runs a body for too long can be ended from outside only
 * (`body-checker.ts`).
 *
 * What the editor or the DOM throws stays here: its text can quote the body,
 * so only the name of its class goes out.
 */
import { parentPort } from "node:worker_threads"

import "./dom"
import type { HeadlessEditor } from "@/rich-text/headless-editor"
import { headlessEditor } from "@/rich-text/headless-editor"

import type { Verdict } from "./body-checker"
import { READY } from "./body-checker"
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

port.on("message", (body: string) => {
  const verdict = verdictOn(body)
  // In the next turn: a promise that the editor left rejected ends the thread
  // before that, so it fails this body and not the one that comes after it.
  setImmediate(() => port.postMessage(verdict))
})
port.postMessage(READY)
