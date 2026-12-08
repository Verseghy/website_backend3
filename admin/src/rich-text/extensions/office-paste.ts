/**
 * `OfficePaste`, the site schema's paste extension (editor.md §4.3 row 11,
 * §5.1; ADR 0013 §3).
 *
 * It wires the paste filter into the editor's paste path, at the hooks of
 * editor.md §5.1:
 *
 * - **`handleDOMEvents.paste`** (step 1) stashes the clipboard's types and
 *   its number of files in the extension's storage, and lets ProseMirror go
 *   on. It reads no clipboard data, `text/rtf` least of all.
 * - **`transformPastedHTML`** (step 2), TipTap 3.32's extension-level hook,
 *   which TipTap chains with every other extension's: every HTML paste and
 *   every drop that carries HTML goes through `filterPastedHtml`, the paste
 *   filter with its plain-text fallback (§5.2, §5.5). Its outcome waits in
 *   the extension's storage for the handler below. When the filter falls
 *   back, the error is logged with the detected source.
 * - **`handlePaste` and `handleDrop`** (step 4) apply the file and
 *   placement rules of §5.3 and show the notices:
 *   - the clipboard's files are never inserted. A paste that has nothing
 *     else to insert, or only pictures that the filter removed, is consumed
 *     and changes nothing, the selection included. The empty cells that such
 *     pictures leave behind are nothing to insert either;
 *   - the images and embeds of a slice pasted or dropped into a table cell,
 *     list item, quote or heading go after the top-level block around it
 *     (`media-after-block.ts`), with a notice (`editor.paste.media_below`;
 *     research: DECISIONS R41, D186), because below a long table they can be
 *     off the screen. A drag inside the editor follows the rule when it
 *     carries text too (D187). Every other slice is left to ProseMirror;
 *   - the picture notice (`editor.paste.pictures`) shows once per paste when
 *     the filter removed a picture, or the paste carried files and no HTML.
 *     Excel's picture of the copied range, a file beside its HTML, is
 *     ignored without one;
 *   - the other notices are the fallback's (`editor.paste.fallback`, §5.5),
 *     the YouTube dropped-options notice when the filter dropped a playback
 *     option (D134, §5.2 step 12), and the message of each kind of YouTube
 *     iframe the filter removed because the server refuses its address (a
 *     wrong id, a user-uploads or search list; §4.3 row 9, D129, D132), as
 *     the plain-text route and the lone-URL paste rule show it.
 * - **`clipboardTextParser`**, the plain-text route of ADR 0043 (D128,
 *   §5.1): a paste that has no `text/html` and whose trimmed text is exactly
 *   one `<iframe …></iframe>` with a YouTube or Padlet embed address (for
 *   YouTube `http` too, D136) is parsed in an inert document and goes
 *   through the schema's parse rules like an HTML paste (rule 60), with the
 *   title rule and the dropped-options notice of §4.3 row 9. A YouTube
 *   iframe the server refuses (a wrong id, a user-uploads or search list)
 *   stays text, and staff are told why, as the lone-URL paste rule does.
 *   Anything else stays text, Padlet's `div`-wrapped snippet included, and
 *   so does every paste that ProseMirror marks as plain (Shift held, as in
 *   Ctrl+Shift+V). In a list item, quote, table cell or heading the embed
 *   goes after the block, as above; a lone YouTube link pasted there stays
 *   text (research: DECISIONS R38, D167).
 *
 * Files dropped from disk are not a paste: `image-uploads.ts` takes them.
 */
import { Extension } from "@tiptap/core"
import type { ResolvedPos, Slice } from "@tiptap/pm/model"
import { DOMParser as SchemaParser } from "@tiptap/pm/model"
import { Plugin, PluginKey } from "@tiptap/pm/state"
import type { EditorView } from "@tiptap/pm/view"

import { padletRules, readPadletAddress } from "../padlet-input"
import { isBlankText } from "../paste/block-break"
import type { PasteFilter } from "../paste/normalize-pasted-html"
import type { HandledPasteReport, MovedMedia } from "../paste/paste-context"
import { emptyReportDraft, finishReport } from "../paste/paste-context"
import type { PasteOutcome } from "../paste/paste-filter"
import { filterPastedHtml } from "../paste/paste-filter"
import type { RichTextPolicy } from "../policy"
import {
  embedCodeIframe,
  readYoutubeIframe,
  youtubeRules,
  youtubeTitle,
} from "../youtube-input"
import type { EditorNotice, NotifyEditor } from "./editor-notice"
import type { PlacedMedia } from "./media-after-block"
import { dropMediaAfterBlock, pasteMediaAfterBlock } from "./media-after-block"
import { MEDIA_GROUP } from "./site-document"
import { pasteNotice, YOUTUBE_NOTICES } from "./youtube-embed"

