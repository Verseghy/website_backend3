/**
 * The „Tartalom” tab of a record with a rich-text body, so far a post's and
 * a page's (parity POS-C02, PAGE-02, EDIT-01; editor.md §4.5): the body
 * editor, `SiteRichTextInput`, over the body that `serve_content` answers
 * (`getContent` of `src/data-provider/content-handlers.ts`).
 *
 * Why it exists: the record's own answer holds no body, so the form reads
 * it from the body's route when the edit page opens and for each newer
 * version of the record that the form shows, and a save sends it only when
 * the editor changed it (`PostEditRequest`, `PageEditRequest`). The version
 * of a save that the open form made itself is not read when the save tells
 * the body that it stored (`src/data-provider/saved-bodies.ts` lists when it
 * does not). A body that the server refused to serve opens empty with a
 * warning, and a save of a new body over it asks first (ADR 0108 Q6;
 * research: DECISIONS R69 (D325)). „Visszaállítás erre a változatra” loads
 * the version's body too, in the editor's form (editor.md §12.4): a save of
 * it waits until the stored body is read, and a version whose body came as
 * `""` over a body that holds something asks before the save empties it,
 * unless the history panel asked already because the server refused that
 * version's body (research: DECISIONS R70 (D327)).
 *
 * An image that the editor uploads goes into the record's own folder of the
 * media library (`uploadEditorImage`, editor.md §10.1), so „Médiatár” reads
 * its folders again after one.
 *
 * The create page has no editor, because the server's create takes no
 * body: the tab says that the body is written after the first save.
 */
import { useQuery, useQueryClient } from "@tanstack/react-query"
import { useDataProvider, useRecordContext } from "ra-core"
import { useCallback, useEffect, useRef, useState } from "react"
import { useWatch } from "react-hook-form"

import {
  SiteRichTextInput,
  UnreadRichTextGuard,
} from "@/components/site-rich-text/SiteRichTextInput"
import { Button } from "@/components/ui/button"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import {
  knownBody,
  savedBodyAt,
  type ReadBody,
} from "@/data-provider/saved-bodies"
import type { VersionedRow } from "@/data-provider/write-handlers"
import { useT, type MessageKey } from "@/i18n/keys"
import {
  ImageUploadError,
  type UploadImage,
} from "@/rich-text/extensions/pending-images"
import type { PublicPage } from "@/rich-text/preview/preview-document"

import { MEDIA_RESOURCE } from "./media/media-handlers"
import { refusalMessage } from "./media/refusal-message"

/** The texts of one resource's „Tartalom” tab, as `hu.ts` keys. */
export interface RecordBodyTexts {
  /** The editor's label. */
  readonly label: MessageKey
  /** The help text under the editor. */
  readonly helperText: MessageKey
  /** On the create page, which has no editor. */
  readonly afterCreate: MessageKey
  /** While the body is read. */
  readonly loading: MessageKey
  /** When it could not be read. */
  readonly unreadable: MessageKey
  /** The button that reads it again. */
  readonly retry: MessageKey
}

/** The query key of a record's stored body at one version of the record. */
function contentQueryKey(
  resource: string,
  id: number,
  version: string
): readonly unknown[] {
  return [resource, "content", id, version]
}

/**
 * The body of one record, read through `serve_content` (`getContent`),
 * unless this page's own save of the version knows it
 * (`src/data-provider/saved-bodies.ts`).
 *
 * @param props - `resource`: the ra-core resource name; `id`: the record;
 *   `version`: the version of the record that the form shows, so a newer
 *   reading of the record, by a form that nobody typed into or under one
 *   that did, reads the body again, while the version of this form's own
 *   save takes the body that the save stored when the form knows it;
 *   `readOnly`: whether the editor may not change the body (a post's writer
 *   lock); `publicPage`: the page of the public site that shows the body,
 *   for its preview; `texts`: the tab's texts.
 * @returns the editor once the body is known; until then the notice of its
 *   read, or why it could not be read with „Újra”, beside the guard that
 *   holds back the save of a version's body loaded meanwhile.
 */
