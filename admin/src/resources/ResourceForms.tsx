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
 * - A save leads nowhere once the editor has left the page: they may be
 *   typing somewhere else, and an upload can take a while. ra-core's plain
 *   save would still call them to the list.
 * - A refusal that no input shows is a notification with the envelope's
 *   `params` filled in (ADR 0021 §4). ra-core's own leaves the placeholders.
 *   So is one of a value that the editor corrected before the refusal came, in
 *   a form that stays on its page (`refused-values.ts`). ra-core shows it at
 *   the input, over the corrected value.
 * - A form whose save leads away is saved once, and takes no input from the
 *   press of the save button until the next page is there or the save is
 *   refused (`SaveOnce.tsx`; research: DECISIONS R89 (D406)): React may take
 *   seconds to show that page on a busy computer. ra-core's form works on
 *   meanwhile, would save the record a second time, and what is typed into it
 *   goes away with it. An editor who goes back before that page is there finds
 *   a new form, which on an edit page shows the record as stored. A save that
 *   stays on the edit page („Mentés és szerkesztés”) closes nothing.
 * - Another record has an edit page of its own, also when the router keeps
 *   the page, as for a step in the browser's history from one record's
 *   address to another's. So the answer to a save of the first record finds
 *   that the editor has left it. ra-core's one page would lead away from the
 *   second record's form.
 * - Both pages send a save also when the browser says that it is offline, so
 *   that it fails at once and the form opens again. react-query would hold
 *   the request back until the network returns, with the form closed, and
 *   send it then, whoever is signed in.
 * - A new record whose images could not be uploaded exists, without them
 *   (`SavedWithoutImageError`). The create page says so, with the names of the
 *   files that a gallery misses, and leads to the edit page, where they can be
 *   chosen again. Its form stays closed, as after any other save.
 * - „Mentés és új” on the create page mounts its form again, as a form
 *   opened anew, which asks the server again what it fills in (`new-form.tsx`):
 *   ra-core's page would only reset the saved form to the values it was
 *   opened with.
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
 *   which says so above its inputs (`history/LoadedRevision.tsx`). A form may
 *   keep some fields as they are (`keepOnRevert`; ADR 0063). The page keeps
 *   the editor's answer to the panel's question before a revision with a
 *   refused rich-text body is loaded, which the body editor reads
 *   (`ConfirmedRefusalProvider`; research: DECISIONS R70 (D327)).
 * - A save of the edit page states the version of the record that the form's
 *   values are based on, and one that the server refuses because the record
 *   was saved again meanwhile keeps what was typed and offers to load the
 *   newer version or to save over it (`stale-save/StaleSaveScope.tsx`,
 *   ADR 0064). ra-core has no such check.
 * - The edit page's „Törlés” asks first, and its notice offers the way back
 *   (`trash/TrashButtons.tsx`). The kit's deletes without asking. It shows
 *   only to an account whose access map offers `delete` on the resource.
 *
 * `resource-forms-usage.test.ts` fails on a screen under `src/resources/` that
 * imports the kit's `Create` or `Edit`.
 */
import {
  HttpError,
  useIsMounted,
  useNotify,
  useParams,
  useRedirect,
  useResourceContext,
  useTranslate,
  type OnSuccess,
  type RaRecord,
  type RedirectionSideEffect,
} from "ra-core"
import { startTransition, useCallback, useRef, useState } from "react"

import {
  Create,
  Edit,
  SimpleForm,
  type CreateProps,
  type EditProps,
  type SimpleFormProps,
} from "@/components/admin"
import { SavedWithoutImageError } from "@/data-provider/write-handlers"
import type { MessageKey } from "@/i18n/keys"
import { cn } from "@/lib/utils"

