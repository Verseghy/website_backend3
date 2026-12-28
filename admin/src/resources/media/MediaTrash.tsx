/**
 * „Lomtár” of the media library, `/admin/media/trash` (ADR 0111; parity
 * FILE-01, NEW-05): the deleted files and folders, the latest delete first,
 * each with its former path, kind, size, when and by whom it was deleted,
 * and „Visszaállítás” and „Végleges törlés” for one row and for the ticked
 * ones.
 *
 * - The list is the `media` resource's with the `trash` filter
 *   (`media-handlers.ts`): whole and in the server's order, so it has no
 *   paging, sorting or other filter, and the steps that read the folders
 *   again read it too.
 * - „Visszaállítás” asks for `manage media`, as the server does, and puts
 *   the item back at its former path; the server refuses it while another
 *   entry has that path, or while the folder that held it is gone, and the
 *   notice says which (`errors.media.restore_taken`,
 *   `errors.media.restore_folder_missing`). It goes through the media
 *   library's own route, `POST /media/restore`, which a `manage media` holder
 *   may call without `view logs`.
 * - „Végleges törlés” asks first and needs the `admin` role (ADR 0007 §2). It
 *   goes through the global trash's route, the one bulk permanent delete
 *   (ADR 0011 §8), and removes the item only: the records that only link to
 *   it are not changed. An item that a Diáktoll issue or a partner banner
 *   still needs stays, and the notice names the record
 *   (`errors.media.named_by_issues`, `errors.media.named_by_banners`).
 * - The global trash lists the same items as „Fájl” rows
 *   (`src/resources/trash/GlobalTrashList.tsx`).
 */
import { ArchiveRestore, ArrowLeft } from "lucide-react"
import { LinkBase, useCreatePath } from "ra-core"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { MediaTrashEntryResponse } from "@/bindings/MediaTrashEntryResponse"
import { DataTable } from "@/components/admin"
import { Button, buttonVariants } from "@/components/ui/button"
import { formatInstant } from "@/i18n/dates"
import { useT } from "@/i18n/keys"
import { ActorName } from "@/resources/ActorName"
import { ResourceList } from "@/resources/ResourceList"
import { TRASH_RESOURCE } from "@/resources/trash/global-trash-handlers"
import { AskFirstButton } from "@/resources/trash/TrashButtons"
import {
  trashRowLabel,
  useBulkTrashStep,
  type BulkTrashRow,
} from "@/resources/trash/use-bulk-trash-step"
import { usePageSelection } from "@/resources/use-page-selection"

import { FOLDER_SORT } from "./folder-query"
import { formatSize } from "./media-format"
import { MEDIA_RESOURCE } from "./media-handlers"

/** The path of the screen below the library's own. */
export const MEDIA_TRASH_ROUTE = "trash"

/** The list's permanent filter: the items of the trash. */
const TRASH_FILTER = { trash: true }

/**
 * An item as the trash steps take it: named by its former path.
 *
 * @param item - the item.
 * @returns the step's row.
 */
export function trashStepRow({
  id,
  path,
}: Pick<MediaTrashEntryResponse, "id" | "path">): BulkTrashRow {
  return { resource: MEDIA_RESOURCE, recordId: id, label: path }
}

/** Props of the buttons. */
interface ItemButtonsProps {
  /** The items: one row, or the ticked ones. */
  readonly rows: readonly BulkTrashRow[]
}

/**
 * „Visszaállítás”: puts the items back, the latest deletion first, as the
 * „Visszavonás” of a delete does, so that a folder is back before a file
 * that was deleted from it before it. The rows come in the list's order,
 * which is that order already (`usePageSelection` keeps it, and the server
 * lists the media trash the latest deletion first), so they go as they are.
 *
 * @param props - see {@link ItemButtonsProps}.
 * @returns the button.
 */
function Restore({ rows }: ItemButtonsProps) {
  const t = useT()
  const { take, isPending } = useBulkTrashStep({
    step: "restore",
    rows,
    through: MEDIA_RESOURCE,
  })
  return (
    <Button
      type="button"
      variant="outline"
      className="cursor-pointer"
      disabled={isPending}
      onClick={() => {
        take()
      }}
    >
      <ArchiveRestore />
      {t("trash.restore.action")}
    </Button>
  )
}

/**
 * „Végleges törlés”: removes the items for good, once the admin has
 * confirmed it.
 *
 * @param props - see {@link ItemButtonsProps}.
 * @returns the button and its dialog, which lists the items if there are
 *   several.
 */
