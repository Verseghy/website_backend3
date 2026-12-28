/**
 * The dialog of a running upload (ADR 0015 §6): every file with its state,
 * and the question of a name conflict, „Csere” or „Mindkettő megtartása”.
 *
 * It is modal, so nothing on the page starts a second upload or leaves the
 * screen, which would end this one. While it runs, only „Megszakítás” closes
 * it: a stray click or Escape must not.
 */
import { Fragment } from "react"

import { Button } from "@/components/ui/button"
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog"
import { useT, type MessageKey } from "@/i18n/keys"

import type { UploadState } from "./upload-run"
import type { Uploads } from "./use-uploads"

/** The text of each state but `stored` and `refused`, which have values. */
const STATE_KEYS = {
  waiting: "media.upload.state.waiting",
  sending: "media.upload.state.sending",
  asking: "media.upload.state.asking",
  skipped: "media.upload.state.skipped",
} satisfies Partial<Record<UploadState["kind"], MessageKey>>

/**
 * The state of one file in words.
 *
 * @param props - the file's name and state.
 * @returns the text; a refusal is red.
 */
function FileState({
  name,
  state,
}: {
  readonly name: string
  readonly state: UploadState
}) {
  const t = useT()
  if (state.kind === "refused") {
    const { message } = state
    return (
      <span className="text-destructive">
        {message.kind === "key" ? t(message.key, message.values) : message.text}
      </span>
    )
  }
  return (
    <span className="text-muted-foreground">
      {state.kind !== "stored"
        ? t(STATE_KEYS[state.kind])
        : state.name === name
          ? t("media.upload.state.stored")
          : t("media.upload.state.stored_as", { name: state.name })}
    </span>
  )
}

/**
 * The dialog, open while there is a run.
 *
 * @param props - what `useUploads` returned.
 * @returns the dialog.
 */
export function UploadDialog({ run, answer, close }: Omit<Uploads, "start">) {
  const t = useT()
  const asked = run?.states.findIndex(({ kind }) => kind === "asking") ?? -1
  const asking = run?.states[asked]
  const done = run?.states.filter(
    ({ kind }) => !["waiting", "sending", "asking"].includes(kind)
  )
  return (
    <Dialog
      open={run !== undefined}
      onOpenChange={() => {
        if (run?.ended === true) {
          close()
        }
      }}
    >
      {run === undefined ? null : (
        <DialogContent showCloseButton={false} className="sm:max-w-lg">
          <DialogHeader>
            <DialogTitle>{t("media.upload.title")}</DialogTitle>
            <DialogDescription className="break-all">
              {t("media.upload.description", { path: run.folder })}
            </DialogDescription>
          </DialogHeader>
          <p role="status">
            {t("media.upload.progress", {
              done: done?.length ?? 0,
              total: run.files.length,
            })}
          </p>
          <ul className="grid max-h-64 gap-2 overflow-y-auto in-data-scrolls:max-h-none">
            {run.files.map((file, index) => (
              // Two chosen files may share a name; the order never changes.
              <li key={index} className="grid wrap-anywhere">
                <span>{file.name}</span>
                <FileState name={file.name} state={run.states[index]} />
              </li>
            ))}
          </ul>
          {asking?.kind !== "asking" ? null : (
            <div role="alert" className="grid gap-2 wrap-anywhere">
              <p className="font-medium">
                {t("media.upload.exists", { name: asking.name })}
              </p>
              <p>{t("media.upload.exists_hint")}</p>
            </div>
          )}
          <DialogFooter>
            {/* Always there and apart from the answers: the second click of a
                double click on one of them must not land on it. */}
            <Button
              type="button"
              variant="outline"
              className="sm:mr-auto"
              onClick={close}
            >
              {t(run.ended ? "ra.action.close" : "media.upload.cancel")}
            </Button>
            {asking === undefined ? null : (
              // New buttons for each file, so that the focus is always on the
              // choice that loses nothing.
              <Fragment key={asked}>
                <Button
                  type="button"
                  variant="ghost"
                  onClick={() => answer("skip")}
                >
                  {t("media.upload.skip")}
                </Button>
                <Button
                  type="button"
                  variant="destructive"
                  onClick={() => answer("replace")}
                >
                  {t("media.upload.replace")}
                </Button>
                <Button
                  type="button"
                  autoFocus
                  onClick={() => answer("keep_both")}
                >
                  {t("media.upload.keep_both")}
                </Button>
              </Fragment>
            )}
          </DialogFooter>
        </DialogContent>
      )}
    </Dialog>
  )
}
