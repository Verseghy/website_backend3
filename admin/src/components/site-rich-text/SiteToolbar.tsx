/**
 * The body editor's Hungarian toolbar (editor.md §4.5), forked from
 * shadcn-admin-kit's `rich-text-input/rich-text-input-toolbar.tsx` (v2.0.0,
 * MIT; see `LICENSE` here and `LOCAL_CHANGES.md`).
 *
 * The kit's toolbar has a heading menu with paragraph and H1 to H6, the
 * marks with code, lists, a link, an image that it stores as base64 and a
 * free colour picker; content-v1 keeps none of code, H5, H6, base64 images
 * or arbitrary colours. This one has the §4.5 list: H2, H3 and H4 (the
 * toolbar never creates H1, editor.md §4.3 row 1a); bold, italic, underline,
 * strike, sub and superscript; the text colour, the highlight and the font
 * size from fixed values; the four alignments (in a cell, the cell is
 * aligned); the two lists with their marker and start; quote, rule and link;
 * image, video and Padlet; the table menu; and clear formatting. Every one of
 * these is closed where its command cannot run (`editor.can()`), and all of
 * them while the input is read-only. For the headings and the lists,
 * `editor.can()` answers from the trial run that guards the commands and their
 * shortcuts (`src/rich-text/extensions/whole-commands.ts`), so these buttons
 * are open exactly where they have an effect; `pressed` says only where the
 * cursor is. The input adds the buttons of the surface's view after them
 * (`EditingSurface.tsx`).
 */
import type { Editor } from "@tiptap/core"
import {
  ALargeSmall,
  Baseline,
  Bold,
  Heading2,
  Heading3,
  Heading4,
  Highlighter,
  Italic,
  List,
  ListOrdered,
  Minus,
  Quote,
  RemoveFormatting,
  Strikethrough,
  Subscript,
  Superscript,
  TextAlignCenter,
  TextAlignEnd,
  TextAlignJustify,
  TextAlignStart,
  Underline,
} from "lucide-react"
import type { ReactElement, ReactNode } from "react"

import { useT } from "@/i18n/keys"
import type { NotifyEditor } from "@/rich-text/extensions/editor-notice"
import type { UploadFiles } from "@/rich-text/extensions/pending-images"
import { CREATABLE_HEADING_LEVELS } from "@/rich-text/extensions/site-heading"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"

import type { MeasureImage } from "./body-image"
import { LinkPopover } from "./LinkPopover"
import { ListOptions } from "./ListOptions"
import { MediaButtons } from "./MediaButtons"
import { TableMenu } from "./TableMenu"
import { ToolbarButton } from "./toolbar-button"
import { FONT_SIZES, HIGHLIGHTS, TEXT_COLOURS } from "./toolbar-values"
import { ValueMenu } from "./ValueMenu"

/** The props of {@link SiteToolbar}. */
export interface SiteToolbarProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the toolbar is closed, as on a read-only input. */
  readonly disabled: boolean
  /** Reads an image's natural size (tests pass their own). */
  readonly measureImage?: MeasureImage
  /** The editor's upload path; left out for a record never saved. */
  readonly uploadFiles?: UploadFiles
  /** Shows a notice of a toolbar action by its `editor.*` key. */
  readonly onNotice: NotifyEditor
  /**
   * The buttons that change how the body is seen (`SurfaceButtons`), the last
   * group; they stay open on a read-only input.
   */
  readonly view?: ReactNode
}

/** One toggle or action of the toolbar. */
interface Action {
  readonly label: string
  readonly icon: ReactElement
  /** Whether it is on at the cursor; left out for an action. */
  readonly pressed?: boolean
  /** Whether its command can run. */
  readonly can: boolean
  readonly run: () => void
}

/** The heading icons by level. */
const HEADING_ICONS: Readonly<Record<number, ReactElement>> = {
  2: <Heading2 />,
  3: <Heading3 />,
  4: <Heading4 />,
}

/**
 * A text style attribute at the cursor (`span` style).
 *
 * @param editor - the editor.
 * @param name - the attribute, such as `color`.
 * @returns its value, or `""`.
 */
function styleAt(editor: Editor, name: string): string {
  const value: unknown = editor.getAttributes("textStyle")[name]
  return typeof value === "string" ? value : ""
}

/** A group of buttons, set apart from the next one. */
function Group({ children }: { readonly children: ReactNode }) {
  return (
    <div className="flex items-center gap-0.5 border-r border-border pr-1 last:border-r-0">
      {children}
    </div>
  )
}

/**
 * The toolbar.
 *
 * @param props - see {@link SiteToolbarProps}.
 * @returns the toolbar.
 */
