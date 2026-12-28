/**
 * What names a file of the media library, or for a folder a file in it,
 * shown before a rename, a move or a delete (ADR 0015 §5, "References"; ADR
 * 0111 §1; parity FILE-01), live records and those in the trash:
 *
 * - A Diáktoll issue (its PDF or cover) or a partner banner (its image) keeps
 *   the file where it is: the server refuses the step
 *   (`media.named_by_issues`, `media.named_by_banners`), so the dialog says
 *   so first, names the records, and its button stays off (`blocked`). The
 *   answer says which records these are (`blocks`), never this file.
 * - A post, a page, a menu item, a notice, a partner banner by the link
 *   behind it or an event only links to it: „Ez a fájl N helyen szerepel.”,
 *   with the sentence that release 1 rewrites none of the links (research:
 *   DECISIONS R81 (D366)).
 * - When both kinds name the file, both are listed, apart: what keeps it,
 *   and what only links to it and is no obstacle. One banner can be in both,
 *   and is named by its link in the second, „Partnerbanner linkje”.
 * - The places are read when the dialog opens (the dialogs mount their form
 *   only while open) and never kept after it closes, so they are those of
 *   that moment, a post saved since the list loaded included.
 * - The dialog waits for the read before it lets the action go (`settled`),
 *   so that nobody renames before the warning is seen; with places, its
 *   button says „… így is”, and pressing it is the confirmation.
 * - A read that fails says so and leaves the action possible: the server
 *   decides, and refuses by itself what a record keeps.
 * - The read is keyed outside the `media` resource, so that the folder
 *   reads that a finished rename or move sends again never send it for the
 *   old path, which then answers `404`.
 */
import { useQuery, type UseQueryResult } from "@tanstack/react-query"
import { useDataProvider } from "ra-core"

import type { MediaReferenceResponse } from "@/bindings/MediaReferenceResponse"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { formatDay } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import { truncateText } from "@/resources/truncate-text"

import { MEDIA_RESOURCE } from "./media-handlers"

/** The root of the read's query key. */
export const MEDIA_REFERENCES_QUERY = "mediaReferences"

/**
 * The read of one entry's places: `null` after a sign-out (below). It is a
 * query of its own, or an entry's share of the one that a delete of several
 * entries sends (`./DeleteMediaButtons.tsx`).
 */
export type ReferencesRead = Pick<
  UseQueryResult<readonly MediaReferenceResponse[] | null>,
  "data" | "isError"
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
 * The records that keep the entry where it is.
 *
 * @param read - the read of {@link useMediaReferences}.
 * @returns those of the answer, none while it is open or failed.
 */
export function blockingReferences(
  read: ReferencesRead
): readonly MediaReferenceResponse[] {
  return read.data?.filter(({ blocks }) => blocks) ?? []
}

/**
 * Whether the server would refuse the step: a Diáktoll issue or a partner
 * banner names the entry.
 *
 * @param read - the read of {@link useMediaReferences}.
 * @returns `true` when the answer lists such a record.
 */
export function blocked(read: ReferencesRead): boolean {
  return blockingReferences(read).length > 0
}

/**
 * Whether the action needs the confirmation: some record names the entry.
 *
 * @param read - the read of {@link useMediaReferences}.
 * @returns `true` when the answer lists a place.
 */
export function hasReferences(read: ReferencesRead): boolean {
  return (read.data?.length ?? 0) > 0
}

/**
 * The message that names a banner: by its image, which keeps the file, or by
 * the link behind it, and without a place when it is in the trash.
 *
 * @param reference - the banner's `blocks` and `place`.
 * @returns the key below `media.references`.
 */
function bannerKey({
  blocks,
  place,
}: Pick<MediaReferenceResponse, "blocks" | "place">) {
  if (blocks) {
    return place === null ? "banners_unplaced" : "banners"
  }
  return place === null ? "banner_links_unplaced" : "banner_links"
}

/**
 * Names a record as its own list does: an issue by its date and title, a
 * banner by its place and alternative text, a notice by its message, cut as
 * its list cuts it, since it may be a thousand characters long, and the
 * others by their title.
 *
 * @returns the function that names one record, with „(a lomtárban)” for one
 *   in the trash.
 */
export function useReferenceName(): (
  reference: MediaReferenceResponse
) => string {
  const t = useT()
  return ({ resource, title, date, place, trashed, blocks }) => {
    const key = resource === "banners" ? bannerKey({ blocks, place }) : resource
    const name = t(`media.references.${key}`, {
      title: resource === "notices" ? truncateText(title) : title,
      date: date === null ? "" : formatDay(date),
      place: place ?? "",
    })
    return trashed ? t("media.references.trashed", { place: name }) : name
  }
}

/** Props of the list of records. */
interface ReferenceListProps {
  /** The records of one kind, in the answer's order, each there once. */
  readonly references: readonly MediaReferenceResponse[]
  /**
   * Whether another list stands beside it: each then scrolls in half the
   * height, so that the dialog stays as high.
   */
  readonly half?: boolean
}

/**
 * The records, one line each.
 *
 * @param props - see {@link ReferenceListProps}.
 * @returns the list.
 */
function ReferenceList({ references, half = false }: ReferenceListProps) {
  const nameOf = useReferenceName()
  return (
    <ul
      className={cn(
        "list-disc overflow-y-auto pl-5 wrap-anywhere in-data-scrolls:max-h-none",
        half ? "max-h-20" : "max-h-40"
      )}
    >
      {references.map((reference) => (
        <li key={`${reference.resource}-${reference.id}`}>
          {nameOf(reference)}
        </li>
      ))}
    </ul>
  )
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
 * failed. Under the records that keep the entry come those that only link to
 * it, as no obstacle: the sentence that their links are not rewritten waits
 * for the time when the step can happen.
 *
 * @param props - see {@link MediaReferencesProps}.
 * @returns the warning.
 */
export function MediaReferences({ read, folder }: MediaReferencesProps) {
  const t = useT()
  const places = read.data
  const blocking = blockingReferences(read)
  const linking = places?.filter(({ blocks }) => !blocks) ?? []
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
      ) : blocking.length > 0 ? (
        <>
          <p className="font-medium">
            {t(
              folder
                ? "media.references.blocked_folder"
                : "media.references.blocked_file"
            )}
          </p>
          <ReferenceList references={blocking} half={linking.length > 0} />
          <p>{t("media.references.blocked_hint")}</p>
          {linking.length === 0 ? null : (
            <>
              <p className="font-medium">
                {t(
                  folder
                    ? "media.references.linked_folder"
                    : "media.references.linked_file"
                )}
              </p>
              <ReferenceList references={linking} half />
            </>
          )}
        </>
      ) : (
        <>
          <p className="font-medium">
            {t(folder ? "media.references.folder" : "media.references.file", {
              count: places.length,
            })}
          </p>
          <ReferenceList references={places} />
          <p>{t("media.references.not_rewritten")}</p>
        </>
      )}
    </div>
  )
}
