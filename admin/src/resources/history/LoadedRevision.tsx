/**
 * Loads a revision into the edit form, „Visszaállítás erre a változatra”
 * (parity NEW-06; ADR 0011 §4, "Revert"), and says so above its inputs.
 *
 * Loading writes nothing. The editor sees the revision's values, may change
 * them, and saves them like any edit; the save then says which revision they
 * came from (`src/data-provider/loaded-revision.ts`).
 *
 * The button is in the history panel, outside the form. `ResourceEdit`
 * provides a {@link RevisionLoaderContext}, `ResourceForm` puts a
 * {@link LoadedRevisionNotice} into the form, which fills it, and the panel
 * calls it. The notice gets the focus then: the form may be a long way above
 * the button.
 */
import isEqual from "lodash/isEqual"
import { useResourceContext, useTranslateLabel } from "ra-core"
import {
  createContext,
  use,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
  type RefObject,
} from "react"
import { useFormContext, useFormState, useWatch } from "react-hook-form"

import type { RevisionFieldsResponse } from "@/bindings/RevisionFieldsResponse"
import { Button } from "@/components/ui/button"
import {
  LOADED_REVISION,
  loadedRevision,
} from "@/data-provider/loaded-revision"
import { useT } from "@/i18n/keys"

import { revisionValues, type RevisionValues } from "./revision-values"

/** Loads a revision into the page's form. */
export type RevisionLoader = (revision: RevisionFieldsResponse) => void

/**
 * The loader of the surrounding edit page; its ref is empty while the page
 * shows no form. `null` outside an edit page.
 */
export const RevisionLoaderContext =
  createContext<RefObject<RevisionLoader | null> | null>(null)

/**
 * The notice above the inputs of an edit form, and the loader behind it.
 *
 * @returns an empty element until a revision is loaded; then which one, which
 *   fields lost an item that no longer exists, and a button that takes the
 *   loading back. Nothing on a create page.
 */
export function LoadedRevisionNotice() {
  const loader = use(RevisionLoaderContext)
  return loader === null ? null : <Notice loader={loader} />
}

/**
 * What the notice keeps about the revision that was loaded last. It counts
 * only while the form holds a revision's number.
 */
interface LoadedRevision extends RevisionValues {
  /**
   * The fields it replaced, each with what the editor had typed there and not
   * saved, if anything.
   */
  readonly before: readonly {
    readonly name: string
    readonly typed: { readonly value: unknown } | undefined
  }[]
}

/** The options of every value that is set here. */
const SET = {
  // The value counts as typed, so a newly read record does not replace it
  // (`ResourceForm`), unless it equals the record's: `Notice` sees to those.
  shouldDirty: true,
  // The message of a refused save goes away with the value it was about.
  shouldValidate: true,
}

/**
 * {@link LoadedRevisionNotice} on an edit page.
 *
 * @param props - `loader`: the ref to fill.
 * @returns the notice.
 */
function Notice({
  loader,
}: {
  readonly loader: RefObject<RevisionLoader | null>
}) {
  const t = useT()
  const translateLabel = useTranslateLabel()
  const resource = useResourceContext()
  const { getFieldState, getValues, setValue } = useFormContext()
  const { defaultValues } = useFormState()
  const number: number | undefined = useWatch({ name: LOADED_REVISION })
  const [loaded, setLoaded] = useState<LoadedRevision>()
  const notice = useRef<HTMLDivElement>(null)

  // A newly read record also replaces the loaded values that the old one
  // agreed with: react-hook-form does not count those as typed. They are set
  // again, or the save would be a revert with values the revision never had.
  const lastRecord = useRef(defaultValues)
  useEffect(() => {
    const old = lastRecord.current
    lastRecord.current = defaultValues
    if (
      old === defaultValues ||
      loaded === undefined ||
      loadedRevision(getValues()) === undefined
    ) {
      return
    }
    // All are picked before one is set, which can change what counts as typed.
    const replaced = [...loaded.values].filter(
      ([name, value]) =>
        isEqual(value, old?.[name]) && !getFieldState(name).isDirty
    )
    for (const [name, value] of replaced) {
      setValue(name, value, SET)
    }
  }, [defaultValues, loaded, getFieldState, getValues, setValue])

  useImperativeHandle(loader, () => ({ revision_no, fields }) => {
    const next = revisionValues(fields)
    const current = getValues()
    setLoaded({
      ...next,
      before:
        // A second revision replaces the first one's values, not typed ones.
        loaded !== undefined && loadedRevision(current) !== undefined
          ? loaded.before
          : [...next.values.keys()].map((name) => ({
              name,
              typed: isEqual(current[name], defaultValues?.[name])
                ? undefined
                : { value: current[name] },
            })),
    })
    for (const [name, value] of next.values) {
      setValue(name, value, SET)
    }
    setValue(LOADED_REVISION, revision_no, SET)
    notice.current?.focus()
  })

  const undo = () => {
    for (const { name, typed } of loaded?.before ?? []) {
      // An input that nobody had typed into shows the record again, as it is
      // by now.
      setValue(name, typed ? typed.value : defaultValues?.[name], SET)
    }
    setValue(LOADED_REVISION, undefined, SET)
    notice.current?.focus()
  }

  return (
    <div
      ref={notice}
      // There from the start, so that screen readers announce what appears in
      // it. While it is empty, `sr-only` keeps it out of the form's layout and
      // still lets it take the focus.
      role="status"
      tabIndex={-1}
      className="space-y-2 rounded-md border border-primary p-3 text-sm outline-none empty:sr-only focus-visible:ring-3 focus-visible:ring-ring/50"
    >
      {number === undefined || loaded === undefined ? null : (
        <>
          <p>{t("history.revert.loaded", { number })}</p>
          {loaded.droppedFrom.length > 0 ? (
            <p>
              {t("history.revert.dropped", {
                fields: loaded.droppedFrom
                  .map((source) => translateLabel({ source, resource }))
                  .join(", "),
              })}
            </p>
          ) : null}
          <Button type="button" variant="outline" size="sm" onClick={undo}>
            {t("history.revert.undo")}
          </Button>
        </>
      )}
    </div>
  )
}