export function SiteToolbar({
  editor,
  disabled,
  measureImage,
  uploadFiles,
  onNotice,
  view,
}: SiteToolbarProps) {
  const t = useT()
  const chain = () => editor.chain().focus()
  // One for all the questions of a render, which are asked at every key press:
  // TipTap wraps every command of the editor anew for each `can()`. No question
  // changes the transaction that they share.
  const can = editor.can()
  const button = ({ label, icon, pressed, can, run }: Action) => (
    <ToolbarButton
      key={label}
      label={label}
      pressed={pressed}
      disabled={disabled || !can}
      onClick={run}
    >
      {icon}
    </ToolbarButton>
  )
  return (
    <div
      role="toolbar"
      aria-label={t("editor.toolbar.label")}
      className="flex flex-wrap items-center gap-1 border-b border-border p-1"
    >
      <Group>
        {CREATABLE_HEADING_LEVELS.map((level) =>
          button({
            label: t("editor.toolbar.heading", { level }),
            icon: HEADING_ICONS[level],
            pressed: editor.isActive("heading", { level }),
            can: can.toggleHeading({ level }),
            run: () => chain().toggleHeading({ level }).run(),
          })
        )}
      </Group>
      <Group>
        {[
          {
            label: t("editor.toolbar.bold"),
            icon: <Bold />,
            pressed: editor.isActive("bold"),
            can: can.toggleBold(),
            run: () => chain().toggleBold().run(),
          },
          {
            label: t("editor.toolbar.italic"),
            icon: <Italic />,
            pressed: editor.isActive("italic"),
            can: can.toggleItalic(),
            run: () => chain().toggleItalic().run(),
          },
          {
            label: t("editor.toolbar.underline"),
            icon: <Underline />,
            pressed: editor.isActive("underline"),
            can: can.toggleUnderline(),
            run: () => chain().toggleUnderline().run(),
          },
          {
            label: t("editor.toolbar.strike"),
            icon: <Strikethrough />,
            pressed: editor.isActive("strike"),
            can: can.toggleStrike(),
            run: () => chain().toggleStrike().run(),
          },
          // The two exclude each other, and the one applied last wins
          // (editor.md §4.3 row 3). TipTap's `can()` refuses a mark that a
          // mark at the selection excludes, so each button takes the other
          // mark away first, and is open where that mark is.
          {
            label: t("editor.toolbar.subscript"),
            icon: <Subscript />,
            pressed: editor.isActive("subscript"),
            can: can.toggleSubscript() || editor.isActive("superscript"),
            run: () => chain().unsetSuperscript().toggleSubscript().run(),
          },
          {
            label: t("editor.toolbar.superscript"),
            icon: <Superscript />,
            pressed: editor.isActive("superscript"),
            can: can.toggleSuperscript() || editor.isActive("subscript"),
            run: () => chain().unsetSubscript().toggleSuperscript().run(),
          },
        ].map(button)}
      </Group>
      <Group>
        <ValueMenu
          label={t("editor.toolbar.color")}
          icon={<Baseline />}
          values={[
            { value: "", label: "editor.palette.none_color" },
            ...TEXT_COLOURS,
          ]}
          current={styleAt(editor, "color")}
          onSelect={(value) =>
            value === ""
              ? chain().unsetColor().run()
              : chain().setColor(value).run()
          }
          disabled={disabled || !can.setColor(TEXT_COLOURS[0].value)}
          swatches
        />
        <ValueMenu
          label={t("editor.toolbar.highlight")}
          icon={<Highlighter />}
          values={[
            { value: "", label: "editor.palette.none_highlight" },
            ...HIGHLIGHTS,
          ]}
          current={styleAt(editor, "backgroundColor")}
          onSelect={(value) =>
            value === ""
              ? chain().unsetBackgroundColor().run()
              : chain().setBackgroundColor(value).run()
          }
          disabled={disabled || !can.setBackgroundColor(HIGHLIGHTS[0].value)}
          swatches
        />
        <ValueMenu
          label={t("editor.toolbar.size")}
          icon={<ALargeSmall />}
          values={FONT_SIZES}
          current={styleAt(editor, "fontSize")}
          onSelect={(value) =>
            value === ""
              ? chain().unsetFontSize().run()
              : chain().setFontSize(value).run()
          }
          disabled={disabled || !can.setFontSize(FONT_SIZES[0].value)}
        />
      </Group>
      <Group>
        {(
          [
            ["left", "editor.toolbar.align_left", <TextAlignStart key="l" />],
            [
              "center",
              "editor.toolbar.align_center",
              <TextAlignCenter key="c" />,
            ],
            ["right", "editor.toolbar.align_right", <TextAlignEnd key="r" />],
            [
              "justify",
              "editor.toolbar.align_justify",
              <TextAlignJustify key="j" />,
            ],
          ] as const
        ).map(([alignment, key, icon]) =>
          button({
            label: t(key),
            icon,
            pressed: editor.isActive({ textAlign: alignment }),
            can: can.toggleTextAlign(alignment),
            run: () => chain().toggleTextAlign(alignment).run(),
          })
        )}
      </Group>
      <Group>
        {[
          {
            label: t("editor.toolbar.bullet_list"),
            icon: <List />,
            pressed: editor.isActive("bulletList"),
            can: can.toggleBulletList(),
            run: () => chain().toggleBulletList().run(),
          },
          {
            label: t("editor.toolbar.ordered_list"),
            icon: <ListOrdered />,
            pressed: editor.isActive("orderedList"),
            can: can.toggleOrderedList(),
            run: () => chain().toggleOrderedList().run(),
          },
        ].map(button)}
        <ListOptions editor={editor} disabled={disabled} />
      </Group>
      <Group>
        {[
          {
            label: t("editor.toolbar.blockquote"),
            icon: <Quote />,
            pressed: editor.isActive("blockquote"),
            can: can.toggleBlockquote(),
            run: () => chain().toggleBlockquote().run(),
          },
          {
            label: t("editor.toolbar.rule"),
            icon: <Minus />,
            can: can.setHorizontalRule(),
            run: () => chain().setHorizontalRule().run(),
          },
        ].map(button)}
        <LinkPopover
          editor={editor}
          disabled={disabled || !can.setLink({ href: "/" })}
          urls={CONTENT_V1_POLICY.urls}
        />
      </Group>
      <Group>
        <MediaButtons
          editor={editor}
          disabled={disabled}
          measure={measureImage}
          uploadFiles={uploadFiles}
          onNotice={onNotice}
        />
        <TableMenu editor={editor} disabled={disabled} />
      </Group>
      <Group>
        {button({
          label: t("editor.toolbar.clear"),
          icon: <RemoveFormatting />,
          can: can.unsetAllMarks(),
          run: () => chain().unsetAllMarks().run(),
        })}
      </Group>
      {view === undefined ? null : <Group>{view}</Group>}
    </div>
  )
}