function RecordBody({
  resource,
  id,
  version,
  readOnly,
  publicPage,
  texts,
}: {
  readonly resource: string
  readonly id: number
  readonly version: string
  readonly readOnly: boolean
  readonly publicPage: PublicPage
  readonly texts: RecordBodyTexts
}) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  // The body that the form read or took last, with the version it is of: a
  // save that sent no body kept it, and a form without one has made no save
  // and reads the body (`knownBody`). A ref of this editor alone, so a form
  // that opens again starts without one.
  const lastBody = useRef<ReadBody | undefined>(undefined)
  const { data, isError, refetch } = useQuery({
    queryKey: contentQueryKey(resource, id, version),
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getContent(resource, {
        id,
        signal,
      })
      // A refusal that signed the user out arrives as `{ data: {} }`
      // (ra-core's useDataProvider): no body to edit.
      if (!("content" in data)) {
        throw new Error("The record's body was not answered.")
      }
      return data
    },
    // The version of this form's own save: the body that the save stored,
    // without a read, which would answer the same bytes and leave the
    // editor read only meanwhile. react-query asks once, when it first
    // meets the version's key, which the form shows only after the
    // resource's update handler has noted the save; `undefined` reads the
    // body, as it does for a form that opens (`lastBody` unset).
    initialData: () =>
      knownBody(savedBodyAt(resource, id, version), lastBody.current),
    // Read when the version changes, never on its own: a body read again
    // under the editor would need to be compared with what was typed.
    staleTime: Infinity,
    gcTime: 0,
    retry: false,
    networkMode: "always",
  })
  useEffect(() => {
    if (data !== undefined) {
      lastBody.current = { version, body: data }
    }
  }, [version, data])
  const queryClient = useQueryClient()
  const uploadImage = useCallback<UploadImage>(
    async (file, signal) => {
      try {
        const { data } = await dataProvider.uploadEditorImage(resource, {
          id,
          file,
          signal,
        })
        // As for the body above: a refusal that signed the user out.
        if (!("src" in data)) {
          throw new Error("The upload was not answered.")
        }
        void queryClient.invalidateQueries({
          queryKey: [MEDIA_RESOURCE, "getList"],
        })
        return data
      } catch (error) {
        throw new ImageUploadError(refusalMessage(error), { cause: error })
      }
    },
    [dataProvider, queryClient, resource, id]
  )
  // The editor opens only once the body is known: what was typed into an
  // empty editor before would replace the stored body. Later readings (of a
  // newer version) keep it open with what it shows.
  // Set while rendering, as React's "storing information from previous
  // renders" does, so the editor never misses the first answer for a render.
  const [opened, setOpened] = useState(false)
  if (!opened && data !== undefined) {
    setOpened(true)
  }
  const unreadable = isError ? (
    <div role="alert" className="flex flex-wrap items-center gap-3 text-sm">
      <span className="text-destructive">{t(texts.unreadable)}</span>
      <Button type="button" variant="outline" onClick={() => void refetch()}>
        {t(texts.retry)}
      </Button>
    </div>
  ) : null
  if (!opened && data === undefined) {
    // A version loaded meanwhile would put its body into the form, which
    // the guard holds back until the editor can load it (editor.md §12.4).
    return (
      <>
        {unreadable ?? (
          <p role="status" className="text-sm text-muted-foreground">
            {t(texts.loading)}
          </p>
        )}
        <UnreadRichTextGuard source="content" />
      </>
    )
  }
  return (
    <>
      {unreadable}
      <SiteRichTextInput
        source="content"
        label={texts.label}
        helperText={texts.helperText}
        publicPage={publicPage}
        stored={data === undefined ? undefined : data.content}
        refusal={data?.refusal}
        // Also while another version's body is read, so that nothing is
        // typed over a body that the editor has not shown.
        readOnly={readOnly || data === undefined}
        uploadImage={uploadImage}
      />
    </>
  )
}

/**
 * The „Tartalom” tab's content: the body editor on the edit page, and on
 * the create page the text that says the body comes after the first save.
 *
 * @param props - `resource`: the ra-core resource name of the form's
 *   records, which `getContent`, the image uploads and the notes of the
 *   saved bodies are keyed by; `readOnly`: whether the editor may not change
 *   the body, by default `false`; `publicPage`: the page of the public site
 *   that shows the body, for its preview; `texts`: the tab's texts.
 * @returns the tab's content.
 */
export function RecordContent({
  resource,
  readOnly = false,
  publicPage,
  texts,
}: {
  readonly resource: string
  readonly readOnly?: boolean
  readonly publicPage: PublicPage
  readonly texts: RecordBodyTexts
}) {
  const t = useT()
  const record = useRecordContext<VersionedRow>()
  // The form's version moves with the values that a save or a new reading
  // puts into the form, in the same render as the body's value, so the
  // editor never sees the old version's body with the new values.
  const version: unknown = useWatch({ name: "version" })
  if (record?.id === undefined) {
    return (
      <p className="text-sm text-muted-foreground">{t(texts.afterCreate)}</p>
    )
  }
  // Keyed by the record: another record shown in the same page gets an
  // editor of its own, with nothing of the last one's (its ticks, what it
  // sent).
  return (
    <RecordBody
      key={record.id}
      resource={resource}
      id={record.id}
      version={typeof version === "string" ? version : record.version}
      readOnly={readOnly}
      publicPage={publicPage}
      texts={texts}
    />
  )
}