function Purge({ rows }: ItemButtonsProps) {
  const step = useBulkTrashStep({
    step: "purge",
    rows,
    through: TRASH_RESOURCE,
  })
  const isOne = rows.length === 1
  return (
    <AskFirstButton
      label="trash.purge.action"
      question={isOne ? "trash.purge.question" : "trash.purge.question_many"}
      values={
        isOne
          ? { name: trashRowLabel(rows[0]), id: rows[0].recordId }
          : { count: rows.length }
      }
      consequence={
        isOne
          ? "trash.purge.media_consequence"
          : "trash.purge.media_consequence_many"
      }
      step={step}
    >
      {isOne ? null : (
        <ul className="max-h-[40vh] list-disc overflow-y-auto pl-4 text-sm wrap-anywhere in-data-scrolls:max-h-none">
          {rows.map((row) => (
            <li key={row.recordId}>{trashRowLabel(row)}</li>
          ))}
        </ul>
      )}
    </AskFirstButton>
  )
}

/**
 * The buttons of one or more items, each for an account that may take its
 * step.
 *
 * @param props.items - the items.
 * @returns the buttons.
 */
function ItemButtons({
  items,
}: {
  readonly items: readonly MediaTrashEntryResponse[]
}) {
  const rows = items.map(trashStepRow)
  return (
    <>
      <ResourceAccessGate action="restore" resource={MEDIA_RESOURCE}>
        <Restore rows={rows} />
      </ResourceAccessGate>
      <ResourceAccessGate action="purge" resource={MEDIA_RESOURCE}>
        <Purge rows={rows} />
      </ResourceAccessGate>
    </>
  )
}

/**
 * The table of the surrounding list.
 *
 * @returns the table, with the toolbar of the ticked rows.
 */
function MediaTrashTable() {
  const t = useT()
  const selected = usePageSelection<MediaTrashEntryResponse>()
  return (
    <DataTable<MediaTrashEntryResponse>
      rowClick={false}
      bulkActionButtons={<ItemButtons items={selected} />}
      empty={<p className="text-sm">{t("media.trash.empty")}</p>}
    >
      <DataTable.Col<MediaTrashEntryResponse>
        source="path"
        disableSort
        cellClassName="min-w-48 wrap-anywhere whitespace-normal"
        render={({ path }) => path}
      />
      <DataTable.Col<MediaTrashEntryResponse>
        source="kind"
        disableSort
        render={({ kind }) => t(`enums.media_kind.${kind}`)}
      />
      <DataTable.Col<MediaTrashEntryResponse>
        source="size"
        disableSort
        render={({ size }) => (size === null ? null : formatSize(size))}
      />
      <DataTable.Col<MediaTrashEntryResponse>
        label="trash.deleted_at"
        disableSort
        render={({ deleted }) => formatInstant(deleted.at)}
      />
      <DataTable.Col<MediaTrashEntryResponse>
        label="trash.deleted_by"
        disableSort
        cellClassName="wrap-break-word whitespace-normal"
        render={({ deleted }) => <ActorName actor={deleted.by} />}
      />
      <DataTable.Col<MediaTrashEntryResponse>
        render={(item) => (
          <div className="flex flex-wrap justify-end gap-2">
            <ItemButtons items={[item]} />
          </div>
        )}
      />
    </DataTable>
  )
}

/**
 * „Vissza a médiatárba”.
 *
 * @returns the link.
 */
function BackToLibrary() {
  const t = useT()
  const createPath = useCreatePath()
  return (
    // A link that looks like a button: it stays a link to assistive
    // technology, which a `Button` rendered as one would make a button.
    <LinkBase
      to={createPath({ resource: MEDIA_RESOURCE, type: "list" })}
      className={buttonVariants({ variant: "outline" })}
    >
      <ArrowLeft aria-hidden />
      {t("media.trash.back")}
    </LinkBase>
  )
}

/**
 * The screen.
 *
 * @returns the list page of the media trash.
 */
export function MediaTrash() {
  const t = useT()
  return (
    <ResourceList<MediaTrashEntryResponse>
      title={t("media.trash.title")}
      filter={TRASH_FILTER}
      // ra-core sends a sort with every read; the handler sends none.
      sort={FOLDER_SORT}
      pagination={false}
      disableSyncWithLocation
      storeKey={false}
      actions={<BackToLibrary />}
    >
      <MediaTrashTable />
    </ResourceList>
  )
}
