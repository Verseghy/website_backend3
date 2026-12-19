/**
 * The „Médiatár” screen (ADR 0015 §5; parity FILE-01): the folder tree of
 * `uploads/`, the entries of one folder, „Feltöltés” by button or drag and
 * drop, „Új mappa”, „URL másolása”, and „Átnevezés” and „Áthelyezés” of a
 * row, which warn of the posts and pages that name the entry
 * (`RelocateButtons.tsx`).
 *
 * The folder is in the address, `/admin/media?path=uploads/posts`, so a
 * reload, a bookmark and the Back button keep it (ADR 0004). The path is the
 * list's permanent filter; ra-core keeps none of its own list parameters in
 * the address or the store, because a folder comes whole and in one order
 * (`media-handlers.ts`). A path that the server refuses or does not find
 * shows the Hungarian message over an empty table, and the tree leads back.
 */
import { Folder } from "lucide-react"
import { Link, useSearchParams } from "react-router-dom"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { DataTable } from "@/components/admin"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"

import { CopyUrlButton } from "./CopyUrlButton"
import { FolderTree } from "./FolderTree"
import { NewFolderButton } from "./NewFolderButton"
import { RelocateButtons } from "./RelocateButtons"
import { UploadButton, UploadDropTarget } from "./UploadButton"
import { UploadDialog } from "./UploadDialog"
import { FOLDER_SORT } from "./folder-query"
import { folderSearch, formatSize } from "./media-format"
import { UPLOADS } from "./media-handlers"
import { useUploads } from "./use-uploads"

/**
 * The list screen of the `media` resource.
 *
 * @returns the page.
 */
export function MediaLibrary() {
  const t = useT()
  const [search] = useSearchParams()
  const path = search.get("path") ?? UPLOADS
  const { start, ...uploads } = useUploads()
  const upload = (files: readonly File[]) => start(path, files)
  return (
    <ResourceList<MediaEntryResponse>
      filter={{ path }}
      sort={FOLDER_SORT}
      pagination={false}
      disableSyncWithLocation
      storeKey={false}
      actions={
        <div className="flex flex-wrap items-center gap-2">
          <ResourceAccessGate action="create">
            <UploadButton onFiles={upload} />
          </ResourceAccessGate>
          <NewFolderButton parent={path} />
        </div>
      }
    >
      <ResourceAccessGate action="create">
        <UploadDropTarget onFiles={upload} />
      </ResourceAccessGate>
      <UploadDialog {...uploads} />
      <div className="grid grid-cols-1 items-start gap-4 md:grid-cols-[16rem_minmax(0,1fr)]">
        {/* Once canAccess has answered, as the table asks, so that both share
            one request; the kit renders a list's children before that. */}
        <ResourceAccessGate action="list">
          <FolderTree current={path} />
        </ResourceAccessGate>
        <DataTable<MediaEntryResponse>
          rowClick={false}
          bulkActionButtons={false}
        >
          <DataTable.Col<MediaEntryResponse>
            source="name"
            disableSort
            cellClassName="min-w-48 wrap-anywhere whitespace-normal"
            render={({ id, name, kind }) =>
              kind === "folder" ? (
                <Link
                  to={folderSearch(id)}
                  className="inline-flex items-center gap-2 hover:underline"
                >
                  <Folder aria-hidden className="size-4 shrink-0" />
                  {name}
                </Link>
              ) : (
                name
              )
            }
          />
          <DataTable.Col<MediaEntryResponse>
            source="kind"
            disableSort
            render={({ kind }) => t(`enums.media_kind.${kind}`)}
          />
          <DataTable.Col<MediaEntryResponse>
            source="size"
            disableSort
            render={({ size }) => (size === null ? null : formatSize(size))}
          />
          <DataTable.Col<MediaEntryResponse>
            source="modified_at"
            disableSort
            render={({ modified_at }) => formatInstant(modified_at)}
          />
          <DataTable.Col<MediaEntryResponse>
            source="public_url"
            disableSort
            render={({ name, public_url }) =>
              public_url === null ? null : (
                <CopyUrlButton name={name} url={public_url} />
              )
            }
          />
          <DataTable.Col<MediaEntryResponse>
            cellClassName="text-right"
            render={(entry) => (
              <ResourceAccessGate action="edit">
                <RelocateButtons entry={entry} />
              </ResourceAccessGate>
            )}
          />
        </DataTable>
      </div>
    </ResourceList>
  )
}
