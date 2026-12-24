/**
 * The toolbar's link button and its form, forked from shadcn-admin-kit's
 * `rich-text-input/minimal-tiptap/components/link/link-edit-popover.tsx`
 * and `link-edit-block.tsx` (v2.0.0, MIT; see `LICENSE` here and
 * `LOCAL_CHANGES.md`).
 *
 * Changes from the kit's: the texts are Hungarian (`editor.link.*`); the
 * "open in new tab" switch is gone, because every stored link opens in a new
 * tab (`target="_blank"`, ADR 0013 §2 "Link"); the address is checked with
 * the server's `a[href]` rule (`isAllowedHref`) before it is set, so the
 * form says at once what it does not keep instead of setting a link that
 * the render rule then drops; and a link on the cursor can be removed from
 * the same form. A `tel:+36…` link is set only here: linkifyjs does not
 * autolink one (`site-link.ts`).
 *
 * At either end of a link the form writes a new link beside it
 * ({@link currentLink}). The kit's form changes the link that the cursor
 * touches, so a second document set right after a first one would only have
 * given the first link another address.
 *
 * The form also browses the media library (parity FILE-02, editor.md §5.4)
 * for a file to link, a PDF or an Office document above all. The file's
 * address goes into the form as the server spells it (`src`:
 * root-relative, percent-encoded once), so that the body names the file as
 * the library does, and nothing is linked until the form is sent. The
 * library is read only for an account with `manage media`, and only once
 * its dialog is open.
 */
import type { Editor } from "@tiptap/core"
import { FolderSearch, Link } from "lucide-react"
import { useCanAccess } from "ra-core"
import { useId, useRef, useState } from "react"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import type { MediaKind } from "@/bindings/MediaKind"
import { repeatsEnter } from "@/components/popup-focus/popup-focus"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { useT } from "@/i18n/keys"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"
import { MediaLibraryPicker } from "@/resources/media/MediaLibraryPicker"
import { isAllowedHref } from "@/rich-text/link-href"
import type { UrlPolicy } from "@/rich-text/policy"

import { ToolbarButton } from "./toolbar-button"

/** The props of {@link LinkPopover}. */
export interface LinkPopoverProps {
  /** The editor. */
  readonly editor: Editor
  /** Whether the button is closed to the editor. */
  readonly disabled: boolean
  /** The policy's URL rules (`CONTENT_V1_POLICY.urls`). */
  readonly urls: UrlPolicy
}

/** A kind of file, which a link can point at. */
type FileKind = Exclude<MediaKind, "folder">

/** Every kind of file: a record, so that a new kind cannot be forgotten. */
const LINKED_KINDS = Object.keys({
  pdf: true,
  document: true,
  spreadsheet: true,
  presentation: true,
  image: true,
  other: true,
} satisfies Record<FileKind, true>) as FileKind[]

/**
 * A text with a link, as the insert commands take it.
 *
 * @param text - the text.
 * @param href - the checked address.
 * @returns the text node.
 */
export function linkedText(text: string, href: string) {
  return { type: "text", text, marks: [{ type: "link", attrs: { href } }] }
}

/** What the link form shows of the selection. */
export interface CurrentLink {
  /** Whether a link is there to change or remove. */
  readonly active: boolean
  /** Its address; empty when there is none. */
  readonly href: string
}

/**
 * The link that the form changes: the one that the selected text has, or the
 * one that the cursor stands in.
 *
 * A cursor stands in a link only with a part of its text on either side.
 * TipTap's `isActive` is no answer at the two ends: it is true at the end of
 * a link, where typed text joins the link (the mark is inclusive while
 * autolink is on), and at the start of a paragraph that a link begins. An
 * address set there would replace that link, and somebody who adds a second
 * link next to the first would lose the first.
 *
 * @param editor - the editor.
 * @returns whether there is a link, and its address.
 */
export function currentLink(editor: Editor): CurrentLink {
  const { $from, empty } = editor.state.selection
  if (!empty) {
    const href: unknown = editor.getAttributes("link").href
    return {
      active: editor.isActive("link"),
      href: typeof href === "string" ? href : "",
    }
  }
  const before = $from.nodeBefore?.marks.find(
    ({ type }) => type.name === "link"
  )
  const active = before?.isInSet($from.nodeAfter?.marks ?? []) === true
  const href: unknown = active ? before.attrs.href : null
  return { active, href: typeof href === "string" ? href : "" }
}

/**
 * Sets, replaces or removes the link at the selection.
 *
 * @param editor - the editor.
 * @param href - the checked address; `null` removes the link.
 * @param text - the text of a new link where nothing is selected and the
 *   cursor stands in no link; empty, the address itself. A selection becomes
 *   the link, and a link that the cursor stands in ({@link currentLink})
 *   keeps its text and gets the address.
 * @returns whether the document took it; `false`, changing nothing, when
 *   there is no link to remove.
 */
export function applyLink(
  editor: Editor,
  href: string | null,
  text: string
): boolean {
  const chain = editor.chain().focus()
  if (editor.state.selection.empty && !currentLink(editor).active) {
    return (
      href !== null &&
      chain
        .insertContent(linkedText(text === "" ? href : text, href))
        // What is typed next, such as the comma before another link, is not a
        // part of this one.
        .unsetMark("link")
        .run()
    )
  }
  // Not before the branch above: it also takes a link that the cursor only
  // touches.
  chain.extendMarkRange("link")
  return href === null ? chain.unsetLink().run() : chain.setLink({ href }).run()
}