import { ClosableFields, SaveOnce } from "./SaveOnce"
import { SaveToolbar } from "./SaveToolbar"
import { HistoryPanel, KeepHistoryOpen } from "./history/HistoryPanel"
import {
  ConfirmedRefusalProvider,
  LoadedRevisionNotice,
  RevisionLoaderContext,
  type KeptField,
  type RevisionLoader,
} from "./history/LoadedRevision"
import { NewFormProvider } from "./new-form"
import { rejectionValues, useNotifyRejection } from "./notify-rejection"
import { OwnLabelsContext, type OwnLabels } from "./refused-values"
import { StaleSaveNotice, StaleSaveScope } from "./stale-save/StaleSaveScope"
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
 * The `onSuccess` of the pages' plain saves, in place of ra-core's, which
 * also redirects an editor who has left the page.
 *
 * @param notice - the `hu.ts` key of the notice, which shows either way.
 * @param to - where the save leads: the page's `redirect`.
 * @param resource - the page's resource.
 * @returns a function of the record as the server stored it.
 */
function useSaved(
  notice: MessageKey,
  to: RedirectionSideEffect,
  resource: string | undefined
): (saved: Partial<RaRecord>) => void {
  const notify = useNotify()
  const redirect = useRedirect()
  const isMounted = useIsMounted()
  return (saved) => {
    // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
    if (saved.id === undefined) {
      return
    }
    notify(notice, { type: "info", messageArgs: { smart_count: 1 } })
    if (isMounted.current) {
      redirect(to, resource, saved.id, saved)
    }
  }
}

/** The forms that a page opens, one after another. */
interface OpenedForms {
  /** The number of the form on the screen, for its `key`. */
  readonly opened: number
  /**
   * Mounts a new form in the place of the one on the screen. It is that
   * form's number and one, however often a save asks for the next form.
   */
  readonly openNewForm: () => void
  /**
   * Has a new form ready behind the next page, for an editor who goes back
   * before that page is there (`SaveOnce.tsx`).
   *
   * Call it right after what leads to the next page, before anything is
   * awaited: React shows the transitions that start in one event together. So
   * the new form comes with whatever the router shows in the end. That is the
   * next page, which takes this page and the new form away unseen, or this
   * page again. Until then the saved form stays, closed.
   */
  readonly onStored: () => void
}

/**
 * Counts the forms that a page opens: a new number mounts the form again.
 *
 * @returns see {@link OpenedForms}.
 */
function useOpenedForms(): OpenedForms {
  const [opened, setOpened] = useState(0)
  const openNewForm = useCallback(() => {
    setOpened(opened + 1)
  }, [opened])
  return {
    opened,
    openNewForm,
    onStored: () => {
      startTransition(openNewForm)
    },
  }
}

/**
 * What both pages tell react-query about their saves: send them also when the
 * browser says that it is offline (see the module documentation).
 */
const SAVES = { networkMode: "always" } as const

/**
 * What ra-core makes of a create that ended in a sign-out, whose answer it
 * gives as `{ data: {} }`: an error with this message for developers.
 */
const CREATED_NOTHING = "Invalid dataProvider response for create: missing id"

/** The notice of a new record whose one image could not be uploaded. */
const SAVED_WITHOUT_IMAGE: MessageKey = "app.form.image.saved_without"

/** The notice of a new record whose gallery misses files. */
const SAVED_WITHOUT_FILES: MessageKey = "app.form.gallery.saved_without"

/** The most files that the notice names: a gallery can have a hundred. */
const NAMED_FILES = 10

/**
 * The create page of a resource.
 *
 * @param props - the kit `Create`'s props, without `mutationMode`, which the
 *   page sets itself; `redirect` defaults to the list,
 *   `mutationOptions.onSuccess` to the notice and that redirect, and
 *   `mutationOptions.onError` to the notification of the refusal, or, for a
 *   {@link SavedWithoutImageError}, to the way on to the edit page.
 * @returns the page. Its form saves one record (`SaveOnce.tsx`). A new form
 *   takes its place after „Mentés és új” (`new-form.tsx`), and also when the
 *   page is still there once the save has led on.
 */
