/**
 * Where an entry of the activity log leads (ADR 0011 §8): to its record, or
 * to the record's entry in the trash, or, once the record is deleted for good,
 * to the entry that says so; and to what its revision changed, in the history
 * panel of the record's edit page.
 *
 * A link shows only to an account that may open its page (ADR 0007 §7); the
 * others read the same text without it. The question is asked without the
 * record, which the log does not have.
 *
 * An entry about an item of the media trash (`media_delete`,
 * `media_restore`, `media_purge`) names the item by its trash id, so it
 * leads to the item's row in the global trash while it is there, and to its
 * `media_purge` entry once it is gone; it shows the path, as every media
 * entry does (ADR 0111 §2).
 */
import { LinkBase, useCreatePath, useResourceDefinitions } from "ra-core"
import type { ReactNode } from "react"

import { ResourceAccessGate } from "@/auth/access-buttons"
import type { AccessAction } from "@/bindings/AccessAction"
import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import { useT } from "@/i18n/keys"
import { revisionSearch } from "@/resources/history/linked-revision"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"
import { filterSearch } from "@/resources/list-link"
import { TRASH_RESOURCE } from "@/resources/trash/global-trash-handlers"
import { recordLabel } from "@/resources/record-label"
import { TruncatedText } from "@/resources/TruncatedTextField"

import { ACTIVITY_FILTERS, ACTIVITY_RESOURCE } from "./activity-handlers"

/**
 * The action of a record's permanent delete: an item of the media trash has
 * its own.
 *
 * @param type - the entry's `entity_type`.
 * @returns the action that the log's filter names.
 */
export function purgeActionOf(type: string): "purge" | "media_purge" {
  return type === MEDIA_RESOURCE ? "media_purge" : "purge"
}

/** Props of the links: the entry of the row. */
export interface EntryProps {
  /** The entry. */
  readonly entry: LogEntryResponse
}

/** A page that an entry leads to. */
interface LinkTarget {
  /** The page's ra-core resource. */
  readonly resource: string
  /** What the account must be allowed to do there. */
  readonly action: AccessAction
  /** The page's address. */
  readonly to: string
}

/**
 * Renders a text as a link for an account that may open the page.
 *
 * @param props - `target`: the page; none for a text that leads nowhere;
 *   `children`: the text.
 * @returns the link, or the text.
 */
function GatedLink({
  target,
  children,
}: {
  readonly target: LinkTarget | undefined
  readonly children: ReactNode
}) {
  if (target === undefined) {
    return children
  }
  return (
    <ResourceAccessGate
      action={target.action}
      resource={target.resource}
      otherwise={children}
    >
      <LinkBase to={target.to} className="underline underline-offset-4">
        {children}
      </LinkBase>
    </ResourceAccessGate>
  )
}

/**
 * Finds where the record of an entry is.
 *
 * @returns a function that gives the page of an entry's record, or
 *   `undefined` for an entry without one: a media file, a whole table, a type
 *   without a page, and the entry of the permanent delete itself.
 */
function useRecordTarget(): (
  entry: LogEntryResponse
) => LinkTarget | undefined {
  const definitions = useResourceDefinitions()
  const createPath = useCreatePath()
  const list = (resource: string, filter: Record<string, string | number>) => ({
    resource,
    action: "list" as const,
    to: `${createPath({ resource, type: "list" })}${filterSearch(filter)}`,
  })
  return ({ entity_type: type, entity_id: id, record_state, action }) => {
    if (type === null || id === null) {
      return undefined
    }
    if (record_state === "trashed") {
      return list(TRASH_RESOURCE, { resource: type, id })
    }
    if (record_state === "purged") {
      const purge = purgeActionOf(type)
      return action === purge
        ? undefined
        : list(ACTIVITY_RESOURCE, {
            [ACTIVITY_FILTERS.entityType]: type,
            [ACTIVITY_FILTERS.entityId]: id,
            [ACTIVITY_FILTERS.action]: purge,
          })
    }
    const { hasEdit, hasShow } = definitions[type] ?? {}
    const page = hasEdit ? "edit" : hasShow ? "show" : undefined
    return (
      page && {
        resource: type,
        action: page,
        to: createPath({ resource: type, type: page, id }),
      }
    )
  }
}

/**
 * What an entry is about: the record's label at the time, or its id for
 * people, whose names the log does not hold, or the path of a media file,
 * also of an item of the media trash. A canteen day's label, its day, is
 * shown as `2026. 09. 01.` (`recordLabel`; research: DECISIONS R66 (D304)).
 *
 * @param props - see {@link EntryProps}.
 * @returns the text, linked when its record has a page; nothing for an entry
 *   about a whole table.
 */
export function EntrySubject({ entry }: EntryProps) {
  const t = useT()
  const recordTarget = useRecordTarget()
  const { entity_type, entity_id, label, old_path, new_path } = entry
  const path =
    old_path !== null && new_path !== null && old_path !== new_path
      ? t("activity.moved", { from: old_path, to: new_path })
      : (new_path ?? old_path)
  if (entity_id === null) {
    return path
  }
  return (
    <GatedLink target={recordTarget(entry)}>
      {label !== null ? (
        <TruncatedText text={recordLabel(entity_type, label)} />
      ) : (
        (path ?? `#${entity_id}`)
      )}
    </GatedLink>
  )
}

/**
 * The revision that an entry wrote, linked to what it changed. The first
 * revision changed nothing, and a record in the trash has no history page.
 *
 * @param props - see {@link EntryProps}.
 * @returns the revision's number, or nothing.
 */
export function EntryRevision({ entry }: EntryProps) {
  const t = useT()
  const target = useRecordTarget()(entry)
  const { revision_no, record_state } = entry
  if (revision_no === null) {
    return null
  }
  const text = t("history.revision", { number: revision_no })
  if (
    target?.action !== "edit" ||
    record_state !== "live" ||
    revision_no === 1
  ) {
    return text
  }
  return (
    // The panel asks for `history`, its page for `edit`.
    <ResourceAccessGate
      action="history"
      resource={target.resource}
      otherwise={text}
    >
      <GatedLink
        target={{ ...target, to: `${target.to}${revisionSearch(revision_no)}` }}
      >
        {text}
      </GatedLink>
    </ResourceAccessGate>
  )
}
