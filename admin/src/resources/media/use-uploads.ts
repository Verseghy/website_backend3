/**
 * The state of the media library's upload dialog: the run of
 * `upload-run.ts`, tied to the data provider and to the folders on screen.
 *
 * A run starts in an event handler, not in an effect, which React's strict
 * mode would run twice. It ends with the screen that started it, and with a
 * sign-out, after which it sends and tells nothing more.
 */
import { useQueryClient } from "@tanstack/react-query"
import { useDataProvider, useNotify } from "ra-core"
import { useEffect, useRef, useState } from "react"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MessageKey } from "@/i18n/keys"

import { MEDIA_RESOURCE, type MediaUpload } from "./media-handlers"
import {
  uploadFiles,
  type ConflictAnswer,
  type UploadState,
} from "./upload-run"

/** What the notification says once every file is stored. */
const DONE = "media.upload.done" satisfies MessageKey

/** One run, as the dialog shows it. */
export interface UploadRun {
  /** The path of the folder that gets the files. */
  readonly folder: string
  /** The files, in the order they are sent. */
  readonly files: readonly File[]
  /** The state of each file. */
  readonly states: readonly UploadState[]
  /** Whether nothing is sent or asked any more. */
  readonly ended: boolean
}

/** What {@link useUploads} returns. */
export interface Uploads {
  /** The run to show, or none. */
  readonly run: UploadRun | undefined
  /** Uploads `files` to `folder`; ignored without files or during a run. */
  readonly start: (folder: string, files: readonly File[]) => void
  /** Answers the conflict that the run asks about. */
  readonly answer: (answer: ConflictAnswer) => void
  /** Ends the run if it is not over, and closes the dialog. */
  readonly close: () => void
}

/**
 * Keeps one upload run.
 *
 * @returns see {@link Uploads}. A run in which every file was stored closes
 *   itself with a notification; any other stays until it is closed.
 */
export function useUploads(): Uploads {
  const dataProvider = useDataProvider()
  const queryClient = useQueryClient()
  const notify = useNotify()
  const [run, setRun] = useState<UploadRun>()
  const running = useRef<AbortController>(undefined)
  const answering = useRef<(answer: ConflictAnswer) => void>(undefined)

  useEffect(() => () => running.current?.abort(), [])

  async function upload(
    folder: string,
    files: readonly File[],
    controller: AbortController
  ) {
    const { signal } = controller
    let isSignedOut = false
    const all = await uploadFiles(files, {
      signal,
      async send(file, conflict) {
        const data: MediaUpload = { file, folder, conflict }
        const stored = await dataProvider.create<MediaEntryResponse>(
          MEDIA_RESOURCE,
          { data, meta: { signal } }
        )
        // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
        const { id }: Partial<MediaEntryResponse> = stored.data
        if (id === undefined) {
          isSignedOut = true
          controller.abort()
        }
        return stored.data
      },
      ask: () =>
        new Promise((resolve) => {
          answering.current = resolve
          // Ends the run's own wait when the screen goes.
          signal.addEventListener("abort", () => resolve("skip"), {
            once: true,
          })
        }),
      report: (index, state) =>
        setRun(
          (shown) =>
            shown && { ...shown, states: shown.states.with(index, state) }
        ),
    })
    if (isSignedOut) {
      return
    }
    // Also after an abort: the files before it are stored.
    void queryClient.invalidateQueries({
      queryKey: [MEDIA_RESOURCE, "getList"],
    })
    if (signal.aborted) {
      return
    }
    running.current = undefined
    if (all) {
      setRun(undefined)
      notify(DONE, {
        type: "success",
        messageArgs: { smart_count: files.length },
      })
    } else {
      setRun((shown) => shown && { ...shown, ended: true })
    }
  }

  return {
    run,
    start(folder, files) {
      if (files.length === 0 || run !== undefined) {
        return
      }
      const controller = new AbortController()
      running.current = controller
      setRun({
        folder,
        files,
        states: files.map(() => ({ kind: "waiting" })),
        ended: false,
      })
      void upload(folder, files, controller)
    },
    answer: (answer) => answering.current?.(answer),
    close() {
      running.current?.abort()
      running.current = undefined
      setRun(undefined)
    },
  }
}
