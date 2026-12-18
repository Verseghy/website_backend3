/**
 * The stale-save guard of every resource's edit page (ADR 0064; research:
 * DECISIONS R49 (D211)): a save refused because the record was saved again
 * since the form read it keeps what the editor typed, says so above the
 * inputs, and offers „Újabb változat betöltése” and „Mentés így is”.
 *
 * Why it exists: two people may have one record open. The server refuses the
 * second save (`409 record_changed`) when it is based on a version that is no
 * longer stored, so every save states the version that the form's values are
 * based on. Which version that is, only the form knows:
 *
 * - While nobody has typed into the form, it shows the record as ra-core last
 *   read it, so its values are based on that record's `version`. ra-core reads
 *   the record again when the tab comes back into view, and a form that
 *   nobody typed into then shows the newer version, on which its save is
 *   based.
 * - Once the editor has typed, the values are based on the version that the
 *   form showed then, also when ra-core reads a newer one meanwhile: it keeps
 *   what was typed and fills in only the other inputs (`ResourceForm`), so a
 *   save would silently replace what the other person changed in the typed
 *   fields. The form's version therefore stays until the form is again as
 *   ra-core read the record.
 *
 * {@link StaleSaveScope}, which `ResourceEdit` puts around the page's form,
 * holds that version, hands it to the data provider with the save's data
 * (`withSaveBasis` of `src/data-provider/stale-save.ts`), and catches the
 * refusal.
 * {@link StaleSaveNotice}, which `ResourceForm` puts above the inputs, follows
 * the form to keep the version right, and shows the notice with its buttons
 * (`./StaleSaveAlert.tsx`):
 *
 * - „Újabb változat betöltése” reads the record again and fills the whole
 *   form with it, dropping what was typed, and reads the history again: the
 *   other save added a revision.
 * - „Mentés így is” saves the form's values as they are, with
 *   `overwrite: true`, and goes on as the save button that was pressed last
 *   would have: to the list, to the edit page or to a new record.
 *
 * The saves of the page itself never count as another person's: the data
 * provider notes them (`src/data-provider/stale-save.ts`).
 */
import {
  SaveContextProvider,
  setSubmissionErrors,
  useEditContext,
  useRecordContext,
  useResourceContext,
  useSaveContext,
  type OnError,
  type OnSuccess,
  type RaRecord,
  type SaveContextValue,
  type SaveHandlerCallbacks,
} from "ra-core"
import {
  createContext,
  use,
  useEffect,
  useRef,
  useState,
  type ReactNode,
  type RefObject,
} from "react"
import { useFormContext, useFormState } from "react-hook-form"

import {
  isRecordChanged,
  isVersion,
  withSaveBasis,
} from "@/data-provider/stale-save"

import { useRefreshHistory } from "../history/history-queries"
import { StaleSaveAlert } from "./StaleSaveAlert"
import { hasTypedValue } from "./typed-values"

/** What the scope shares with the notice in its form. */
interface StaleSave {
  /**
   * The version of the record that the form's values are based on;
   * `undefined` until the form has shown a record.
   */
  readonly baseRef: RefObject<string | undefined>
  /**
   * How many saves the server refused for a newer version since the last
   * stored one or the last load: the notice shows while it is above 0, and
   * takes the focus again for each.
   */
  readonly refusals: number
  /**
   * Saves values over the newer version on purpose, with the callbacks of the
   * save that was refused.
   *
   * @param values - the form's values.
   * @returns what ra-core's save returns: the errors of the inputs, if the
   *   server refused one.
   */
  readonly saveOver: (
    values: Readonly<Record<string, unknown>>
  ) => Promise<unknown>
  /** Forgets the refusals, after a load of the newer version. */
  readonly settle: () => void
}

/** The scope of the edit page; `null` on a create page. */
const StaleSaveContext = createContext<StaleSave | null>(null)

/**
 * The callbacks of an ra-core save, picked from its second argument. ra-core's
 * `Form` passes the submit event there, which has none of them.
 *
 * @param callbacks - the second argument of a save, of any kind.
 * @returns the callbacks that it has.
 */
function pickCallbacks(callbacks: unknown): SaveHandlerCallbacks {
  if (typeof callbacks !== "object" || callbacks === null) {
    return {}
  }
  const { onSuccess, onError, transform, meta } =
    callbacks as SaveHandlerCallbacks
  return { onSuccess, onError, transform, meta }
}

/** Props of {@link StaleSaveScope}. */
export interface StaleSaveScopeProps {
  /**
   * A slot that the scope fills, while it is mounted, with what forgets its
   * refusals. The page calls it from its own `onSuccess`: ra-core calls that
   * one for a save whose button has no `onSuccess` of its own, also when the
   * editor left the page while the save was under way, which a call-time
   * `onSuccess` would not see (react-query calls one only while the page is
   * open).
   */
  readonly onStoredRef: RefObject<(() => void) | undefined>
  /**
   * What a refused save does, unless the record was saved again meanwhile,
   * when the button that saved it says nothing: the page's own `onError`.
   */
  readonly onRejected: OnError
  /** The page's form, and whatever else shares its save. */
  readonly children: ReactNode
}

/**
 * Gives the edit page's save the version that the form's values are based
 * on, and catches the refusal of a save over a newer one.
 *
 * It replaces the page's save context. Each save names its basis in its
 * data and keeps its callbacks; a stored save forgets the
 * refusals, a refused one for a newer version shows the notice, and any other
 * refusal goes to the button's `onError` or the page's.
 *
 * @param props - see {@link StaleSaveScopeProps}.
 * @returns the children inside the replaced save context.
 */
