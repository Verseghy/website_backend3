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
 *   exist, also when the server cannot be reached.
 * - What the editor typed outlives a reading of the record: a failed one
 *   keeps the form, and one that brings a changed record updates only the
 *   inputs nobody typed into. ra-core leaves the form on the first and
 *   resets every input on the second.
 * - The edit page ends with the history panel, „Előzmények”, which ra-core
 *   does not have (ADR 0011 §8; `history/HistoryPanel.tsx`).
 * - The edit page has no „Törlés” button by default. The kit's deletes
 *   without asking.
 *
 * `resource-forms-usage.test.ts` fails on a screen under `src/resources/` that
 * imports the kit's `Create` or `Edit`.
 */
import {
  HttpError,
  useNotify,
  useRedirect,
  useResourceContext,
  type RaRecord,
} from "ra-core"

import { parseErrorEnvelope } from "@/api/error-envelope"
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

/**
 * A notification for a data-provider rejection.
 *
 * @returns a function that shows the rejection's message, filled with the
 *   `params` of the envelope that an `HttpError` of `refusalError` carries.
 */
function useNotifyRejection(): (error: Error) => void {
  const notify = useNotify()
  return (error) => {
    const envelope =
      error instanceof HttpError ? parseErrorEnvelope(error.body) : undefined
    notify(error.message, {
      type: "error",
      // `_` is what shows for a message that is no key of hu.ts: the
      // server's own text for a code this build does not know.
      messageArgs: { ...envelope?.params, _: error.message },
    })
  }
}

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
 *   notification of the refusal, and `actions`, beside the title, to none.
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
  return (
    <Edit
      redirect="list"
      actions={false}
      {...props}
      mutationMode="pessimistic"
      mutationOptions={{ onError, ...mutationOptions }}
      queryOptions={{
        // Replaces ra-core's own, which always leaves the page. onSettled
        // does its work, because only that is also given the record that
        // an earlier reading, or the list, has loaded.
        onError: () => undefined,
        onSettled: (record?: RaRecord, error?: Error | null) => {
          if (error === undefined || error === null) {
            return
          }
          notifyRejection(error)
          if (record === undefined) {
            redirect("list", resource)
          }
        },
      }}
    >
      {children}
      <HistoryPanel />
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
 * @returns the form, wide enough for the toolbar's four buttons in a row.
 */
export function ResourceForm({
  className,
  ...props
}: Omit<SimpleFormProps, "toolbar" | "resetOptions">) {
  return (
    <SimpleForm
      className={cn("max-w-xl", className)}
      {...props}
      resetOptions={KEEP_TYPED_VALUES}
      toolbar={<SaveToolbar />}
    />
  )
}
