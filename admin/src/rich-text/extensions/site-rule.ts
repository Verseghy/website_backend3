/**
 * The site schema's horizontal rule (editor.md §4.3 row 1e).
 *
 * TipTap's own, but for its command while cells of a table are selected. Stock
 * deletes the text of the cell in which the selection ends and puts the rule
 * there. Here the command changes nothing then, and `can()` says no, so the
 * toolbar's button is off: nobody should lose the text of a table by accident,
 * as with a new table (`insertTable` in `site-table.ts`; research: DECISIONS
 * R98 (D463)). A rule gets into a cell from a cursor or a selected text in it.
 */
import type { RawCommands } from "@tiptap/core"
import { HorizontalRule } from "@tiptap/extension-horizontal-rule"

import { hasSelectedCells } from "./site-table"

/** The rule node, replacing StarterKit's (whose `horizontalRule` is `false`). */
export const SiteRule = HorizontalRule.extend({
  addCommands() {
    const stock = this.parent?.() as Pick<RawCommands, "setHorizontalRule">
    return {
      setHorizontalRule: () => (props) =>
        !hasSelectedCells(props.tr.selection) &&
        stock.setHorizontalRule()(props),
    }
  },
})
