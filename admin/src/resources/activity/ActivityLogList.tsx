/**
 * The „Tevékenységnapló” screen (parity NEW-07; ADR 0011 §8): what was done
 * in the admin, newest first, with the time in Europe/Budapest, who did it,
 * to what, and links to the record and to what changed (`./entry-links.tsx`).
 * A sign-in or another account action also shows the client address it came
 * from (ADR 0050; research: DECISIONS R46 (D200)), and a menu item's move to
 * another parent where it went, in the column of the changed fields
 * (ADR 0098; research: DECISIONS R63 (D285)).
 *
 * The filters are ADR 0011 §8's: who, what type of record, what was done, and
 * the first and the last day. The filter button adds the record's id, which a
 * link to a permanent delete uses too. Such a link's filters are not kept for
 * the next visit (`storeKey`).
 */
import { useQuery } from "@tanstack/react-query"
import {
  useDataProvider,
  useGetResourceLabel,
  useResourceDefinitions,
  useTranslateLabel,
  type SortPayload,
} from "ra-core"

import type { LogEntryResponse } from "@/bindings/LogEntryResponse"
import { DataTable, SelectInput } from "@/components/admin"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { formatInstant } from "@/i18n/dates"
import { hu } from "@/i18n/hu"
import { useT } from "@/i18n/keys"
import { ActorName } from "@/resources/ActorName"
import { DateInput } from "@/resources/DateInput"
import { ParentChangeText } from "@/resources/history/ParentChangeText"
import {
  RecordIdFilter,
  RecordTypeFilter,
  type RecordFilterProps,
} from "@/resources/record-filters"
import { ResourceList } from "@/resources/ResourceList"

import { ACTIVITY_FILTERS, ACTIVITY_RESOURCE } from "./activity-handlers"
import { EntryRevision, EntrySubject, type EntryProps } from "./entry-links"

/** The server's default order (`domain::history::LOG`). */
const ACTIVITY_LIST_SORT: SortPayload = { field: "occurred_at", order: "DESC" }

/** A cell whose text may be long. */
const WRAPPED = "wrap-break-word whitespace-normal"

/**
 * The cell of a client address: an IPv4 address stays on one line, and an IPv6
 * address, which has no place to break at, wraps anywhere instead of pushing
 * the table out of a 1280-pixel window.
 */
const ADDRESS = "min-w-32 wrap-anywhere whitespace-normal"

/** The choices of the action filter; ra-core translates the names. */
const ACTION_CHOICES = Object.keys(hu.activity.action).map((action) => ({
  id: action,
  name: `activity.action.${action}`,
}))

/**
 * The filter by who acted: backend3, the importer, and the accounts that the
 * log names, those no longer in use marked. While the accounts cannot be read,
 * the first two are still there.
 *
 * @param props - see {@link RecordFilterProps}.
 * @returns the select.
 */
function ActorFilter({ source }: RecordFilterProps) {
  const t = useT()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const { data, isPending } = useQuery({
    queryKey: [ACTIVITY_RESOURCE, "getActors"],
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getActors(ACTIVITY_RESOURCE, {
        signal,
      })
      // As in history-queries.ts: a refusal that signed the user out.
      return Array.isArray(data) ? data : []
    },
    retry: false,
  })
  const accounts = (data ?? []).map(({ id, name, active }) => ({
    id: String(id),
    name: active ? name : t("activity.inactive_actor", { name }),
  }))
  return (
    <SelectInput
      source={source}
      choices={[
        ...accounts,
        { id: "system", name: t("history.actor.system") },
        { id: "import", name: t("history.actor.import") },
      ]}
      isPending={isPending}
      translateChoice={false}
      helperText={false}
      className="min-w-48"
    />
  )
}

