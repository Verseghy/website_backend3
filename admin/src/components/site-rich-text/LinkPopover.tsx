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
 */
import type { Editor } from "@tiptap/core"
import { Link } from "lucide-react"
import { useId, useState } from "react"

import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import { Label } from "@/components/ui/label"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { useT } from "@/i18n/keys"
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

/**
 * Sets, replaces or removes the link at the selection.
 *
 * @param editor - the editor.
 * @param href - the checked address; `null` removes the link.
 * @param text - the text to link in place of the selection; empty links
 *   the selection, or inserts the address itself when nothing is selected.
 */
export function applyLink(
  editor: Editor,
  href: string | null,
  text: string
): void {
  const chain = editor.chain().focus().extendMarkRange("link")
  if (href === null) {
    chain.unsetLink().run()
    return
  }
  const { empty } = editor.state.selection
  if (text !== "" || (empty && !editor.isActive("link"))) {
    chain
      .insertContent({
        type: "text",
        text: text === "" ? href : text,
        marks: [{ type: "link", attrs: { href } }],
      })
      .run()
    return
  }
  chain.setLink({ href }).run()
}

/** The form inside the popover, mounted anew at each opening. */
function LinkForm({
  editor,
  urls,
  onDone,
}: {
  readonly editor: Editor
  readonly urls: UrlPolicy
  readonly onDone: () => void
}) {
  const t = useT()
  const urlId = useId()
  const textId = useId()
  const hintId = useId()
  const errorId = useId()
  const active = editor.isActive("link")
  const current: unknown = editor.getAttributes("link").href
  const [href, setHref] = useState(typeof current === "string" ? current : "")
  const [text, setText] = useState("")
  const [refused, setRefused] = useState(false)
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
            onClick={() => {
              applyLink(editor, null, "")
              onDone()
            }}
          >
            {t("editor.link.remove")}
          </Button>
        ) : null}
        <Button type="submit">{t("editor.link.save")}</Button>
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
        pressed={editor.isActive("link")}
        disabled={disabled}
        menuTrigger={<PopoverTrigger />}
      >
        <Link />
      </ToolbarButton>
      <PopoverContent align="start" aria-label={t("editor.link.title")}>
        {open ? (
          <LinkForm editor={editor} urls={urls} onDone={() => setOpen(false)} />
        ) : null}
      </PopoverContent>
    </Popover>
  )
}
