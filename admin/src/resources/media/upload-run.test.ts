// @vitest-environment node
import { describe, expect, it, vi } from "vitest"

import { refusalError } from "@/api/error-envelope"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"

import {
  uploadFiles,
  type ConflictAnswer,
  type UploadRunOptions,
  type UploadState,
} from "./upload-run"

/** An invented file called `name`. */
const file = (name: string) => new File(["invented"], name)

/** The stored entry called `name`; the run reads nothing else of it. */
const stored = (name: string) => ({ name }) as MediaEntryResponse

/** A refusal as the data provider rejects with it. */
const refusal = (status: number, error: string, params: object = {}) =>
  refusalError(status, { error, description: "d", field: "file", params })

/** Runs `files` with `send` and the editor's `answers`, and keeps each report. */
async function run(
  files: File[],
  send: UploadRunOptions["send"],
  answers: ConflictAnswer[] = [],
  controller = new AbortController()
) {
  const reports: [number, UploadState][] = []
  const all = await uploadFiles(files, {
    send,
    ask: async () => answers.shift() ?? "skip",
    report: (index, state) => reports.push([index, state]),
    signal: controller.signal,
  })
  return { all, reports }
}

describe("uploadFiles", () => {
  it("sends one file after another", async () => {
    let sending = 0
    const { all, reports } = await run(
      [file("a.pdf"), file("b.pdf")],
      async ({ name }) => {
        sending += 1
        expect(sending).toBe(1)
        await Promise.resolve()
        sending -= 1
        return stored(name)
      }
    )
    expect(all).toBe(true)
    expect(reports).toEqual([
      [0, { kind: "sending" }],
      [0, { kind: "stored", name: "a.pdf" }],
      [1, { kind: "sending" }],
      [1, { kind: "stored", name: "b.pdf" }],
    ])
  })

  it("sends a file again with the editor's choice, as often as it is asked", async () => {
    const exists = refusal(409, "media.file_exists", { name: "A.pdf" })
    const send = vi
      .fn<UploadRunOptions["send"]>()
      .mockRejectedValueOnce(exists)
      .mockRejectedValueOnce(exists)
      .mockResolvedValueOnce(stored("a (1).pdf"))
    const { all, reports } = await run([file("a.pdf")], send, [
      "replace",
      "keep_both",
    ])
    expect(all).toBe(true)
    expect(send.mock.calls.map(([, conflict]) => conflict)).toEqual([
      undefined,
      "replace",
      "keep_both",
    ])
    expect(reports.at(1)).toEqual([0, { kind: "asking", name: "A.pdf" }])
    expect(reports.at(-1)).toEqual([0, { kind: "stored", name: "a (1).pdf" }])
  })

  it("goes on after a refused, a failed and a skipped file", async () => {
    const send = vi
      .fn<UploadRunOptions["send"]>()
      .mockRejectedValueOnce(refusal(507, "insufficient_storage"))
      .mockRejectedValueOnce(new Error("no network"))
      .mockRejectedValueOnce(refusal(409, "media.file_exists"))
      .mockResolvedValueOnce(stored("e.pdf"))
    const files = ["a.svg", "b.pdf", "c.pdf", "d.pdf", "e.pdf"].map(file)
    const { all, reports } = await run(files, send, ["skip"])
    expect(all).toBe(false)
    // Not a.svg.
    expect(send).toHaveBeenCalledTimes(4)
    const key = (name: string) => ({
      kind: "refused",
      message: { kind: "key", key: name, values: {} },
    })
    expect(Object.fromEntries(reports)).toEqual({
      0: key("errors.media.type_not_allowed"),
      1: key("errors.insufficient_storage"),
      2: key("ra.notification.http_error"),
      3: { kind: "skipped" },
      4: { kind: "stored", name: "e.pdf" },
    })
  })

  it.each([
    ["the broken request", new Error("aborted")],
    ["a conflict that still arrived", refusal(409, "media.file_exists")],
  ])(
    "sends, asks and reports nothing after its signal: %s",
    async (_case, error) => {
      const controller = new AbortController()
      const send = vi.fn<UploadRunOptions["send"]>(async () => {
        controller.abort()
        throw error
      })
      const answers: ConflictAnswer[] = ["replace"]
      const { all, reports } = await run(
        [file("a.pdf"), file("b.pdf")],
        send,
        answers,
        controller
      )
      expect(all).toBe(false)
      expect(send).toHaveBeenCalledTimes(1)
      expect(answers).toEqual(["replace"])
      expect(reports).toEqual([[0, { kind: "sending" }]])
    }
  )

  it.each<ConflictAnswer>(["skip", "replace"])(
    "does not send a file again when the signal fired during the question: %s",
    async (answer) => {
      const controller = new AbortController()
      const send = vi
        .fn<UploadRunOptions["send"]>()
        .mockRejectedValue(refusal(409, "media.file_exists"))
      const report = vi.fn<UploadRunOptions["report"]>()
      const all = await uploadFiles([file("a.pdf"), file("b.pdf")], {
        send,
        ask: async () => {
          controller.abort()
          return answer
        },
        report,
        signal: controller.signal,
      })
      expect(all).toBe(false)
      expect(send).toHaveBeenCalledTimes(1)
      expect(report).toHaveBeenLastCalledWith(0, {
        kind: "asking",
        name: "a.pdf",
      })
    }
  )
})