/** The log's filters: those always in view, and the one the button adds. */
const ACTIVITY_LIST_FILTERS = [
  <ActorFilter
    key={ACTIVITY_FILTERS.actor}
    source={ACTIVITY_FILTERS.actor}
    alwaysOn
  />,
  <RecordTypeFilter
    key={ACTIVITY_FILTERS.entityType}
    source={ACTIVITY_FILTERS.entityType}
    alwaysOn
  />,
  <SelectInput
    key={ACTIVITY_FILTERS.action}
    source={ACTIVITY_FILTERS.action}
    choices={ACTION_CHOICES}
    className="min-w-48"
    alwaysOn
  />,
  <DateInput
    key={ACTIVITY_FILTERS.from}
    source={ACTIVITY_FILTERS.from}
    invalidMessage="errors.invalid_filter"
    filter
    alwaysOn
  />,
  <DateInput
    key={ACTIVITY_FILTERS.until}
    source={ACTIVITY_FILTERS.until}
    invalidMessage="errors.invalid_filter"
    filter
    alwaysOn
  />,
  <RecordIdFilter
    key={ACTIVITY_FILTERS.entityId}
    source={ACTIVITY_FILTERS.entityId}
  />,
]

/**
 * The type of an entry's record. A table that has no screen in this build,
 * which only the importer logs, is shown by its own name.
 *
 * @param props - see {@link EntryProps}.
 * @returns the type's name, in the plural for an entry about a whole table,
 *   or nothing for a media file.
 */
function EntryType({ entry: { entity_type, entity_id } }: EntryProps) {
  const typeName = useGetResourceLabel()
  const definitions = useResourceDefinitions()
  if (entity_type === null || definitions[entity_type] === undefined) {
    return entity_type
  }
  return typeName(entity_type, entity_id === null ? 2 : 1)
}

/**
 * What an entry changed: the names of the fields that an update changed, or
 * where a menu item's move to another parent took it (ADR 0098).
 *
 * @param props - see {@link EntryProps}.
 * @returns the names, or the line of the move; nothing for any other action.
 */
function ChangedFields({ entry }: EntryProps) {
  const translateLabel = useTranslateLabel()
  const { changed_fields, entity_type, parent_change } = entry
  if (parent_change !== null) {
    return <ParentChangeText change={parent_change} />
  }
  return changed_fields
    .map((source) =>
      translateLabel({ source, resource: entity_type ?? undefined })
    )
    .join(", ")
}

/**
 * The list screen of the `activity` resource.
 *
 * @returns the list page.
 */
export function ActivityLogList() {
  const t = useT()
  return (
    <ResourceList<LogEntryResponse>
      sort={ACTIVITY_LIST_SORT}
      filters={ACTIVITY_LIST_FILTERS}
      storeKey={false}
    >
      <DataTable<LogEntryResponse> rowClick={false} bulkActionButtons={false}>
        <DataTable.Col<LogEntryResponse>
          source="occurred_at"
          render={({ occurred_at }) => (
            <time dateTime={occurred_at}>{formatInstant(occurred_at)}</time>
          )}
        />
        <DataTable.Col<LogEntryResponse>
          source="actor"
          disableSort
          cellClassName={WRAPPED}
          render={({ actor }) => <ActorName actor={actor} />}
        />
        <DataTable.Col<LogEntryResponse>
          source="action"
          disableSort
          cellClassName={WRAPPED}
          render={({ action }) => t(`activity.action.${action}`)}
        />
        <DataTable.Col<LogEntryResponse>
          source="entity_type"
          disableSort
          render={(entry) => <EntryType entry={entry} />}
        />
        <DataTable.Col<LogEntryResponse>
          source="label"
          disableSort
          cellClassName={WRAPPED}
          render={(entry) => <EntrySubject entry={entry} />}
        />
        <DataTable.Col<LogEntryResponse>
          source="changed_fields"
          disableSort
          cellClassName={WRAPPED}
          render={(entry) => <ChangedFields entry={entry} />}
        />
        <DataTable.Col<LogEntryResponse>
          source="revision_no"
          disableSort
          render={(entry) => <EntryRevision entry={entry} />}
        />
        {/* Not beside the actor: a failed sign-in's is the system, whose
            address this is not. */}
        <DataTable.Col<LogEntryResponse>
          source="client_address"
          disableSort
          cellClassName={ADDRESS}
          render={({ client_address }) => client_address}
        />
      </DataTable>
    </ResourceList>
  )
}
