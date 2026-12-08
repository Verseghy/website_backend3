/**
 * Where the images and embeds of a pasted or dropped slice go when the
 * place is no place for media (editor.md §5.3, §4.2).
 *
 * Media live at the top level only. Pasted into a table cell, list item,
 * quote or heading, a slice that holds media would be fitted in by
 * ProseMirror, which cuts the table, list or quote in two around it. So the
 * paste extension takes the media out of the slice, inserts the rest where
 * it was pasted, and puts the media, in their order, after the top-level
 * block around that place. Between top-level blocks and in a top-level
 * paragraph (`isMediaPlace`) ProseMirror's own insertion is right, and these
 * functions return `null`.
 *
 * A drag inside the editor that carries text and media follows the same rule
 * (editor.md §5.4; research: DECISIONS R41, D187). A drag of media alone is
 * ProseMirror's: it puts them beside the block, where its drop cursor shows.
 *
 * Everything happens in one transaction, so one undo takes the whole paste
 * back. It does not carry the `uiEvent` meta of a paste or drop: TipTap's
 * paste rules run on that meta over everything between the first and the
 * last change (@tiptap/core@3.32.0:src/PasteRule.ts), which here is also the
 * untouched text between the place and the end of the block, and would
 * rewrite `**x**` in the other cells of the table. `preventAutolink` then
 * keeps Link's autolink away, which otherwise skips a paste by that meta.
 */
import type { Node as ProseMirrorNode, ResolvedPos } from "@tiptap/pm/model"
import { Fragment, Slice } from "@tiptap/pm/model"
import type { EditorState, Transaction } from "@tiptap/pm/state"
import { Selection } from "@tiptap/pm/state"
import { cellAround, handlePaste as pasteIntoTable } from "@tiptap/pm/tables"
import { dropPoint } from "@tiptap/pm/transform"
import type { EditorView } from "@tiptap/pm/view"

import type { MovedMedia, PastedMedia } from "../paste/paste-context"
import { canPlaceMedia, isMediaPlace } from "./embed-frame"
import { PADLET_EMBED_NODE } from "./padlet-embed"
import { MEDIA_GROUP } from "./site-document"
import { SITE_IMAGE_NODE } from "./site-image"
import { YOUTUBE_EMBED_NODE } from "./youtube-embed"

/** The report's name of each media node. */
const MEDIA_KINDS: Readonly<Record<string, PastedMedia>> = {
  [SITE_IMAGE_NODE]: "image",
  [YOUTUBE_EMBED_NODE]: "youtube",
  [PADLET_EMBED_NODE]: "padlet",
}

/** The tag of each node that media cannot go into; a heading's has its level. */
const PLACE_TAGS: Readonly<Record<string, string>> = {
  tableCell: "td",
  tableHeader: "th",
  listItem: "li",
  blockquote: "blockquote",
}

/** A paste or drop that the caller carries out instead of ProseMirror. */
export interface PlacedMedia {
  /** The whole insertion; the caller dispatches it. */
  readonly tr: Transaction
  /**
   * The media placed after a block, for the paste report: `from` is what
   * they were pasted into. Empty when a drag was dropped on itself.
   */
  readonly moved: readonly MovedMedia[]
}

/**
 * Where a dropped slice comes from: `outside` this editor, or a drag inside
 * it that will `move` or `copy` the selection.
 */
export type DropOrigin = "outside" | "move" | "copy"

/** A slice taken apart by {@link splitMedia}. */
export interface SplitSlice {
  /** The slice's images and embeds, in order. */
  readonly media: readonly ProseMirrorNode[]
  /** Everything else; `Slice.empty` when there is nothing else. */
  readonly rest: Slice
}

/**
 * Takes the images and embeds out of a slice. They are at its top level:
 * the schema allows them nowhere else, and step 11a of the paste filter
 * puts them there.
 *
 * Where media were the slice's first or last node, the rest is opened at
 * that end as prosemirror-view opens pasted HTML, up to an isolating node,
 * so its text joins the paragraph it is pasted into.
 *
 * @param slice - the pasted or dropped slice.
 * @returns the media and the rest.
 */
export function splitMedia(slice: Slice): SplitSlice {
  const media: ProseMirrorNode[] = []
  const others: ProseMirrorNode[] = []
  slice.content.forEach((node) => {
    ;(node.type.isInGroup(MEDIA_GROUP) ? media : others).push(node)
  })
  if (media.length === 0) {
    return { media, rest: slice }
  }
  if (others.length === 0) {
    return { media, rest: Slice.empty }
  }
  const open = Slice.maxOpen(Fragment.from(others), false)
  return {
    media,
    rest: new Slice(
      open.content,
      slice.content.firstChild === media[0] ? open.openStart : slice.openStart,
      slice.content.lastChild === media[media.length - 1]
        ? open.openEnd
        : slice.openEnd
    ),
  }
}

/**
 * Where media go that cannot go to a position: after the top-level block
 * around it.
 *
 * @param $pos - a position in the document.
 * @returns the position after that block, or `$pos` itself between blocks.
 */
export function afterTopLevelBlock($pos: ResolvedPos): number {
  return $pos.depth === 0 ? $pos.pos : $pos.after(1)
}

/** The tag of the innermost element around a position that holds no media. */
function placeTag($pos: ResolvedPos): string {
  for (let depth = $pos.depth; depth > 0; depth -= 1) {
    const { type, attrs } = $pos.node(depth)
    if (type.name === "heading") {
      return `h${attrs.level}`
    }
    if (Object.hasOwn(PLACE_TAGS, type.name)) {
      return PLACE_TAGS[type.name]
    }
  }
  return "text"
}

