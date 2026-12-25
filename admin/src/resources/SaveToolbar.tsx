/**
 * The toolbar of every resource form (parity SHR-06): „Mentés és vissza”,
 * „Mentés és szerkesztés”, „Mentés és új”, and „Mégse”.
 *
 * - „Mentés és vissza” is the form's submit button, so Enter in an input
 *   does the same; it leads to the list, the `redirect` of `ResourceCreate`
 *   and `ResourceEdit`.
 * - „Mentés és szerkesztés” opens the saved record's edit page, or stays on
 *   it, with the values as the server stored them (trimmed, for example).
 *   On an edit page, an input that the editor changed while the save was under
 *   way keeps the change, unsaved: it is the one button of the row whose form
 *   does not close (below). A refusal of what such an input held at the press
 *   comes as a notification then, not at the input (`refused-values.ts`).
 *   An open history panel shows the new revision. The number of a revision
 *   loaded into the form is a form value too, so the next save is an edit.
 * - „Mentés és új” opens an empty create form: on an edit page it leads to
 *   the create page, and on a create page that page mounts its form again
 *   (`new-form.tsx`), so that the new form asks the server again for what it
 *   fills in, such as the post form's today, which may be another day by
 *   then (ADR 0018 §1.3).
 * - „Mégse” leads to the list. The kit's own goes one step back in the
 *   browser's history, which after a „Mentés és szerkesztés” is the create
 *   form, and in a newly opened tab is nothing.
 *
 * A form that its list page edits in place, the one record of a resource
 * that has no list (the site settings), has „Mentés” alone (`inPlace`): it
 * stays on the page and shows the record as stored, as „Mentés és
 * szerkesztés” does on an edit page. A list to go back to, a new record and
 * „Mégse” have no place there. Its button is no submit button, as that one's
 * is not: ra-core ignores the `mutationOptions` of a submit button, so Enter
 * in an input saves nothing there.
 *
 * A save the server refuses leads nowhere: the form keeps what was typed
 * (`src/data-provider/write-handlers.ts`). A create whose image alone is
 * refused has saved the record: every button then leads to its edit page
 * (`ResourceForms.tsx`).
 *
 * A form whose save leads to another page or to a new form is saved once: from
 * the press of the button until that page is there, or until the server refuses
 * the save, the buttons stay closed and the inputs take nothing
 * (`SaveOnce.tsx`; research: DECISIONS R89 (D406)). Without that, a press
 * between the answer and the next page would save the record again, and what
 * is typed meanwhile would go away with the form. That is every button of a
 * create form, and „Mentés és vissza”, Enter and „Mentés és új” on an edit
 * page. Which save it is, each button says itself (`staysOnPage`), because it
 * chooses where the editor goes on. An editor who goes back before the next
 * page is there finds a new form.
 *
 * The save buttons sit behind the access gates of ADR 0007 §7: on an edit
 * page behind `edit` on the record, on a create page behind `create`, and
 * the two that lead to another page also behind that page's action.
 */
import { Loader2 } from "lucide-react"
import {
  SaveContextProvider,
  useNotify,
  useRecordContext,
  useRedirect,
  useResourceContext,
  useResourceDefinition,
  useSaveContext,
  type RaRecord,
  type SaveContextValue,
} from "ra-core"
import type { ReactNode } from "react"
import { useFormContext } from "react-hook-form"

import { RecordAccessGate, ResourceAccessGate } from "@/auth/access-buttons"
import { CancelButton, FormToolbar, SaveButton } from "@/components/admin"
import type { MessageKey } from "@/i18n/keys"

import { useRefreshHistory } from "./history/history-queries"
import { useOpenNewForm } from "./new-form"
import { useRefusalsAtInputs } from "./refused-values"
import { useIsFormClosed } from "./SaveOnce"
import type { SaveCallbacks } from "./save-callbacks"
import { showSavedValues } from "./saved-values"

/**
 * What a save button shows while its form is closed (`SaveOnce.tsx`): the
 * sign that the kit's button shows during a save, which goes on after it.
 */
const AT_WORK = <Loader2 className="mr-2 h-4 w-4 animate-spin" />

/** Props of the internal {@link SaveAndGoOnButton}. */
interface SaveAndGoOnButtonProps {
  /** The button's `hu.ts` key. */
  readonly label: MessageKey
  /**
   * Where the editor goes on once the server stored the record; `sent` are
   * the form's values that were saved.
   */
  readonly onSaved: (
    saved: RaRecord,
    sent: Readonly<Record<string, unknown>>
  ) => void
  /**
   * Whether `onSaved` leaves the editor in this form, which then keeps what is
   * typed during the save. By default it leads away, and the form closes at
   * the press.
   */
  readonly staysOnPage?: boolean
  /** Whether it is the form's main button; an outlined one by default. */
  readonly primary?: boolean
}

/**
 * A save button with its own way on, which replaces the page's redirect to
 * the list; the notice is the one ra-core shows for the plain save.
 *
 * @param props - see {@link SaveAndGoOnButtonProps}.
 * @returns the button.
 */
