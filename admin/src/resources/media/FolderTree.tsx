/**
 * The folder tree of the media library (ADR 0015 §5, "Browse folders").
 *
 * Nested lists of links, not an ARIA `tree`: each folder is a link to its own
 * address, so the browser's keyboard, history and „open in a new tab” work as
 * everywhere else. A folder's subfolders are read when it is opened; the
 * folders on the way to the current one start open, so a reloaded or shared
 * address shows where it is.
 */
import { ChevronDown, ChevronRight } from "lucide-react"
import { useGetList } from "ra-core"
import { useState } from "react"
import { Link } from "react-router-dom"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { Button } from "@/components/ui/button"
import { useT } from "@/i18n/keys"

import { folderQuery } from "./folder-query"
import { folderSearch } from "./media-format"
import { MEDIA_RESOURCE, UPLOADS } from "./media-handlers"

/** Props of {@link FolderTree} and its internal nodes. */
export interface FolderTreeProps {
  /** The path of the folder that the screen shows. */
  readonly current: string
}

/** Props of {@link FolderNode}. */
interface FolderNodeProps extends FolderTreeProps {
  /** The node's path. */
  readonly path: string
  /** The node's name. */
  readonly name: string
}

/**
 * The subfolders of one open folder.
 *
 * @param props - the folder's `path`, and `current`.
 * @returns their list, or a line that says why there is none.
 */
function Subfolders({ path, current }: Omit<FolderNodeProps, "name">) {
  const t = useT()
  // The table and the tree share the current folder's query, so both need
  // the same retry rule. ra-core's list never retries; react-query's default
  // of three retries here would hold back the list's error message for
  // seconds, with the rows of the previous folder still on screen.
  const { data, error } = useGetList<MediaEntryResponse>(
    MEDIA_RESOURCE,
    folderQuery(path),
    { retry: false }
  )
  const folders = data?.filter(({ kind }) => kind === "folder")
  if (folders === undefined || folders.length === 0) {
    const message = error ? "media.tree.failed" : "media.tree.empty"
    return folders === undefined && !error ? null : (
      <p className="ml-9 text-sm text-muted-foreground">{t(message)}</p>
    )
  }
  return (
    <ul className="ml-4">
      {folders.map(({ id, name }) => (
        <FolderNode key={id} path={id} name={name} current={current} />
      ))}
    </ul>
  )
}

/**
 * One folder: the button that opens it, its link, and its open subfolders.
 *
 * @param props - see {@link FolderNodeProps}.
 * @returns the list item.
 */
function FolderNode({ path, name, current }: FolderNodeProps) {
  const t = useT()
  // What the user chose; until then the current folder and its ancestors
  // are open.
  const [chosen, setChosen] = useState<boolean>()
  const open = chosen ?? `${current}/`.startsWith(`${path}/`)
  const Chevron = open ? ChevronDown : ChevronRight
  return (
    <li>
      <div className="flex items-center gap-1">
        <Button
          type="button"
          variant="ghost"
          size="icon-sm"
          aria-expanded={open}
          aria-label={t("media.tree.toggle", { name })}
          onClick={() => setChosen(!open)}
        >
          <Chevron aria-hidden />
        </Button>
        <Link
          to={folderSearch(path)}
          aria-current={path === current ? "page" : undefined}
          className="break-all hover:underline aria-[current=page]:font-semibold"
        >
          {name}
        </Link>
      </div>
      {open ? <Subfolders path={path} current={current} /> : null}
    </li>
  )
}

/**
 * The tree from `uploads/` down.
 *
 * @param props - see {@link FolderTreeProps}.
 * @returns the navigation landmark.
 */
export function FolderTree({ current }: FolderTreeProps) {
  const t = useT()
  return (
    <nav aria-label={t("media.tree.label")}>
      <ul>
        <FolderNode path={UPLOADS} name={UPLOADS} current={current} />
      </ul>
    </nav>
  )
}