export function ResourceCreate({
  redirect: to = "list",
  mutationOptions,
  children,
  ...props
}: Omit<CreateProps, "mutationMode">) {
  const resource = useResourceContext(props)
  const redirect = useRedirect()
  const notify = useNotify()
  const translate = useTranslate()
  const isMounted = useIsMounted()
  const onSuccess = useSaved("ra.notification.created", to, resource)
  const saveRejected = useSaveRejected()
  const { opened, openNewForm, onStored } = useOpenedForms()

  const onRejected = (error: Error) => {
    if (error.message === CREATED_NOTHING) {
      return
    }
    if (!(error instanceof SavedWithoutImageError)) {
      saveRejected(error)
      return
    }
    const { cause, id, missing } = error
    const names = missing.slice(0, NAMED_FILES)
    if (missing.length > NAMED_FILES) {
      names.push("…")
    }
    notify(missing.length === 0 ? SAVED_WITHOUT_IMAGE : SAVED_WITHOUT_FILES, {
      type: "warning",
      messageArgs: {
        names: names.join(", "),
        reason: translate(cause.message, rejectionValues(cause)),
      },
      // It is too long for the usual four seconds.
      autoHideDuration: 15_000,
    })
    if (isMounted.current) {
      redirect("edit", resource, id)
    }
  }
  // What a save does when its button says nothing.
  const pageOnSuccess: OnSuccess = mutationOptions?.onSuccess ?? onSuccess
  const pageOnError = mutationOptions?.onError ?? onRejected

  return (
    <Create
      {...props}
      redirect={to}
      mutationMode="pessimistic"
      mutationOptions={{
        ...SAVES,
        ...mutationOptions,
        onSuccess: (...args: Parameters<OnSuccess>) => {
          pageOnSuccess(...args)
          onStored()
        },
        onError: pageOnError,
      }}
    >
      <NewFormProvider openNewForm={openNewForm}>
        <SaveOnce key={opened} onStored={onStored} onRejected={pageOnError}>
          {children}
        </SaveOnce>
      </NewFormProvider>
    </Create>
  )
}

/** The props of {@link ResourceEdit}. */
export type ResourceEditProps = Omit<
  EditProps,
  "mutationMode" | "queryOptions" | "error" | "redirectOnError"
>

/**
 * The edit page of a resource.
 *
 * @param props - the kit `Edit`'s props, without those that the page sets
 *   itself (`mutationMode`, `queryOptions`) or that would undo what it does
 *   with a record that cannot be read (`error`, `redirectOnError`).
 *   `redirect` defaults to the list, `mutationOptions.onSuccess` to the
 *   notice and that redirect, `mutationOptions.onError` to the notification
 *   of the refusal, and `actions`, beside the title, to „Törlés”, which leads
 *   to the list.
 * @returns the page: the `children` in the stale-save scope, then the history
 *   panel. Each record has a page of its own. Its form lets one save that
 *   leads away through (`SaveOnce.tsx`), and a new form of the stored record
 *   takes its place when the page is still there once that save has led on.
 */
export function ResourceEdit(props: ResourceEditProps) {
  // The record that ra-core's page shows: the `id`, or the address's.
  const { id } = useParams()
  return (
    <KeepHistoryOpen>
      <RecordEdit key={props.id ?? id} {...props} />
    </KeepHistoryOpen>
  )
}

/**
 * The edit page of one record.
 *
 * @param props - see {@link ResourceEdit}.
 * @returns the page.
 */