/** The extension's name, and its storage's key. */
export const OFFICE_PASTE_EXTENSION = "officePaste"

/** The notices of the paste extension's own. */
export const PASTE_NOTICES = {
  /** The plain-text fallback (editor.md §5.5). */
  fallback: "editor.paste.fallback",
  /** Pictures or files of the paste were left out (editor.md §5.3). */
  pictures: "editor.paste.pictures",
  /** Images or embeds were placed after the block (editor.md §5.3, §5.4). */
  mediaBelow: "editor.paste.media_below",
} as const satisfies Record<string, EditorNotice>

/**
 * The notices of one paste's outcome, in the order they are shown: the
 * fallback's alone, or the picture notice (§5.3), the dropped-options
 * notice (D134) and then the message of each refused YouTube address (D129,
 * D132).
 *
 * @param outcome - the outcome of `transformPastedHTML`, or `null` when no
 *   HTML was filtered (a text paste, or a paste a plugin before this one
 *   consumed).
 * @returns the notices, none twice; empty when there is nothing to say.
 */
export function outcomeNotices(outcome: PasteOutcome | null): EditorNotice[] {
  if (outcome === null) {
    return []
  }
  if (outcome.kind === "fallback") {
    return [PASTE_NOTICES.fallback]
  }
  const { dropped, pictures } = outcome.report
  const notices: EditorNotice[] = []
  if (pictures.removed > 0) {
    notices.push(PASTE_NOTICES.pictures)
  }
  if (dropped.embedParams.length > 0) {
    notices.push(YOUTUBE_NOTICES.optionsDropped)
  }
  for (const reason of dropped.youtubeRefusals) {
    const notice = pasteNotice({ kind: "refused", reason })
    if (notice !== null && !notices.includes(notice)) {
      notices.push(notice)
    }
  }
  return notices
}

/** What the clipboard of a paste holds besides its data (§5.1 step 1). */
export interface ClipboardStash {
  /** The clipboard's formats, in the browser's order. */
  readonly types: readonly string[]
  /** The number of files on it. */
  readonly fileCount: number
}

/**
 * What a pasted slice has to insert: `nothing`, only `blank` structure
 * (empty paragraphs, list items and cells, whitespace, line breaks), or
 * `content` that shows.
 */
export type SliceContent = "nothing" | "blank" | "content"

/**
 * Reads what a pasted or dropped slice has to insert.
 *
 * @param slice - the slice, as ProseMirror parsed it.
 * @returns its {@link SliceContent}.
 */
export function sliceContent(slice: Slice): SliceContent {
  if (slice.size === 0) {
    return "nothing"
  }
  let shows = false
  slice.content.descendants((node) => {
    shows ||= node.isText
      ? !isBlankText(node.text ?? "")
      : // An image, an embed or a rule.
        node.isLeaf && node.type.name !== "hardBreak"
    return !shows
  })
  return shows ? "content" : "blank"
}

/** What {@link fileRules} decides about one paste. */
export interface FileRules {
  /** The paste has nothing to insert and is consumed, changing nothing. */
  readonly consumed: boolean
  /** Files were left out that staff are told about. */
  readonly notice: boolean
}

/**
 * The file rules of one paste (editor.md §5.3).
 *
 * @param clipboard - the stash of the paste's DOM event, or `null` when
 *   there was none (`view.pasteHTML` called by code).
 * @param outcome - the paste filter's outcome, or `null` for a paste that
 *   took ProseMirror's text path.
 * @param content - what the pasted slice has to insert.
 * @returns whether the paste is consumed: only files or removed pictures
 *   made it up, so inserting the slice would just replace the selection with
 *   nothing, or with the empty table that held the pictures. A blank
 *   slice without a removed picture is inserted: an Excel range of empty
 *   cells, whose picture comes as a file, is a table that staff copied. And
 *   whether the paste's files get the picture notice: the clipboard held no
 *   HTML beside them, or nothing that could be pasted.
 */
export function fileRules(
  clipboard: ClipboardStash | null,
  outcome: PasteOutcome | null,
  content: SliceContent
): FileRules {
  const hasFiles = clipboard !== null && clipboard.fileCount > 0
  const removedPictures =
    outcome?.kind === "filtered" && outcome.report.pictures.removed > 0
  return {
    consumed:
      (content === "nothing" && hasFiles) ||
      (content !== "content" && removedPictures),
    notice:
      hasFiles &&
      (content === "nothing" || !clipboard.types.includes("text/html")),
  }
}

