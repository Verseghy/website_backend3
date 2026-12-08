/**
 * The create and edit pages of every backend3 resource and the form on
 * them: the kit's `Create`, `Edit` and `SimpleForm` with backend3's
 * defaults (parity SHR-06).
 *
 * Why they exist, as `ResourceList` does for the lists: ra-core's defaults
 * do not fit the admin API.
 *
 * - Both pages save in ra-core's `pessimistic` mode, which a screen cannot
 *   change. The default for an edit, `undoable`, leaves the form and reports
 *   success before the request is even sent, so a refused field (`422`,
 *   `409`) could not be shown at its input, the typed values would be gone,
 *   and after a sign-out the request could go out under the next user's
 *   session (`admin/CLAUDE.md`, "One sign-out").
 * - A plain save leads to the list from both pages. ra-core's create would
 *   lead to the edit page, which „Mentés és szerkesztés” of the
 *   `SaveToolbar` does.
 * - A refusal that no input shows is a notification with the envelope's
 *   `params` filled in (ADR 0021 §4). ra-core's own leaves the placeholders.
 * - A record that cannot be read shows why, in the server's Hungarian
 *   message, and leads to the list. ra-core says that the element does not
 *   exist, also when the server cannot be reached. A copy from the list of
 *   the trash counts as no record: ra-core caches the rows of every list for
 *   the edit pages, so the Back button can open the form of a deleted record.
 * - What the editor typed outlives a reading of the record: a failed one
 *   keeps the form, and one that brings a changed record updates only the
 *   inputs nobody typed into. ra-core leaves the form on the first and
 *   resets every input on the second.
 * - The edit page ends with the history panel, „Előzmények”, which ra-core
 *   does not have (ADR 0011 §8; `history/HistoryPanel.tsx`). Its
 *   „Visszaállítás erre a változatra” loads a revision into the page's form,
 *   which says so above its inputs (`history/LoadedRevision.tsx`).
 * - The edit page's „Törlés” asks first, and its notice offers the way back
 *   (`trash/TrashButtons.tsx`). The kit's deletes without asking. It shows
 *   only to an account whose access map offers `delete` on the resource.
 *
 * `resource-forms-usage.test.ts` fails on a screen under `src/resources/` that
 * imports the kit's `Create` or `Edit`.
 */
import { HttpError, useRedirect, useResourceContext } from "ra-core"
import { useRef } from "react"

import {
  Create,
  Edit,
  SimpleForm,
  type CreateProps,
  type EditProps,
  type SimpleFormProps,
} from "@/components/admin"
import { cn } from "@/lib/utils"

import { SaveToolbar } from "./SaveToolbar"
import { HistoryPanel } from "./history/HistoryPanel"
import {
  LoadedRevisionNotice,
  RevisionLoaderContext,
  type RevisionLoader,
} from "./history/LoadedRevision"
import { useNotifyRejection } from "./notify-rejection"
import { MoveToTrashButton } from "./trash/TrashButtons"
import type { TrashableRecord } from "./trash/TrashDataTable"

/**
 * The `onError` of the pages' saves.
 *
 * @returns a function that notifies about a refused save, unless the form
 *   shows it at an input: ra-core then notifies that the form is invalid.
 */
function useSaveRejected(): (error: Error) => void {
  const notifyRejection = useNotifyRejection()
  return (error) => {
    if (!(error instanceof HttpError) || error.body?.errors === undefined) {
      notifyRejection(error)
    }
  }
}

/**
 * The create page of a resource.
 *
 * @param props - the kit `Create`'s props, without `mutationMode`, which the
 *   page sets itself; `redirect` defaults to the list, and
 *   `mutationOptions.onError` to the notification of the refusal.
 * @returns the page.
 */
export function ResourceCreate({
  mutationOptions,
  ...props
}: Omit<CreateProps, "mutationMode">) {
  const onError = useSaveRejected()
  return (
    <Create
      redirect="list"
      {...props}
      mutationMode="pessimistic"
      mutationOptions={{ onError, ...mutationOptions }}
    />
  )
}

/**
 * The edit page of a resource.
 *
 * @param props - the kit `Edit`'s props, without those that the page sets
 *   itself (`mutationMode`, `queryOptions`) or that would undo what it does
 *   with a record that cannot be read (`error`, `redirectOnError`).
 *   `redirect` defaults to the list, `mutationOptions.onError` to the
 *   notification of the refusal, and `actions`, beside the title, to „Törlés”,
 *   which leads to the list.
 * @returns the page: the `children`, then the history panel.
 */
export function ResourceEdit({
  mutationOptions,
  children,
  ...props
}: Omit<
  EditProps,
  "mutationMode" | "queryOptions" | "error" | "redirectOnError"
>) {
  const resource = useResourceContext(props)
  const redirect = useRedirect()
  const notifyRejection = useNotifyRejection()
  const onError = useSaveRejected()
  const revisionLoader = useRef<RevisionLoader>(null)
  return (
    <Edit
      redirect="list"
      actions={<MoveToTrashButton leadsToList />}
      {...props}
      mutationMode="pessimistic"
      mutationOptions={{ onError, ...mutationOptions }}
      queryOptions={{
        // Replaces ra-core's own, which always leaves the page. onSettled
        // does its work, because only that is also given the record that
        // an earlier reading, or the list, has loaded.
        onError: () => undefined,
        onSettled: (record?: TrashableRecord, error?: Error | null) => {
          if (error === undefined || error === null) {
            return
          }
          notifyRejection(error)
          if (record === undefined || record.deleted !== undefined) {
            redirect("list", resource)
          }
        },
      }}
    >
      <RevisionLoaderContext value={revisionLoader}>
        {children}
        <HistoryPanel />
      </RevisionLoaderContext>
    </Edit>
  )
}

/**
 * Keeps the inputs that the editor changed when ra-core resets the form to
 * a newly read record. One object for every render: ra-core resets the form
 * whenever it gets another one.
 */
const KEEP_TYPED_VALUES = { keepDirtyValues: true }

/**
 * The form of a resource's create and edit pages, with the `SaveToolbar`.
 *
 * @param props - the kit `SimpleForm`'s props, without `toolbar` and
 *   `resetOptions`.
 * @returns the form, wide enough for the toolbar's four buttons in a row; on
 *   an edit page it starts with the notice of a loaded revision.
 */
export function ResourceForm({
  className,
  children,
  ...props
}: Omit<SimpleFormProps, "toolbar" | "resetOptions">) {
  return (
    <SimpleForm
      className={cn("max-w-xl", className)}
      {...props}
      resetOptions={KEEP_TYPED_VALUES}
      toolbar={<SaveToolbar />}
    >
      <LoadedRevisionNotice />
      {children}
    </SimpleForm>
  )
}
