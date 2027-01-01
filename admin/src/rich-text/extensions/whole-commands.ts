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
 * The guard first runs the command on a copy of the state, and `can()` gets its
 * answer from the same run. So the toolbar's buttons for the lists and the
 * headings are open exactly where they have an effect (research: DECISIONS R97
 * (D458)). TipTap's own answer to `can()` differs from what the command does,
 * because nothing is changed for it: the second step of `toggleList` still
 * finds the heading that the first one would have made a paragraph, so the
 * answer was no where the command works, and `liftListItem` does not come to
 * the step that fails, so it was yes where the command gives up.
 *
 * A list over a text with an image in it stays impossible, by the maintainer's
 * decision (research: DECISIONS R97 (D459)): nothing happens, and the buttons
 * are off.
 *
 * {@link answeredByTrial} gives `can()` the same answer for a command that needs
 * no guard, because it changes nothing when it gives up, but that says yes to
 * `can()` without looking: the deletes of a table's rows and columns
 * (`site-table.ts`) and the alignment buttons (`site-text-align.ts`).
 */
import type { Command, CommandProps, RawCommands } from "@tiptap/core"
import { CommandManager, commands, Extension, getNodeType } from "@tiptap/core"
import type { NodeType } from "@tiptap/pm/model"
import type { Transaction } from "@tiptap/pm/state"
import { EditorState } from "@tiptap/pm/state"

import type { Selected } from "./thin-selection"
import { thinSelection } from "./thin-selection"

/** Whether a transaction did a command's work, whatever its steps answered. */
type IsDone = (tr: Transaction) => boolean

/**
 * Runs a command on a copy of a state, which changes nothing.
 *
 * @param command - the command.
 * @param props - what the command was called with.
 * @param on - the document and the selection to run it on.
 * @returns the command's answer, and its transaction.
 */
function tryCommand(
  command: Command,
  { editor, tr }: CommandProps,
  { doc, selection }: Selected
) {
  // The plugins are left out, as TipTap does for its typing rules: a command of
  // the schema reads none of them.
  const state = EditorState.create({
    doc,
    selection,
    storedMarks: tr.storedMarks,
  })
  const trial = state.tr
  const answer = command(
    new CommandManager({ editor, state }).buildProps(trial)
  )
  return { answer, trial }
}

/**
 * Guards a command: it does its whole work, or it changes nothing, neither
 * the document nor the selection, and so leaves no undo step.
 *
 * @param command - the command. It runs twice when it succeeds, so it must do
 *   the same each time and change nothing but its transaction. If `can()` is
 *   asked about it, it must also fit `thinSelection`, on which it is tried
 *   then.
 * @param isDone - a second opinion on a command that answered `false`: `true`
 *   when its transaction holds the asked change all the same. Default: the
 *   command's own answer counts.
 * @returns the command, which answers whether the work was done, and for
 *   `can()` whether it would be and the document would differ after it.
 */
export function wholeOrNothing(
  command: Command,
  isDone: IsDone = () => false
): Command {
  return (props) => {
    const { tr, dispatch } = props
    // From the transaction, not from the editor: in a chain, the steps before
    // this one are in it already.
    const on = dispatch ? tr : thinSelection(tr.doc, tr.selection)
    const { answer, trial } = tryCommand(command, props, on)
    const works = answer || isDone(trial)
    if (!dispatch) {
      // A bullet list that is selected as a whole is taken apart and made
      // again: the command says yes, and nothing is different.
      return works && !trial.doc.eq(on.doc)
    }
    if (works) {
      command(props)
    }
    return works
  }
}

/**
 * Lets `can()` answer from a trial run of a command whether the document would
 * be different after it.
 *
 * @param command - the command. It changes nothing when it gives up, or it
 *   needs {@link wholeOrNothing}, which gives this answer too.
 * @param smaller - makes the document that the command is tried on:
 *   `thinSelection` for a command that fits it. Default: the document as it is,
 *   which a command needs that counts, a table's rows for example.
 * @returns the command, which runs once when it is not only asked about.
 */
export function answeredByTrial(
  command: Command,
  smaller: typeof thinSelection = (doc, selection) => ({ doc, selection })
): Command {
  return (props) => {
    const { tr, dispatch } = props
    if (dispatch) {
      return command(props)
    }
    const on = smaller(tr.doc, tr.selection)
    const { answer, trial } = tryCommand(command, props, on)
    return answer && !trial.doc.eq(on.doc)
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
