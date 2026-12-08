/**
 * The name of a record in the trash's questions and notices.
 */
import { useGetRecordRepresentation, type RaRecord } from "ra-core"

/**
 * A record's name as text, from the resource's `recordRepresentation`.
 *
 * @param resource - the ra-core resource.
 * @param record - the record.
 * @returns the name, or `#<id>` for a resource that represents its records
 *   with an element, which cannot stand inside a sentence.
 */
export function useRecordName(resource: string, record: RaRecord): string {
  const representation = useGetRecordRepresentation(resource)(record)
  return typeof representation === "string" ? representation : `#${record.id}`
}