/** The only node of a closed slice, which ProseMirror inserts as a node. */
function singleNode(slice: Slice): ProseMirrorNode | null {
  return slice.openStart === 0 &&
    slice.openEnd === 0 &&
    slice.content.childCount === 1
    ? slice.content.firstChild
    : null
}

/** Adds the media after the block that ended at `end` before `tr`'s steps. */
function placeAfter(
  tr: Transaction,
  end: number,
  media: readonly ProseMirrorNode[],
  $place: ResolvedPos
): PlacedMedia {
  const $end = tr.doc.resolve(tr.mapping.map(end, 1))
  tr.insert(afterTopLevelBlock($end), media)
  const from = placeTag($place)
  return {
    tr: tr.setMeta("preventAutolink", true),
    moved: media.map(({ type }) => ({ media: MEDIA_KINDS[type.name], from })),
  }
}

/**
 * The selection replaced by the part of a slice that is no media. Pasted
 * table cells, and a paste over selected cells, go through
 * prosemirror-tables' own paste handler, as they do without media.
 */
function replaceSelection(
  state: EditorState,
  event: ClipboardEvent,
  rest: Slice
): Transaction {
  if (rest.size === 0) {
    return state.tr.deleteSelection()
  }
  // The handler reads the view's `state` and calls its `dispatch`, nothing
  // else (prosemirror-tables@1.8.5:src/input.ts), so this keeps its
  // transaction for the media to join.
  let cells: Transaction | null = null
  const view = {
    state,
    dispatch: (tr: Transaction) => {
      cells = tr
    },
  } as unknown as EditorView
  if (pasteIntoTable(view, event, rest) && cells !== null) {
    return cells
  }
  const node = singleNode(rest)
  return node === null
    ? state.tr.replaceSelection(rest)
    : state.tr.replaceSelectionWith(node, false)
}

/**
 * Pastes a slice whose media cannot go where it is pasted: one end of the
 * selection is in a table cell, list item, quote or heading.
 *
 * @param state - the editor's state; its selection is replaced.
 * @param event - the paste.
 * @param slice - the pasted slice.
 * @returns the insertion, with the media after the top-level block in which
 *   the selection ends, or `null` when the slice has no media or they may
 *   go into the selection.
 */
export function pasteMediaAfterBlock(
  state: EditorState,
  event: ClipboardEvent,
  slice: Slice
): PlacedMedia | null {
  const { selection } = state
  const { media, rest } = splitMedia(slice)
  if (media.length === 0 || canPlaceMedia(selection)) {
    return null
  }
  const { $from, $to } = selection
  const tr = replaceSelection(state, event, rest)
    .setMeta("paste", true)
    .scrollIntoView()
  return placeAfter(
    tr,
    afterTopLevelBlock($to),
    media,
    isMediaPlace($from) ? $to : $from
  )
}

/**
 * Drops a slice whose media cannot go where it is dropped.
 *
 * @param state - the editor's state; a drag inside the editor drags its
 *   selection.
 * @param pos - the drop's position in the document.
 * @param slice - the dropped slice.
 * @param origin - where the slice comes from.
 * @returns the insertion, with the media after the top-level block around
 *   `pos`, or `null` when ProseMirror's own drop is right: the slice has no
 *   media, they may go there, or a drag inside the editor carries nothing
 *   else. A moved selection that is dropped on itself changes nothing.
 */
export function dropMediaAfterBlock(
  state: EditorState,
  pos: number,
  slice: Slice,
  origin: DropOrigin = "outside"
): PlacedMedia | null {
  const { media, rest } = splitMedia(slice)
  if (media.length === 0 || (origin !== "outside" && rest.size === 0)) {
    return null
  }
  const { selection, tr } = state
  if (origin === "move" && selection.from <= pos && pos <= selection.to) {
    // ProseMirror takes the selection out and puts it back. With media in it
    // that throws when it starts in a table cell, and this rule would take
    // the media out of a selection that the staff member did not move.
    return { tr, moved: [] }
  }
  const $pos = state.doc.resolve(pos)
  if (origin === "move") {
    tr.deleteSelection()
  }
  // A moved selection that ends in the block of the drop joins the rest of
  // that block to the one it starts in, so the place can change:
  // - to a top-level paragraph, which media may split;
  // - from a top-level paragraph to the end of a heading, list or quote.
  //   ProseMirror's own drop puts the media after it and cuts nothing;
  // - from a top-level paragraph to a table cell. There ProseMirror's own
  //   drop throws, or loses the media and the text after them.
  const $place = tr.doc.resolve(tr.mapping.map(pos))
  if (
    isMediaPlace($place) ||
    (isMediaPlace($pos) && cellAround($place) === null)
  ) {
    return null
  }
  if (rest.size > 0) {
    // As prosemirror-view's own drop (prosemirror-view@1.42.7:src/input.ts):
    // the place is found before the selection goes.
    const target = dropPoint(state.doc, pos, rest) ?? pos
    const at = tr.mapping.map(target)
    const node = singleNode(rest)
    if (node === null) {
      tr.replaceRange(at, at, rest)
    } else {
      tr.replaceRangeWith(at, at, node)
    }
    tr.setSelection(Selection.near(tr.doc.resolve(tr.mapping.map(target)), -1))
  }
  return placeAfter(tr, afterTopLevelBlock($pos), media, $place)
}
