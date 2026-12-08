/**
 * The upload of several files, one after another (ADR 0015 §6).
 *
 * One at a time, because the server optimises one image at a time (§7) and a
 * name conflict is a question to the editor. A refused file does not stop the
 * others.
 */
import type { UiMessage } from "@/api/error-envelope"
import type { MediaConflict } from "@/bindings/MediaConflict"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"

import { refusalEnvelope, refusalMessage } from "./refusal-message"
import { uploadProblem } from "./upload-rules"

/** The editor's answer to a name conflict: a choice, or leave the file out. */
export type ConflictAnswer = MediaConflict | "skip"

/** Where the upload of one file is. */
export type UploadState =
  | { readonly kind: "waiting" | "sending" | "skipped" }
  /** The folder has the file `name`; the editor is asked. */
  | { readonly kind: "asking"; readonly name: string }
  /** Stored as `name`, which may differ from the file's own. */
  | { readonly kind: "stored"; readonly name: string }
  | { readonly kind: "refused"; readonly message: UiMessage }

/** What {@link uploadFiles} works with. */
export interface UploadRunOptions {
  /** Sends one file, with the editor's choice after a conflict. */
  readonly send: (
    file: File,
    conflict: MediaConflict | undefined
  ) => Promise<MediaEntryResponse>
  /** Waits for the editor's answer to the conflict that was just reported. */
  readonly ask: () => Promise<ConflictAnswer>
  /** Called with each new state of the file at `index`. */
  readonly report: (index: number, state: UploadState) => void
  /** Ends the run: nothing is sent, asked or reported after it fired. */
  readonly signal: AbortSignal
}

/**
 * Uploads one file, asking after a conflict. The name that was free may be
 * taken by the time the file is sent again, so every attempt can ask.
 *
 * @param file - the file.
 * @param options - see {@link UploadRunOptions}; `report` is this file's.
 * @returns how it ended; of no use once the signal fired.
 */
async function uploadFile(
  file: File,
  {
    send,
    ask,
    signal,
    report,
  }: Pick<UploadRunOptions, "send" | "ask" | "signal"> & {
    readonly report: (state: UploadState) => void
  }
): Promise<UploadState> {
  const problem = uploadProblem(file)
  if (problem !== undefined) {
    return { kind: "refused", message: problem }
  }
  let conflict: MediaConflict | undefined
  for (;;) {
    report({ kind: "sending" })
    try {
      const { name } = await send(file, conflict)
      return { kind: "stored", name }
    } catch (error) {
      const envelope = refusalEnvelope(error)
      if (signal.aborted || envelope?.error !== "media.file_exists") {
        return { kind: "refused", message: refusalMessage(error) }
      }
      report({
        kind: "asking",
        name: String(envelope.params.name ?? file.name),
      })
    }
    const answer = await ask()
    if (signal.aborted || answer === "skip") {
      return { kind: "skipped" }
    }
    conflict = answer
  }
}

/**
 * Uploads `files` in order.
 *
 * @param files - what the editor chose or dropped.
 * @param options - see {@link UploadRunOptions}.
 * @returns whether every file was stored; `false` too when the signal fired.
 */
export async function uploadFiles(
  files: readonly File[],
  { send, ask, report, signal }: UploadRunOptions
): Promise<boolean> {
  let all = true
  for (const [index, file] of files.entries()) {
    const end = await uploadFile(file, {
      send,
      ask,
      signal,
      report: (state) => report(index, state),
    })
    if (signal.aborted) {
      return false
    }
    report(index, end)
    all &&= end.kind === "stored"
  }
  return all
}