function RecordEdit({
  redirect: to = "list",
  mutationOptions,
  children,
  ...props
}: ResourceEditProps) {
  const resource = useResourceContext(props)
  const redirect = useRedirect()
  const notifyRejection = useNotifyRejection()
  const onSuccess = useSaved("ra.notification.updated", to, resource)
  const onError = useSaveRejected()
  const { opened, onStored } = useOpenedForms()
  const revisionLoader = useRef<RevisionLoader>(null)
  // What a save does when its button says nothing, as ra-core would choose.
  const pageOnSuccess: OnSuccess = mutationOptions?.onSuccess ?? onSuccess
  const pageOnError = mutationOptions?.onError ?? onError
  // Filled by the stale-save scope: a stored save forgets its refusals.
  const onStoredRef = useRef<() => void>(undefined)
  return (
    <Edit
      actions={<MoveToTrashButton leadsToList />}
      {...props}
      redirect={to}
      mutationMode="pessimistic"
      mutationOptions={{
        ...SAVES,
        onError,
        ...mutationOptions,
        onSuccess: (...args: Parameters<OnSuccess>) => {
          onStoredRef.current?.()
          pageOnSuccess(...args)
          onStored()
        },
      }}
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
        {/* Outside the stale-save scope, which keeps the refusal for a newer
            version to itself and sends „Mentés így is” from there: this way
            the form opens for the one and closes for the other. The panel
            is inside, because it loads a revision into the form. */}
        <SaveOnce key={opened} onStored={onStored} onRejected={pageOnError}>
          <ConfirmedRefusalProvider>
            <StaleSaveScope onStoredRef={onStoredRef} onRejected={pageOnError}>
              {children}
            </StaleSaveScope>
            <HistoryPanel />
          </ConfirmedRefusalProvider>
        </SaveOnce>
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

/** The labels of a form that names none: every input has its field's. */
const NO_OWN_LABELS: OwnLabels = {}

/** The props of {@link ResourceForm}. */
export interface ResourceFormProps extends Omit<
  SimpleFormProps,
  "toolbar" | "resetOptions"
> {
  /**
   * The fields that „Visszaállítás erre a változatra” leaves as the form
   * holds them, none by default: those that say who sees the record, not what
   * it holds, such as a post's `published` and `featured` (ADR 0063), a
   * page's `published` (ADR 0073) and a partner banner's `visible`
   * (ADR 0092). Each with the `label` of its input, if it has one of its own.
   */
  readonly keepOnRevert?: readonly KeptField[]
  /**
   * Whether the form is the one record of a resource without a list, which
   * its list page edits in place (the site settings): its toolbar then has
   * „Mentés” alone (`SaveToolbar`'s `inPlace`). Off by default.
   */
  readonly inPlace?: boolean
  /**
   * The labels of the inputs that have one of their own and that the server
   * can refuse, none by default: a refusal that comes after its input was
   * changed names it (`refused-values.ts`).
   */
  readonly ownLabels?: OwnLabels
}

/**
 * The form of a resource's create and edit pages, with the `SaveToolbar`.
 *
 * @param props - the kit `SimpleForm`'s props, without `toolbar` and
 *   `resetOptions`, and `keepOnRevert`, `inPlace` and `ownLabels`.
 * @returns the form, whose inputs take nothing once a save that leads away was
 *   pressed (`SaveOnce.tsx`), wide enough for the toolbar's four buttons in a
 *   row, and up to 992 px (62 rem) while a `wide` tab of `FormTabs` is open:
 *   the body editor's 960 px surface with a little ground on both sides, which
 *   is what a 1280 px window leaves beside the open sidebar (editor.md §4.5).
 *   On an edit page it starts with the notice of a save refused for a newer
 *   version and the notice of a loaded revision.
 */
export function ResourceForm({
  className,
  children,
  keepOnRevert,
  inPlace = false,
  ownLabels = NO_OWN_LABELS,
  ...props
}: ResourceFormProps) {
  return (
    <OwnLabelsContext value={ownLabels}>
      <SimpleForm
        className={cn("max-w-xl has-data-wide-tab:max-w-248", className)}
        {...props}
        resetOptions={KEEP_TYPED_VALUES}
        toolbar={<SaveToolbar inPlace={inPlace} />}
      >
        <StaleSaveNotice />
        <ClosableFields>
          {/* Among the inputs: its button takes the loaded values back. */}
          <LoadedRevisionNotice keeps={keepOnRevert} />
          {children}
        </ClosableFields>
      </SimpleForm>
    </OwnLabelsContext>
  )
}