/**
 * The form inside the popover, mounted anew at each opening.
 *
 * @param props - `editor`, `disabled`, `urls`: the popover's own; `onDone`:
 *   called once the link is set or removed.
 * @returns the form, with the media library's dialog over it.
 */
function LinkForm({
  editor,
  disabled,
  urls,
  onDone,
}: LinkPopoverProps & { readonly onDone: () => void }) {
  const t = useT()
  const urlId = useId()
  const textId = useId()
  const hintId = useId()
  const errorId = useId()
  const { active, href: current } = currentLink(editor)
  const [href, setHref] = useState(current)
  const [text, setText] = useState("")
  const [refused, setRefused] = useState(false)
  const [browsing, setBrowsing] = useState(false)
  const browseButton = useRef<HTMLButtonElement>(null)
  // The name of the last picked file, which the text field got from it.
  const [pickedName, setPickedName] = useState("")
  // As the image button asks (`MediaButtons.tsx`): the library is listed
  // only for `manage media`.
  const { canAccess: mayPick } = useCanAccess({
    resource: MEDIA_RESOURCE,
    action: "list",
  })
  const pick = ({ src, name }: MediaEntryResponse) => {
    setHref(src ?? "")
    setRefused(false)
    // The file's name is the text of a new link until somebody writes one.
    if (text.trim() === "" || text === pickedName) {
      setText(name)
      setPickedName(name)
    }
  }
  return (
    <form
      className="grid gap-3"
      onSubmit={(event) => {
        event.preventDefault()
        // Event handlers stop at the popover: the form sits in a portal,
        // but React would still bubble the submit to the record's form.
        event.stopPropagation()
        const address = href.trim()
        if (address === "" || !isAllowedHref(address, urls)) {
          setRefused(true)
          return
        }
        applyLink(editor, address, text.trim())
        onDone()
      }}
    >
      <div className="grid gap-1.5">
        <Label htmlFor={urlId}>{t("editor.link.url_label")}</Label>
        <Input
          id={urlId}
          value={href}
          autoFocus
          aria-invalid={refused}
          aria-describedby={refused ? `${hintId} ${errorId}` : hintId}
          onChange={(event) => {
            setHref(event.target.value)
            setRefused(false)
          }}
        />
        <p id={hintId} className="text-xs text-muted-foreground">
          {t("editor.link.url_hint")}
        </p>
        {refused ? (
          <p id={errorId} role="alert" className="text-sm text-destructive">
            {t("editor.link.invalid")}
          </p>
        ) : null}
        {mayPick === true ? (
          <>
            <Button
              ref={browseButton}
              type="button"
              variant="outline"
              size="sm"
              className="justify-self-start"
              onClick={() => setBrowsing(true)}
              onKeyDown={(event) => {
                // The Enter that picked a file is still down: it opens nothing.
                if (repeatsEnter(event)) {
                  event.preventDefault()
                }
              }}
            >
              <FolderSearch aria-hidden />
              {t("editor.link.browse")}
            </Button>
            {/* Inside the popover's own content: Base UI then knows the
                dialog for a part of it, and a click or the focus in the
                dialog, or Escape there, does not close the popover. */}
            <MediaLibraryPicker
              open={browsing}
              onOpenChange={(open) => {
                setBrowsing(open)
                if (!open) {
                  // At once, not after the fade-out as Base UI does: a Tab
                  // pressed meanwhile would be lost (`popup-focus.ts`). The
                  // dialog is modal, so the focus was nowhere else.
                  browseButton.current?.focus({ preventScroll: true })
                }
              }}
              kinds={LINKED_KINDS}
              onPick={pick}
              refuse={({ src }) =>
                src !== null && isAllowedHref(src, urls) ? undefined : (
                  <p className="text-destructive">
                    {t("editor.link.file_refused")}
                  </p>
                )
              }
            />
          </>
        ) : null}
      </div>
      {editor.state.selection.empty && !active ? (
        <div className="grid gap-1.5">
          <Label htmlFor={textId}>{t("editor.link.text_label")}</Label>
          <Input
            id={textId}
            value={text}
            onChange={(event) => setText(event.target.value)}
          />
        </div>
      ) : null}
      <div className="flex flex-wrap justify-end gap-2">
        {active ? (
          <Button
            type="button"
            variant="outline"
            disabled={disabled}
            onClick={() => {
              applyLink(editor, null, "")
              onDone()
            }}
          >
            {t("editor.link.remove")}
          </Button>
        ) : null}
        {/* The body may become read only under the open form, while another
            version of it is read. */}
        <Button type="submit" disabled={disabled}>
          {t("editor.link.save")}
        </Button>
      </div>
    </form>
  )
}

/**
 * The link button with its popover.
 *
 * @param props - see {@link LinkPopoverProps}.
 * @returns the button.
 */
export function LinkPopover({ editor, disabled, urls }: LinkPopoverProps) {
  const t = useT()
  const [open, setOpen] = useState(false)
  return (
    <Popover open={open} onOpenChange={setOpen}>
      <ToolbarButton
        label={t("editor.toolbar.link")}
        pressed={currentLink(editor).active}
        disabled={disabled}
        menuTrigger={<PopoverTrigger />}
      >
        <Link />
      </ToolbarButton>
      <PopoverContent align="start" aria-label={t("editor.link.title")}>
        {open ? (
          <LinkForm
            editor={editor}
            disabled={disabled}
            urls={urls}
            onDone={() => setOpen(false)}
          />
        ) : null}
      </PopoverContent>
    </Popover>
  )
}
