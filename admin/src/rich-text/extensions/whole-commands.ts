/**
 * Commands that change the document only when they can do their whole work
 * (editor.md §4.3 row 15).
 *
 * TipTap runs a command on a transaction and dispatches it whatever the
 * command answered, so one that gives up halfway leaves what it had done by
 * then. Three of the commands behind the site's keys and buttons can:
 *
 * - `toggleList` makes plain paragraphs of the selected blocks
 *   (`clearNodes`) when they cannot stand in a list as they are, a heading
 *   for example, and then makes the list of them. An image or an embed in the
 *   selection, or a rule or a table at its start, can stand in no list or not
 *   begin one, so there was no list, and the headings, lists and quotes were
 *   gone all the same: Mod-Shift-8 over a whole body with one image did it.
 * - `setNode`, behind the toggle of a heading and Mod-Alt-0, does the same
 *   before it makes text blocks. A selected rule has no text to change, so
 *   Mod-Alt-2 on the rule of a quote made no heading and took the quote apart.
 *   So did a cursor in an item of an inner list with a rule after its text: no
 *   heading, and the lists were taken apart.
 * - `liftListItem`, behind Shift-Tab, Backspace at the start of an item and
 *   the list button that is on, hangs the later items of an inner list under
 *   the last selected one and then finds that this one cannot leave the list,
 *   because a block follows the list that no item can begin with, another list
 *   for example. So the items below went one level in, and the one with the
 *   cursor stayed.
 *
 * {@link WholeCommands} overrides the three, so every button and shortcut that
 * uses them is covered. {@link wholeOrNothing} is the guard itself, also for a
 * chain of our own (Tab in a table, `site-table.ts`).
 *
 * The guard first runs the command on a copy of the state. It does not ask
 * `can()`, which answers no where the command works: `can()` changes nothing,
 * so the second step of `toggleList` there still finds the heading that the
 * first one would have made a paragraph.
 */
import type { Command, RawCommands } from "@tiptap/core"
import { CommandManager, commands, Extension, getNodeType } from "@tiptap/core"
import type { NodeType } from "@tiptap/pm/model"
import type { Transaction } from "@tiptap/pm/state"
import { EditorState } from "@tiptap/pm/state"

/** Whether a transaction did a command's work, whatever its steps answered. */
type IsDone = (tr: Transaction) => boolean

/**
 * Guards a command: it does its whole work, or it changes nothing, neither
 * the document nor the selection, and so leaves no undo step.
 *
 * @param command - the command. It runs twice when it succeeds, so it must do
 *   the same each time and change nothing but its transaction.
 * @param isDone - a second opinion on a command that answered `false`: `true`
 *   when its transaction holds the asked change all the same. Default: the
 *   command's own answer counts.
 * @returns the command, which answers whether the work was done. For `can()`,
 *   which changes nothing, the command answers as before.
 */
export function wholeOrNothing(
  command: Command,
  isDone: IsDone = () => false
): Command {
  return (props) => {
    if (!props.dispatch) {
      return command(props)
    }
    const { editor, tr } = props
    // From the transaction, not from the editor: in a chain, the steps before
    // this one are in it already. The plugins are left out, as TipTap does for
    // its typing rules: a command of the schema reads none of them.
    const state = EditorState.create({
      doc: tr.doc,
      selection: tr.selection,
      storedMarks: tr.storedMarks,
    })
    const trial = state.tr
    const answer = command(
      new CommandManager({ editor, state }).buildProps(trial)
    )
    if (!answer && !isDone(trial)) {
      return false
    }
    command(props)
    return true
  }
}

/**
 * Whether a transaction left only text blocks of one type in its selection,
 * and changed something to get there. `setNode` needs it: to make a paragraph
 * of a list item, `clearNodes` alone does the work, and the step after it
 * then answers `false`, because it finds a paragraph.
 *
 * @param type - the text block's type.
 * @returns the check, `false` for a selection without a text block.
 */
function madeOnly(type: NodeType): IsDone {
  return (tr) => {
    let found = false
    let others = false
    for (const { $from, $to } of tr.selection.ranges) {
      tr.doc.nodesBetween($from.pos, $to.pos, (node) => {
        if (node.isTextblock) {
          found = true
          others ||= node.type !== type
        }
      })
    }
    return tr.docChanged && found && !others
  }
}

/** The three commands of TipTap that can give up halfway, guarded. */
export const WholeCommands = Extension.create({
  name: "wholeCommands",

  addCommands() {
    return {
      toggleList: (...args) => wholeOrNothing(commands.toggleList(...args)),
      setNode: (typeOrName, attributes) => (props) =>
        wholeOrNothing(
          commands.setNode(typeOrName, attributes),
          madeOnly(getNodeType(typeOrName, props.state.schema))
        )(props),
      liftListItem: (...args) => wholeOrNothing(commands.liftListItem(...args)),
    } satisfies Partial<RawCommands>
  },
})
