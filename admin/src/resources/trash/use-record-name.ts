/**
 * The name of a record in the trash's questions and notices.
 */
import { useGetRecordRepresentation, type RaRecord } from "ra-core"

/**
 * A record's name as text.
 *
 * @param represent - ra-core's `useGetRecordRepresentation` of the resource.
 * @param record - the record.
 * @returns the name, or `#<id>` for a resource that represents its records
 *   with an element, which cannot stand inside a sentence.
 */
export function recordName(
  represent: ReturnType<typeof useGetRecordRepresentation>,
  record: RaRecord
): string {
  const representation = represent(record)
  return typeof representation === "string" ? representation : `#${record.id}`
}

/**
 * The name of one record, from the resource's `recordRepresentation`.
 *
 * @param resource - the ra-core resource.
 * @param record - the record.
 * @returns as {@link recordName}.
 */
export function useRecordName(resource: string, record: RaRecord): string {
  return recordName(useGetRecordRepresentation(resource), record)
}
