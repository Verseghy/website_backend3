/**
 * The „Médiatár” screen (ADR 0015 §5; parity FILE-01): the folder tree of
 * `uploads/`, the entries of one folder, „Feltöltés” by button or drag and
 * drop, „Új mappa”, „URL másolása”, and „Átnevezés”, „Áthelyezés” and
 * „Törlés” of a row, which warn of the posts and pages that name the entry
 * (`RelocateButtons.tsx`, `DeleteMediaButtons.tsx`). Tick boxes select
 * entries of the folder for one „Törlés” of them all (ADR 0110), and
 * „Lomtár” leads to the deleted ones (`MediaTrash.tsx`, ADR 0111).
 *
 * The folder is in the address, `/admin/media?path=uploads/posts`, so a
 * reload, a bookmark and the Back button keep it (ADR 0004). The path is the
 * list's permanent filter; ra-core keeps none of its own list parameters in
 * the address or the store, because a folder comes whole and in one order
 * (`media-handlers.ts`). A path that the server refuses or does not find
 * shows the Hungarian message over an empty table, and the tree leads back.
 */
import { Folder, Trash2 } from "lucide-react"
import { LinkBase, useCreatePath } from "ra-core"
import { Link, useSearchParams } from "react-router-dom"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { DataTable } from "@/components/admin"
import { buttonVariants } from "@/components/ui/button"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ResourceList } from "@/resources/ResourceList"
import { usePageSelection } from "@/resources/use-page-selection"

import { CopyUrlButton } from "./CopyUrlButton"
import {
  DeleteMediaButton,
  DeleteSelectedMediaButton,
} from "./DeleteMediaButtons"
import { FolderTree } from "./FolderTree"
import { NewFolderButton } from "./NewFolderButton"
import { RelocateButtons } from "./RelocateButtons"
import { UploadButton, UploadDropTarget } from "./UploadButton"
import { UploadDialog } from "./UploadDialog"
import { FOLDER_SORT } from "./folder-query"
import { folderSearch, formatSize } from "./media-format"
import { MEDIA_RESOURCE, UPLOADS } from "./media-handlers"
import { MEDIA_TRASH_ROUTE } from "./MediaTrash"
import { useUploads } from "./use-uploads"

/**
 * „Lomtár”: the link to the media trash, for an account that may restore its
 * items (`manage media`).
 *
 * @returns the link.
 */
function TrashLink() {
  const t = useT()
  const createPath = useCreatePath()
  const library = createPath({ resource: MEDIA_RESOURCE, type: "list" })
  return (
    <ResourceAccessGate action="restore">
      {/* A link that looks like a button: it stays a link to assistive
          technology, which a `Button` rendered as one would make a button. */}
      <LinkBase
        to={`${library}/${MEDIA_TRASH_ROUTE}`}
        className={buttonVariants({ variant: "outline" })}
      >
        <Trash2 aria-hidden />
        {t("trash.name")}
      </LinkBase>
    </ResourceAccessGate>
  )
}

/**
 * The entries of the folder on screen, with the toolbar of the ticked ones.
 *
 * @returns the table.
 */
function FolderTable() {
  const t = useT()
  const selected = usePageSelection<MediaEntryResponse>()
  return (
    <DataTable<MediaEntryResponse>
      rowClick={false}
      bulkActionButtons={<DeleteSelectedMediaButton entries={selected} />}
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
          <div className="flex flex-wrap justify-end gap-2">
            <ResourceAccessGate action="edit">
              <RelocateButtons entry={entry} />
            </ResourceAccessGate>
            <ResourceAccessGate action="delete">
              <DeleteMediaButton entry={entry} />
            </ResourceAccessGate>
          </div>
        )}
      />
    </DataTable>
  )
}

/**
 * The list screen of the `media` resource.
 *
 * @returns the page.
 */
export function MediaLibrary() {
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
          <TrashLink />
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
        <FolderTable />
      </div>
    </ResourceList>
  )
}