/** What {@link createOfficePaste} is built from. */
export interface OfficePasteOptions {
  /** The content-v1 policy: pass `CONTENT_V1_POLICY` (editor.md §1.2 D6). */
  readonly policy: RichTextPolicy
  /** Shows a notice of the editor to the staff member. */
  readonly notify: NotifyEditor
  /**
   * The parser of the clipboard HTML and of embed code. Default: a
   * `DOMParser` made at the first paste, so a headless schema needs none.
   */
  readonly parser?: DOMParser
  /**
   * The paste filter. Default: `normalizePastedHtml`; the tests replace it
   * with one that throws to check the fallback (editor.md §13.5).
   */
  readonly filter?: PasteFilter
  /**
   * Reports a fallback's error. Default: `console.error`, which the admin's
   * error reporting sees.
   *
   * @param message - what happened, with the detected source.
   * @param error - what the filter threw.
   */
  readonly reportError?: (message: string, error: unknown) => void
}

/** The extension's storage: the paste in progress, and the last one's report. */
export interface OfficePasteStorage {
  /** The clipboard of the paste in progress; `null` between pastes. */
  clipboard: ClipboardStash | null
  /**
   * The outcome of the last `transformPastedHTML`, until `handlePaste` or
   * `handleDrop` shows its notices; `null` between pastes.
   */
  pending: PasteOutcome | null
  /**
   * What the last handled paste or HTML drop removed, kept, moved and
   * ignored (§5.2 step 12); `null` before the first. The tests read it.
   */
  report: HandledPasteReport | null
}

declare module "@tiptap/core" {
  interface Storage {
    officePaste: OfficePasteStorage
  }
}

/**
 * The value that tells prosemirror-view a `clipboardTextParser` declined:
 * its `someProp` takes the first truthy result, and on a falsy one it pastes
 * the text as paragraphs (prosemirror-view@1.42.7:src/clipboard.ts,
 * `parseFromClipboard`). The prop's type says `Slice`, so the falsy value is
 * cast once, here.
 */
const DECLINE = null as unknown as Slice

/**
 * The paste extension.
 *
 * @param options - the policy, the notice callback and the replaceable
 *   dependencies ({@link OfficePasteOptions}).
 * @returns the extension.
 * @throws {TypeError} when the options lack the policy or the notice
 *   callback.
 * @throws {PolicyError} when the policy lacks the YouTube or Padlet rules.
 */