function SaveAndGoOnButton({
  label,
  onSaved,
  staysOnPage = false,
  primary = false,
}: SaveAndGoOnButtonProps) {
  const notify = useNotify()
  const isEdit = useIsEditForm()
  const isClosed = useIsFormClosed()
  const notice: MessageKey = isEdit
    ? "ra.notification.updated"
    : "ra.notification.created"
  // The kit's button hands all of it to the form's save (`SaveOnce.tsx`).
  const callbacks: SaveCallbacks = {
    staysOnPage,
    onSuccess: (saved: RaRecord, { data }) => {
      notify(notice, { type: "info", messageArgs: { smart_count: 1 } })
      onSaved(saved, data)
    },
  }
  const button = (
    <SaveButton
      // Not a submit button: ra-core ignores the mutationOptions of those.
      type="button"
      variant={primary ? "default" : "outline"}
      icon={isClosed ? AT_WORK : primary ? undefined : null}
      disabled={isClosed}
      label={label}
      mutationOptions={callbacks}
    />
  )
  // A form that leads away takes no input until its save is refused.
  return staysOnPage ? <OpenFormSave>{button}</OpenFormSave> : button
}

/**
 * The save of a form that goes on taking input: the button in it puts only
 * those refusals at the inputs that are about what they hold.
 *
 * @param props - `children`: the save button, which puts the errors at the
 *   inputs that its save returns.
 * @returns the button inside the replaced save context.
 */
function OpenFormSave({ children }: { readonly children: ReactNode }) {
  const saveContext = useSaveContext()
  const refusalsAtInputs = useRefusalsAtInputs()
  const value: SaveContextValue = {
    ...saveContext,
    save: async (data, callbacks) =>
      refusalsAtInputs(await saveContext.save?.(data, callbacks), data),
  }
  return <SaveContextProvider value={value}>{children}</SaveContextProvider>
}

/**
 * Whether the surrounding form edits a stored record.
 *
 * @returns `false` on a create form, whose record, if any, has no id.
 */
function useIsEditForm(): boolean {
  return useRecordContext()?.id !== undefined
}

/**
 * Renders the save buttons only for an account that may save this form.
 *
 * @param props - `children`: the buttons.
 * @returns the buttons, or nothing.
 */
function SaveAccessGate({ children }: { readonly children: ReactNode }) {
  return useIsEditForm() ? (
    <RecordAccessGate action="edit">{children}</RecordAccessGate>
  ) : (
    <ResourceAccessGate action="create">{children}</ResourceAccessGate>
  )
}

/**
 * „Mentés és új” of a create form: its page mounts a new form.
 *
 * A component of its own, because only a create form has a page that does
 * this: `useOpenNewForm` throws without one, as soon as the button is shown,
 * not once a record is saved. Leading to the create page, as the edit form's
 * button does, would do nothing here: the router keeps the typed form.
 *
 * @returns the button.
 */
function SaveAndOpenNewFormButton() {
  const openNewForm = useOpenNewForm()
  return (
    <SaveAndGoOnButton label="app.form.save_and_new" onSaved={openNewForm} />
  )
}

/** Props of {@link SaveToolbar}. */
export interface SaveToolbarProps {
  /**
   * Whether the form is edited in place, on its resource's list page: then
   * the toolbar has „Mentés” alone (see the module documentation).
   */
  readonly inPlace?: boolean
}

/**
 * The save toolbar, which `ResourceForm` puts under every form.
 *
 * @param props - see {@link SaveToolbarProps}.
 * @returns the toolbar; a button whose page the resource lacks is left out.
 */
export function SaveToolbar({ inPlace = false }: SaveToolbarProps) {
  const resource = useResourceContext()
  const { hasCreate, hasEdit } = useResourceDefinition()
  const isEdit = useIsEditForm()
  const isClosed = useIsFormClosed()
  const redirect = useRedirect()
  const form = useFormContext()
  const refreshHistory = useRefreshHistory()
  /**
   * Shows the stored record in the form, which keeps what was typed during the
   * save, and the new revision in an open history panel.
   *
   * ra-core resets the form only when the record changed, so a typed trailing
   * space, which the server trims, would stay in the input without this. The
   * `resetOptions` of `ResourceForm` keep a kept value when ra-core resets the
   * form after this.
   *
   * @param saved - the record as the server stored it.
   * @param sent - the form's values that were saved.
   */
  const showSavedHere = (
    saved: RaRecord,
    sent: Readonly<Record<string, unknown>>
  ) => {
    showSavedValues(form, saved, sent)
    if (resource !== undefined) {
      refreshHistory({ resource, id: saved.id })
    }
  }
  if (inPlace) {
    return (
      <FormToolbar>
        <div className="flex flex-row flex-wrap justify-end gap-2">
          <SaveAccessGate>
            <SaveAndGoOnButton
              label="ra.action.save"
              onSaved={showSavedHere}
              staysOnPage
              primary
            />
          </SaveAccessGate>
        </div>
      </FormToolbar>
    )
  }
  return (
    <FormToolbar>
      <div className="flex flex-row flex-wrap justify-end gap-2">
        <CancelButton onClick={() => redirect("list", resource)} />
        <SaveAccessGate>
          {hasCreate === true ? (
            <ResourceAccessGate action="create">
              {isEdit ? (
                <SaveAndGoOnButton
                  label="app.form.save_and_new"
                  onSaved={() => redirect("create", resource)}
                />
              ) : (
                <SaveAndOpenNewFormButton />
              )}
            </ResourceAccessGate>
          ) : null}
          {hasEdit === true ? (
            <ResourceAccessGate action="edit">
              <SaveAndGoOnButton
                label="app.form.save_and_edit"
                staysOnPage={isEdit}
                onSaved={(saved, sent) => {
                  if (isEdit) {
                    showSavedHere(saved, sent)
                  } else {
                    redirect("edit", resource, saved.id)
                  }
                }}
              />
            </ResourceAccessGate>
          ) : null}
          <SaveButton
            label="app.form.save_and_back"
            icon={isClosed ? AT_WORK : undefined}
            disabled={isClosed}
          />
        </SaveAccessGate>
      </div>
    </FormToolbar>
  )
}