export function StaleSaveScope({
  onStoredRef,
  onRejected,
  children,
}: StaleSaveScopeProps) {
  const saveContext = useSaveContext()
  const base = useRef<string>(undefined)
  const lastCallbacks = useRef<SaveHandlerCallbacks>({})
  const [refusals, setRefusals] = useState(0)
  useEffect(() => {
    onStoredRef.current = () => {
      setRefusals(0)
    }
    return () => {
      onStoredRef.current = undefined
    }
  }, [onStoredRef])

  /**
   * Sends a save through the page's save context.
   *
   * @param data - the form's values.
   * @param callbacks - the save's callbacks.
   * @param overwrite - whether it saves over a newer version on purpose.
   * @returns what ra-core's save returns.
   */
  const send = async (
    data: Readonly<Record<string, unknown>>,
    callbacks: SaveHandlerCallbacks,
    overwrite: boolean
  ): Promise<unknown> => {
    lastCallbacks.current = callbacks
    const version: unknown = base.current ?? data.version
    const { onSuccess, onError = onRejected } = callbacks
    // In the data, not in the `meta`, which ra-core keys its cache by
    // (`withSaveBasis`); a `transform` of the page or of a button must keep
    // it. Without a version the data provider says that it needs one.
    const based = isVersion(version)
      ? withSaveBasis(data, { version, overwrite })
      : data
    return saveContext.save?.(based, {
      ...callbacks,
      // Only a button's own, which ra-core calls in the place of the page's.
      // Without one, ra-core calls the page's, which tells the scope through
      // `onStoredRef`.
      onSuccess:
        onSuccess === undefined
          ? undefined
          : (...args: Parameters<OnSuccess>) => {
              setRefusals(0)
              onSuccess(...args)
            },
      // Always passed: ra-core calls a call-time `onError` in the place of
      // the page's, also after the page was left, and the refusal for a
      // newer version is the notice's alone.
      onError: (...args: Parameters<OnError>) => {
        if (isRecordChanged(args[0])) {
          setRefusals((count) => count + 1)
          return
        }
        onError(...args)
      },
    })
  }

  const value: SaveContextValue = {
    ...saveContext,
    save: (data, callbacks) => send(data, pickCallbacks(callbacks), false),
  }
  const stale: StaleSave = {
    baseRef: base,
    refusals,
    saveOver: (values) => send(values, lastCallbacks.current, true),
    settle: () => {
      setRefusals(0)
    },
  }
  return (
    <StaleSaveContext value={stale}>
      <SaveContextProvider value={value}>{children}</SaveContextProvider>
    </StaleSaveContext>
  )
}

/**
 * Follows the form inside a {@link StaleSaveScope}, to know what its values
 * are based on, and shows the notice of a save that the server refused for a
 * newer version.
 *
 * @returns the notice while a refusal stands; nothing otherwise, and nothing
 *   outside an edit page.
 */
export function StaleSaveNotice() {
  const stale = use(StaleSaveContext)
  return stale === null ? null : <TrackedNotice stale={stale} />
}

/**
 * {@link StaleSaveNotice} on an edit page.
 *
 * @param props.stale - the page's scope.
 * @returns the notice while a refusal stands.
 */
function TrackedNotice({ stale }: { readonly stale: StaleSave }) {
  const record = useRecordContext<RaRecord & { version?: unknown }>()
  const { refetch } = useEditContext()
  const resource = useResourceContext()
  const refreshHistory = useRefreshHistory()
  const { handleSubmit, reset, setError } = useFormContext()
  // Not `isDirty`, which a new reading of the record sets to `false` while
  // the typed values stay (`./typed-values.ts`).
  const { dirtyFields, isSubmitting } = useFormState()
  const typed = hasTypedValue(dirtyFields)
  const [loading, setLoading] = useState(false)
  const shown: unknown = record?.version
  const { baseRef } = stale

  // The effects of a form's children run before the form's own, so this one
  // sees whether the editor had typed before ra-core puts a newly read record
  // into the form.
  useEffect(() => {
    if (isVersion(shown) && (!typed || baseRef.current === undefined)) {
      baseRef.current = shown
    }
  }, [shown, typed, baseRef])

  if (stale.refusals === 0) {
    return null
  }

  const load = async () => {
    setLoading(true)
    try {
      const { data, isError } = await refetch()
      // A record that can no longer be read is the page's to show
      // (`ResourceEdit`): the form stays as it is.
      if (isError || data === undefined) {
        return
      }
      // All of it: what was typed goes, as the notice said.
      reset(data)
      if (isVersion(data.version)) {
        baseRef.current = data.version
      }
      stale.settle()
      if (resource !== undefined) {
        refreshHistory({ resource, id: data.id })
      }
    } finally {
      setLoading(false)
    }
  }

  const overwrite = handleSubmit(async (values) => {
    const errors = await stale.saveOver(values)
    if (errors !== undefined && errors !== null) {
      setSubmissionErrors(errors as Record<string, string>, setError)
    }
  })

  return (
    <StaleSaveAlert
      key={stale.refusals}
      pending={loading || isSubmitting}
      onLoad={() => {
        void load()
      }}
      onOverwrite={() => {
        void overwrite()
      }}
    />
  )
}
