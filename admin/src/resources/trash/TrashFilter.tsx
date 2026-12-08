/**
 * The „Lomtár” filter of a resource's list (parity NEW-05; ADR 0011 §8).
 */
import { ResourceAccessGate } from "@/auth/access-buttons"
import { ToggleFilter, type ToggleFilterProps } from "@/resources/ToggleFilter"

/**
 * „Lomtár”: lists the records in the trash while it is pressed
 * (`trashed=true`), and the live ones when it is not. An element of a list's
 * `filters`, with `source={TRASH_PARAM}`; the list shows its rows in a
 * `TrashDataTable`.
 *
 * @param props - `source`, and `alwaysOn`, which the kit's filter form reads
 *   from the element.
 * @returns the button, or nothing for an account that may not restore
 *   records of the resource, which the server does not show the trash to.
 */
export function TrashFilter(
  props: Pick<ToggleFilterProps, "source" | "alwaysOn">
) {
  return (
    <ResourceAccessGate action="restore">
      <ToggleFilter {...props} value label="trash.name" />
    </ResourceAccessGate>
  )
}
