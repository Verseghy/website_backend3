/**
 * The line that says where a menu item's move to another parent took it, as
 * „Tevékenységnapló” and the item's „Előzmények” show it (ADR 0098;
 * research: DECISIONS R63 (D285)): „Áthelyezve: Rólunk → felső szint”.
 *
 * The server sends the two parents only on that entry (`parent_change`), each
 * with its name now, or its last one once it is in the trash or deleted for
 * good, and `null` for the top level; a move among the siblings, and every
 * other entry, sends `null` and shows nothing here. A parent whose name the
 * server no longer knows is shown by its id, `#12`, as the log shows a record
 * without a label (`EntrySubject` of `../activity/entry-links.tsx`).
 */
import type { MenuParentResponse } from "@/bindings/MenuParentResponse"
import type { ParentChangeResponse } from "@/bindings/ParentChangeResponse"
import { useT } from "@/i18n/keys"

/**
 * How one side of a move reads.
 *
 * @param parent - the parent as the server sent it; `null` for the top level.
 * @param topLevel - the words for the top level, `activity.top_level`.
 * @returns the parent's name, `#<id>` when it has none, or `topLevel`.
 */
export function parentName(
  parent: MenuParentResponse | null,
  topLevel: string
): string {
  if (parent === null) {
    return topLevel
  }
  return parent.name ?? `#${String(parent.id)}`
}

/**
 * The line of a move to another parent.
 *
 * @param props - `change`: the entry's `parent_change`.
 * @returns the line, or nothing for an entry without a parent change.
 */
export function ParentChangeText({
  change,
}: {
  readonly change: ParentChangeResponse | null
}) {
  const t = useT()
  if (change === null) {
    return null
  }
  const topLevel = t("activity.top_level")
  return t("activity.parent_change", {
    from: parentName(change.old_parent, topLevel),
    to: parentName(change.new_parent, topLevel),
  })
}
