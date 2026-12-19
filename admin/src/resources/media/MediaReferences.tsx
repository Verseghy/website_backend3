/**
 * The warning of a rename or a move (ADR 0015 §5, "References"; parity
 * FILE-01): the posts and pages, live and in the trash, whose body names the
 * file, or for a folder a file in it, and the sentence that release 1
 * rewrites none of their links: „Ez a fájl N helyen szerepel.”
 *
 * - The places are read when the dialog opens (the dialogs mount their form
 *   only while open) and never kept after it closes, so they are those of
 *   that moment, a post saved since the list loaded included.
 * - The dialog waits for the read before it lets the action go (`settled`),
 *   so that nobody renames before the warning is seen; with places, its
 *   button says „… így is”, and pressing it is the confirmation.
 * - A read that fails says so and leaves the action possible: the warning
 *   informs, it does not decide, as the label usage of a delete does
 *   (`src/resources/labels/LabelUsage.tsx`).
 * - The read is keyed outside the `media` resource, so that the folder
 *   reads that a finished rename or move sends again never send it for the
 *   old path, which then answers `404`.
 */
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useDataProvider } from "ra-core"

import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"

import { MEDIA_RESOURCE } from "./media-handlers"

/** The root of the read's query key. */
export const MEDIA_REFERENCES_QUERY = "mediaReferences"

/** The read of one entry's places: `null` after a sign-out (below). */
export type ReferencesRead = UseQueryResult<
  readonly MediaReferenceResponse[] | null
>

/**
 * Reads a data-provider answer of the places: ra-core answers a call that
 * ended in a sign-out with `{ data: {} }`.
 *
 * @param data - the `data` of the answer.
 * @returns the places, or `null` for that empty answer.
 */
export function answeredReferences(
  data: unknown
): readonly MediaReferenceResponse[] | null {
  return Array.isArray(data) ? (data as MediaReferenceResponse[]) : null
}

/**
 * Reads the places of one entry, once for each opening of its dialog.
 *
 * @param path - the entry's path.
 * @returns the read.
 */
export function useMediaReferences(path: string): ReferencesRead {
  const dataProvider = useDataProvider<AdminDataProvider>()
  return useQuery({
    queryKey: [MEDIA_REFERENCES_QUERY, path] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getMediaReferences(MEDIA_RESOURCE, {
        path,
        signal,
      })
      return answeredReferences(data)
    },
    // The places of the moment: nothing is kept once the dialog closes.
    gcTime: 0,
    // A failure is shown at once; the dialog stays usable.
    retry: false,
    // Without a network it fails at once, as any other request.
    networkMode: "always",
  })
}

/**
 * Whether the dialog may act: the read has answered or failed.
 *
 * @param read - the read of {@link useMediaReferences}.
 * @returns `false` while it is open.
 */
export function settled(read: ReferencesRead): boolean {
  return read.isError || read.data !== undefined
}

/**
 * Whether the action needs the confirmation: some post or page names the
 * entry.
 *
 * @param read - the read of {@link useMediaReferences}.
 * @returns `true` when the answer lists a place.
 */
export function hasReferences(read: ReferencesRead): boolean {
  return (read.data?.length ?? 0) > 0
}

/** Props of {@link MediaReferences}. */
export interface MediaReferencesProps {
  /** The read of {@link useMediaReferences}. */
  readonly read: ReferencesRead
  /** Whether the entry is a folder, whose files the places name. */
  readonly folder: boolean
}

/**
 * The warning: while the places are read, what was found, or that the read
 * failed.
 *
 * @param props - see {@link MediaReferencesProps}.
 * @returns the warning.
 */
export function MediaReferences({ read, folder }: MediaReferencesProps) {
  const t = useT()
  const places = read.data
  // Always there, so that a screen reader announces the answer when it
  // arrives inside the open dialog.
  return (
    <div role="status" className="grid gap-2 text-sm">
      {read.isError ? (
        <p>{t("media.references.failed")}</p>
      ) : places === undefined ? (
        <p className="text-muted-foreground">{t("media.references.loading")}</p>
      ) : places === null ? null : places.length === 0 ? (
        <p>
          {t(
            folder
              ? "media.references.none_folder"
              : "media.references.none_file"
          )}
        </p>
      ) : (
        <>
          <p className="font-medium">
            {t(folder ? "media.references.folder" : "media.references.file", {
              count: places.length,
            })}
          </p>
          <ul className="max-h-40 list-disc overflow-y-auto pl-5 wrap-anywhere">
            {places.map(({ resource, id, title, trashed }) => {
              const place = t(`media.references.${resource}`, { title })
              return (
                <li key={`${resource}-${id}`}>
                  {trashed ? t("media.references.trashed", { place }) : place}
                </li>
              )
            })}
          </ul>
          <p>{t("media.references.not_rewritten")}</p>
        </>
      )}
    </div>
  )
}