export function createOfficePaste(options: OfficePasteOptions) {
  if (
    typeof options !== "object" ||
    options === null ||
    !options.policy ||
    typeof options.notify !== "function"
  ) {
    throw new TypeError(
      "createOfficePaste: options.policy and options.notify are required; siteExtensions passes both."
    )
  }
  const { policy, notify, filter } = options
  const reportError =
    options.reportError ??
    ((message: string, error: unknown) => console.error(message, error))
  const youtube = youtubeRules(policy)
  const padlet = padletRules(policy)
  let parser: DOMParser | null = options.parser ?? null
  const getParser = () => (parser ??= new DOMParser())

  /**
   * The plain-text route (D128): a slice with the one embed of embed code,
   * or `null` to let ProseMirror paste the text.
   */
  const embedCodeSlice = (
    text: string,
    $context: ResolvedPos,
    plain: boolean,
    view: EditorView
  ): Slice | null => {
    if (plain) {
      return null
    }
    let iframe: Element | null
    try {
      iframe = embedCodeIframe(text, getParser())
    } catch {
      return null
    }
    if (iframe === null) {
      return null
    }
    const reading = readYoutubeIframe(iframe, youtube)
    if (reading.kind === "refused") {
      const notice = pasteNotice(reading)
      if (notice !== null) {
        notify(notice)
      }
      return null
    }
    if (
      reading.kind === "none" &&
      readPadletAddress(iframe.getAttribute("src") ?? "", padlet) === null
    ) {
      return null
    }
    if (reading.kind === "video") {
      iframe.setAttribute("title", youtubeTitle(reading.title))
    }
    const container = iframe.ownerDocument.createElement("div")
    container.append(iframe)
    const slice = SchemaParser.fromSchema(view.state.schema).parseSlice(
      container,
      { context: $context }
    )
    const node = slice.content.firstChild
    if (
      slice.content.childCount !== 1 ||
      node === null ||
      !node.type.isInGroup(MEDIA_GROUP)
    ) {
      return null
    }
    if (reading.kind === "video" && reading.dropped.length > 0) {
      notify(YOUTUBE_NOTICES.optionsDropped)
    }
    return slice
  }

  return Extension.create<Record<string, never>, OfficePasteStorage>({
    name: OFFICE_PASTE_EXTENSION,

    addStorage() {
      return { clipboard: null, pending: null, report: null }
    },

    transformPastedHTML(html) {
      let outcome: PasteOutcome
      try {
        outcome = filterPastedHtml(
          html,
          { policy, parser: getParser() },
          filter
        )
      } catch (error) {
        // Only a missing DOMParser gets here; filterPastedHtml never throws.
        outcome = { kind: "fallback", html: "", source: null, error }
      }
      if (outcome.kind === "fallback") {
        reportError(
          `OfficePaste: the paste filter failed on ${outcome.source ?? "unrecognised"} HTML, so only its text was pasted (editor.md §5.5).`,
          outcome.error
        )
      }
      // Through the editor, not a captured `this.storage`: TipTap re-creates
      // the storage objects when it re-registers extensions.
      this.editor.storage.officePaste.pending = outcome
      return outcome.html
    },

    addProseMirrorPlugins() {
      const { editor } = this
      /**
       * Ends a paste or drop: forgets what was stashed for it, shows its
       * notices and keeps its report.
       *
       * @returns whether the paste is consumed with nothing inserted.
       */
      const settle = (content: SliceContent, moved: readonly MovedMedia[]) => {
        const storage = editor.storage.officePaste
        const { clipboard, pending } = storage
        storage.clipboard = null
        storage.pending = null
        const rules = fileRules(clipboard, pending, content)
        const notices = outcomeNotices(pending)
        if (rules.notice && !notices.includes(PASTE_NOTICES.pictures)) {
          notices.unshift(PASTE_NOTICES.pictures)
        }
        if (moved.length > 0) {
          notices.push(PASTE_NOTICES.mediaBelow)
        }
        const report =
          pending?.kind === "filtered"
            ? pending.report
            : finishReport(emptyReportDraft())
        storage.report = {
          ...report,
          moved: { media: [...report.moved.media, ...moved] },
          files: { ignored: clipboard?.fileCount ?? 0 },
        }
        notices.forEach((notice) => notify(notice))
        return rules.consumed
      }
      /** Inserts a slice whose media were placed after a block. */
      const insertPlaced = (
        view: EditorView,
        slice: Slice,
        placed: PlacedMedia | null
      ) => {
        const consumed = settle(sliceContent(slice), placed?.moved ?? [])
        if (placed !== null) {
          // As prosemirror-view does after a drop.
          view.focus()
          view.dispatch(placed.tr)
        }
        // Otherwise ProseMirror inserts the slice itself.
        return consumed || placed !== null
      }
      // A plugin that comes before this one may consume a paste in its
      // `handlePaste` (as prosemirror-tables' does with a paste into selected
      // cells, should an extension of higher priority install it), and then
      // `settle` never runs. The DOM event comes before
      // `transformPastedHTML`, so forgetting the outcome there keeps an
      // earlier paste's notices from showing on a later one.
      const begin = (clipboard: ClipboardStash | null) => {
        editor.storage.officePaste.pending = null
        editor.storage.officePaste.clipboard = clipboard
        // ProseMirror goes on to read the clipboard.
        return false
      }
      return [
        new Plugin({
          key: new PluginKey(OFFICE_PASTE_EXTENSION),
          props: {
            handleDOMEvents: {
              paste: (_view, { clipboardData }) =>
                begin(
                  clipboardData && {
                    types: [...clipboardData.types],
                    fileCount: clipboardData.files.length,
                  }
                ),
              // The files of a drop are `ImageUploads`' or, beside HTML,
              // ignored like a paste's.
              drop: () => begin(null),
            },
            handlePaste: (view, event, slice) =>
              insertPlaced(
                view,
                slice,
                pasteMediaAfterBlock(view.state, event, slice)
              ),
            handleDrop: (view, event, slice, move) => {
              const place = view.posAtCoords({
                left: event.clientX,
                top: event.clientY,
              })
              // ProseMirror's own drag state: the drag started in this
              // editor (§5.4).
              const origin =
                view.dragging === null ? "outside" : move ? "move" : "copy"
              return insertPlaced(
                view,
                slice,
                place &&
                  dropMediaAfterBlock(view.state, place.pos, slice, origin)
              )
            },
            clipboardTextParser: (text, $context, plain, view) =>
              embedCodeSlice(text, $context, plain, view) ?? DECLINE,
          },
        }),
      ]
    },
  })
}
