/**
 * The notice that the server changed the body of a save (the drift canary,
 * ADR 0013 §5, editor.md §7.7; parity EDIT-01, POS-C10).
 *
 * Why it exists: the editor writes only bodies that the server's sanitiser
 * leaves as they are, so this never happens while the two agree. When it
 * does, the save is stored without a part of the text or with another look,
 * and the body editor shows the stored body in place of what was typed. The
 * person has to hear of every such save, and what to look for.
 *
 * - **It belongs to the save.** {@link BodyChangesNotices} stands in the
 *   signed-in layout and shows one notice for each save that the update
 *   handler reports (`src/data-provider/body-changes.ts`), with the name of
 *   the record: after „Mentés és vissza” the form is gone, and the next record
 *   may be open. Another save, another person's version or a loaded revision
 *   neither shows nor closes one.
 * - **It says what changed in words**, one phrase for each rule of the server
 *   (`editor.changed.rules`), at most four of them and the number of the
 *   others (`body-changes-summary.ts`), or only that the body was changed
 *   when no rule counted it. It never shows a piece of the body:
 *   the server's names of elements and attributes come from what was sent.
 * - **It waits to be read.** It holds up nothing and stays until it is closed,
 *   at the top of the screen, as the refusals of the trash do
 *   (`LASTING_NOTICE`), and a screen reader reads it out, as every notice.
 */
import { useEffect } from "react"
import { toast } from "sonner"

import { onBodyChanges, type BodyChanges } from "@/data-provider/body-changes"
import { useT } from "@/i18n/keys"

import {
  summarizeBodyChanges,
  type BodyChangesSummary,
} from "./body-changes-summary"
import { LASTING_NOTICE, ScrollingText } from "./trash/refusal-notice"
import { useRecordName } from "./trash/use-record-name"

/** Props of {@link BodyChangesNotice}. */
interface BodyChangesNoticeProps {
  /** The save that the server changed. */
  readonly saved: BodyChanges
  /** What the notice says of it. */
  readonly summary: BodyChangesSummary
}

/**
 * The content of one notice.
 *
 * @param props - see {@link BodyChangesNoticeProps}.
 * @returns what happened to which record, the changes as a list when a rule
 *   counted one, and what to do.
 */
function BodyChangesNotice({ saved, summary }: BodyChangesNoticeProps) {
  const t = useT()
  const name = useRecordName(saved.resource, saved.record)
  const counted = summary.named.length > 0 || summary.others > 0
  return (
    <ScrollingText>
      <p>{t("editor.changed.title", { name })}</p>
      {counted ? (
        <ul className="my-1 list-disc pl-5">
          {summary.named.map(({ rule, count }) => (
            <li key={rule}>{t(`editor.changed.rules.${rule}`, { count })}</li>
          ))}
          {summary.others === 0 ? null : (
            <li>
              {t(
                summary.named.length === 0
                  ? "editor.changed.unnamed"
                  : "editor.changed.others",
                { count: summary.others }
              )}
            </li>
          )}
        </ul>
      ) : null}
      <p>{t("editor.changed.check")}</p>
    </ScrollingText>
  )
}

/**
 * Shows a notice for every save of this page whose body the server changed,
 * for as long as it is mounted.
 *
 * @returns nothing: the notices are sonner's, which the layout shows.
 */
export function BodyChangesNotices() {
  useEffect(
    () =>
      onBodyChanges((saved) => {
        // Sonner's own toast: `notify` takes no position.
        toast.warning(
          <BodyChangesNotice
            saved={saved}
            summary={summarizeBodyChanges(saved.changes)}
          />,
          LASTING_NOTICE
        )
      }),
    []
  )
  return null
}
