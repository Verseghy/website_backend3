/**
 * The body editor's TipTap editor and its link with the form, the fork's
 * replacement for shadcn-admin-kit's `useMinimalTiptapEditor` (v2.0.0, MIT;
 * see `LICENSE` here and `LOCAL_CHANGES.md`; editor.md §4.5).
 *
 * The kit's hook reloads the value with `preserveWhitespace: "full"` whenever
 * `getHTML()` differs from it, which is true of every body that the editor
 * did not write, and it emits `getHTML()`, the engine's spelling. This one:
 *
 * - **Loads** through `loadDocument` (the one way a body enters an editor),
 *   only when the body to show differs from `lastSeen`, the last body that
 *   the editor loaded or sent to the form, so the form's echo of an edit
 *   never reloads the document under the cursor. React runs the effect that
 *   loads only some time after the render, and a key may come between the
 *   two: the render's value is then an earlier echo, which the effect knows
 *   by the form having been sent a newer one since, and leaves alone.
 * - **Sends** `toStoredHtml` of the document after an edit, and `undefined`
 *   when the document is the stored body's own canonical form again, so the
 *   form holds a body only while it differs from the stored one: a save of
 *   an unchanged body sends no `content`, and a body loaded and left alone
 *   never makes the form dirty (editor.md §6, P-fix: a load and a save
 *   without changes write no revision). A new reading of the same stored
 *   body (another version of a record whose body did not change) keeps that
 *   canonical form, so an edit back to it is still no change.
 * - **Compares again after a save.** While a save is under way, the stored
 *   body may be about to be replaced by the one that was sent, so the form
 *   then holds the document even when it is the stored body's form: an undo
 *   of what is being saved is a change of what the save stores. Once the save
 *   is over, the document is compared with the body that is stored then: a
 *   refused save, and one that sent no body, left the old one.
 * - **Lets only typing wait.** Serialising a large body on every key is
 *   dear, so while somebody goes on typing, the form gets the changes about
 *   every 150 ms (`./use-throttle.ts`). Whoever reads the form's value must
 *   never miss one, so a change waits only while the text has the focus, the
 *   form holds an earlier change of the body already (it knows that it has
 *   unsaved changes) and no save is under way (its answer replaces the
 *   form's values); every other change is sent at once. And a waiting change
 *   is sent before anything else happens on the page: when the text loses
 *   the focus, and before a click or a submit reaches its handler, because
 *   neither has to move the focus. A new stored body does not replace it
 *   either: it counts as typed meanwhile.
 * - **Canonicalises a body that the form holds** (a revision's display
 *   copy, editor.md §12.4) as it loads it: the form gets the editor's form
 *   of it at once, which is what a save stores. Over a stored body that the
 *   server refused (`refused`), such a body is a change even when it is
 *   empty: the refused body is not the empty document that the editor
 *   shows in its place.
 * - **Measures the loss** of every load (`legacyLoss` of
 *   `src/rich-text/loss-guard.ts`), which the input shows and checks. The
 *   loss is also written to the caller's ref before the form hears of the
 *   load, because react-hook-form validates inside `onChange`, before the
 *   state is rendered.
 * - **Uploads images** through one path, for the toolbar's image button and
 *   for files dropped into the text (`createUploadFiles` of
 *   `src/rich-text/extensions/pending-images.ts`). `toStoredHtml` leaves the
 *   placeholder of a running or failed upload out, so an upload changes the
 *   form's value only when its image has an address.
 * - **Shows a hint in an empty editor**, TipTap's stock `Placeholder`
 *   (editor.md §4.3 row 14), beside the site schema rather than in it: it
 *   only decorates the view, and `siteExtensions` is also the headless
 *   editor of `J`, which has no view to decorate. The hint is shown only
 *   while the editor may be changed.
 * - **Takes no change while the form is closed** (`closed`): the document goes
 *   away with the form, so what is typed into it then would be lost
 *   (`src/rich-text/extensions/closed-document.ts`). The editor stays as it is
 *   otherwise, with the focus and the cursor, and still loads the body that
 *   the save stored.
 */
import type { Editor } from "@tiptap/core"
import { Placeholder } from "@tiptap/extensions"
import { useEditor } from "@tiptap/react"
import {
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type RefObject,
} from "react"

import {
  IGNORE_NOTICES,
  type NotifyEditor,
} from "@/rich-text/extensions/editor-notice"
import {
  changeEvenIfClosed,
  ClosedDocument,
  setDocumentClosed,
} from "@/rich-text/extensions/closed-document"
import {
  createUploadFiles,
  type UploadFiles,
  type UploadImage,
} from "@/rich-text/extensions/pending-images"
import { loadDocument } from "@/rich-text/load-document"
import { legacyLoss, type LostFact } from "@/rich-text/loss-guard"
import { CONTENT_V1_POLICY } from "@/rich-text/policy"
import { toStoredHtml } from "@/rich-text/serialize/to-stored-html"
import { siteExtensions } from "@/rich-text/site-extensions"

import { useThrottle } from "./use-throttle"

/** How long typing waits between two sends to the form (§4.5). */
export const SEND_DELAY_MS = 150

/**
 * How many of the bodies it sent the editor remembers: the stored body that
 * its page gives it after a save is one of them (the save stores what the
 * editor wrote, byte for byte, and the page takes it from the save, not from
 * a read), and so the stored body's canonical form. A body that the server
 * changed on the save (the drift canary, editor.md §7.7) is none of them,
 * and the editor loads it like any other. While a save is under way, every
 * key is a body of its own, so there are enough for some seconds of typing.
 */
const REMEMBERED_SENDS = 64

/** What {@link useSiteEditor} takes. */
export interface SiteEditorOptions {
  /**
   * The stored body as the server serves it for editing (`serve_content`):
   * `""` for a body that it refused or that is empty, `null` for a record
   * without one, which the editor shows empty; `undefined` while it is read,
   * during which the editor shows what it holds.
   */
  readonly stored: string | null | undefined
  /**
   * What the form holds: a body (an edit, or a loaded revision's copy), or
   * `undefined` while the body is the stored one.
   */
  readonly value: string | undefined
  /**
   * Gives the form its new value: the stored HTML of the document, or
   * `undefined` when the document is the stored body's canonical form and no
   * save is under way.
   */
  readonly onChange: (value: string | undefined) => void
  /** Whether the document may be changed. */
  readonly editable: boolean
  /**
   * Whether a save of the form is under way. Its answer replaces the form's
   * values, except those that were changed since, and may bring another
   * stored body: until then no change waits, and no document counts as the
   * stored body. When it ends, `stored` must be the body that is stored then,
   * in the same render or an earlier one. Off when left out.
   */
  readonly saving?: boolean
  /**
   * Whether the form around the editor is closed, because a save that leads
   * to another page is under way or stored: the document then takes no change
   * and no file, but for the bodies that the editor loads. Off when left out.
   */
  readonly closed?: boolean
  /**
   * Whether the server refused the stored body, which it then serves as
   * `""` (`ContentResponse.refusal`): the empty document then stands for no
   * body that is stored, so a body that the form holds (a loaded revision's
   * copy, the empty body of a version without one included) is always a
   * change, which the input's question then covers. An edit back to the
   * empty document is still no change. Off when left out.
   */
  readonly refused?: boolean
  /**
   * Where the hook keeps the loss of the last load, set before the form
   * hears of the load; the input's validator reads it.
   */
  readonly lossRef: RefObject<readonly LostFact[]>
  /**
   * The attributes of the editing surface, such as `aria-labelledby`; read
   * once, when the editor is made.
   */
  readonly attributes?: Readonly<Record<string, string>>
  /**
   * Shows a notice of the editor (the paste filter's, the YouTube rule's);
   * see `siteExtensions`. Read once, when the editor is made, as its
   * extensions are: pass a callback that stays the same.
   */
  readonly notify?: NotifyEditor
  /**
   * Sends an image into the record's folder; left out for a record that was
   * never saved, which has none: a dropped file is then refused with
   * `editor.image.after_first_save`. Read once, when the editor is made.
   */
  readonly uploadImage?: UploadImage
  /**
   * `false` for an account without the permission that an upload needs: a
   * dropped file is then refused with `editor.image.no_permission` instead of
   * being sent whole and refused by the server. Left out while that is not
   * known, when the server's own refusal stands in the text.
   */
  readonly mayUpload?: boolean
  /**
   * The translated hint of an empty editor, none when left out; read once,
   * when the editor is made.
   */
  readonly placeholder?: string
}

/** What {@link useSiteEditor} returns. */
export interface SiteEditor {
  /** The editor; `null` only before its first render. */
  readonly editor: Editor | null
  /**
   * What the canonical form of the last loaded body lacks of it, apart from
   * the documented normalisations: empty when nothing is lost.
   */
  readonly loss: readonly LostFact[]
  /** The upload path of the image button; none without `uploadImage`. */
  readonly uploadFiles: UploadFiles | undefined
}

/**
 * The stored HTML of an editor's document.
 *
 * @param editor - the editor.
 * @returns `toStoredHtml` of its document under content-v1.
 */
export function storedHtmlOf(editor: Editor): string {
  return toStoredHtml(editor.state.doc, {
    policy: CONTENT_V1_POLICY,
    document: editor.view.dom.ownerDocument,
  })
}

/**
 * The body editor's editor, linked with one form field.
 *
 * @param options - see {@link SiteEditorOptions}.
 * @returns the editor, the loss of the last load and the upload path.
 */
export function useSiteEditor(options: SiteEditorOptions): SiteEditor {
  const { stored, value, editable, lossRef } = options
  // The latest options, read by the editor's handlers, which TipTap keeps
  // from its first render, with the value that was sent since the last render
  // (`tell`). Set with the render itself: a change that comes after it, and
  // before its other effects, must not be taken back here.
  const latest = useRef(options)
  useLayoutEffect(() => {
    latest.current = options
  })
  const [loss, setLoss] = useState<readonly LostFact[]>([])

  // The body that the editor loaded or sent last, as the form or the server
  // gave it: a body equal to it is never loaded again.
  const lastSeen = useRef<string | null>(null)
  // The body that the editor loaded last, as it was given.
  const loaded = useRef<string | null>(null)
  // The canonical form of the stored body, once the editor knows it; a
  // document equal to it is "no change".
  const storedCanonical = useRef<string | null>(null)
  // The stored body (as shown: `null` as `""`) whose canonical form the
  // editor worked out last, with that form. A later reading of the same
  // body, for a newer version of a record whose body did not change (another
  // editor's save of the other fields, or a save over another one's version
  // that kept the body), has the same form, which the editor then knows
  // without loading the body again (it shows it already). After a save of
  // the other fields by its own page the editor gets the same `stored`
  // without a reading at all.
  const known = useRef<{
    readonly source: string
    readonly canonical: string
  } | null>(null)
  // The last bodies sent to the form, newest last.
  const sent = useRef<string[]>([])
  // Whether the form holds the stored body's own form because a save is under
  // way: compared again once the save is over.
  const compareAgain = useRef(false)
  // Set while `loadDocument` runs, whose `setContent` emits an update.
  const loading = useRef(false)
  const editorRef = useRef<Editor | null>(null)

  /**
   * Gives the form a value, unless it holds it already.
   *
   * @param next - the value.
   */
  const tell = (next: string | undefined) => {
    const current = latest.current
    if (next !== current.value) {
      // Noted at once: the next change may come before the next render.
      latest.current = { ...current, value: next }
      current.onChange(next)
    }
  }

  /**
   * Gives the form the document's stored HTML, or `undefined` when it is the
   * stored body's canonical form, which is known only while no save is under
   * way.
   *
   * @param html - the document's stored HTML.
   * @param fromForm - whether the document is a body that the form held,
   *   which over a refused stored body is a change even when it is empty
   *   (see {@link SiteEditorOptions.refused}).
   */
  const send = (html: string, fromForm = false) => {
    const current = latest.current
    const unchanged =
      html === storedCanonical.current &&
      !(fromForm && current.refused === true)
    compareAgain.current = unchanged && current.saving === true
    if (unchanged && !compareAgain.current) {
      // Seen as the stored body, so the form's `undefined` loads nothing.
      lastSeen.current = current.stored ?? ""
      tell(undefined)
      return
    }
    lastSeen.current = html
    sent.current = [...sent.current, html].slice(-REMEMBERED_SENDS)
    tell(html)
  }
  const sendRef = useRef(send)
  useEffect(() => {
    sendRef.current = send
  })

  const throttle = useThrottle(() => {
    const editor = editorRef.current
    if (editor !== null && !editor.isDestroyed) {
      sendRef.current(storedHtmlOf(editor))
    }
  }, SEND_DELAY_MS)

  // One extension list for the editor's life, which TipTap builds the
  // editor's schema and plugins from once: the first notice callback, upload
  // and hint are kept for it.
  const [notify] = useState<NotifyEditor>(
    () => options.notify ?? IGNORE_NOTICES
  )
  const [uploadFiles] = useState<UploadFiles | undefined>(() => {
    if (options.uploadImage === undefined) {
      return undefined
    }
    const upload = createUploadFiles({
      policy: CONTENT_V1_POLICY,
      notify,
      uploadImage: options.uploadImage,
    })
    // The permission is asked at each upload: its answer may come after the
    // editor was made, and may change.
    const uploadIfAllowed: UploadFiles = (files) => {
      // Without its placeholder in the document nobody would see the file go.
      if (latest.current.closed === true) {
        return
      }
      if (latest.current.mayUpload === false) {
        notify("editor.image.no_permission")
        return
      }
      upload(files)
    }
    return uploadIfAllowed
  })
  const [placeholder] = useState(options.placeholder ?? "")
  const extensions = useMemo(
    () => [
      ...siteExtensions({
        policy: CONTENT_V1_POLICY,
        notify,
        uploadFiles:
          uploadFiles ?? (() => notify("editor.image.after_first_save")),
      }),
      Placeholder.configure({ placeholder }),
      ClosedDocument,
    ],
    [notify, uploadFiles, placeholder]
  )
  const editor = useEditor({
    extensions,
    editable,
    // The toolbar shows the marks at the cursor, so it renders again with
    // every transaction.
    shouldRerenderOnTransaction: true,
    editorProps: { attributes: { ...options.attributes } },
    onUpdate: ({ editor: changed }) => {
      if (loading.current) {
        return
      }
      const { value: held, saving } = latest.current
      throttle.call()
      if (!changed.view.hasFocus() || held === undefined || saving === true) {
        throttle.flush()
      }
    },
    onBlur: () => {
      throttle.flush()
    },
  })
  useEffect(() => {
    editorRef.current = editor
  })

  // A layout effect, so that no key comes between.
  const closed = options.closed === true
  useLayoutEffect(() => {
    if (editor !== null) {
      setDocumentClosed(editor, closed)
    }
  }, [editor, closed])

  // A click or a submit need not take the focus out of the text: assistive
  // technology presses a button without it. Captured at the document, so that
  // the form has the change before any handler of the page reads it.
  useEffect(() => {
    if (editor === null) {
      return
    }
    const page = editor.view.dom.ownerDocument
    const events = ["click", "submit"] as const
    for (const type of events) {
      page.addEventListener(type, throttle.flush, true)
    }
    return () => {
      for (const type of events) {
        page.removeEventListener(type, throttle.flush, true)
      }
    }
  }, [editor, throttle])

  useEffect(() => {
    if (editor !== null && editor.isEditable !== editable) {
      // Without TipTap's own `update`, which would send the document to the
      // form. A transaction without a change tells the image views instead,
      // whose buttons are closed in a read-only editor.
      editor.setEditable(editable, false)
      editor.view.dispatch(editor.state.tr)
    }
  }, [editor, editable])

  // A new reading of the stored body (another version) has its own
  // canonical form: until the editor knows it, every edit is a change. The
  // same body as before has the form worked out before. The stored body
  // after the editor's own save is one of the bodies it sent, and so its own
  // canonical form. Any other body is loaded below, which works its form out,
  // unless the form holds something typed meanwhile, such as during a save
  // whose body the server changed: then the editor never sees the new body,
  // and an undo back to the one before is a change like any other.
  useEffect(() => {
    if (stored === undefined) {
      storedCanonical.current = null
      return
    }
    const source = stored ?? ""
    if (known.current?.source === source) {
      storedCanonical.current = known.current.canonical
    } else if (sent.current.includes(source)) {
      storedCanonical.current = source
      known.current = { source, canonical: source }
    } else {
      storedCanonical.current = null
    }
  }, [stored])

  const shown = value ?? (stored === undefined ? undefined : (stored ?? ""))
  useEffect(() => {
    if (editor === null || editor.isDestroyed) {
      return
    }
    // The editor has sent the form a newer value since this render: a key, or
    // a click that sent what waited, came before this effect. So the value
    // here is what the form held before that change, and never a body to load:
    // loading it put the cursor at the end of the text, where the next letters
    // then went, and took the undo steps away. The render with the newer value
    // is on its way, and this effect comes again with it. A stored body that
    // came with this render was typed over, as one that finds a change waiting
    // below.
    if (latest.current.value !== value) {
      return
    }
    // A change waits only over a body that the form holds, so the form has
    // let that one go since.
    if (value === undefined) {
      if (stored === undefined) {
        // For a newer version, whose body is read now („Újabb változat
        // betöltése”): what was typed goes with the rest of the form.
        throttle.cancel()
      } else if (throttle.flush()) {
        // For the stored body that comes with it: typed meanwhile.
        return
      }
    }
    if (shown === undefined) {
      return
    }
    const fromForm = value !== undefined
    if (shown === lastSeen.current) {
      if (!fromForm) {
        // The answer of the editor's own save, which loses nothing.
        if (storedCanonical.current === shown) {
          lossRef.current = []
          setLoss([])
        }
      } else if (shown === loaded.current) {
        // The form holds the body that the editor loaded last, so the
        // document shows it already: a revision's copy equal to the stored
        // body, or the empty body of a version without one over an empty
        // stored body. The form gets the editor's form of it, which is no
        // change when it is the stored body's (and the stored body was not
        // refused).
        sendRef.current(storedHtmlOf(editor), true)
      }
      // Otherwise the form's echo of the editor's own send.
      return
    }
    // A body that the form got from elsewhere (a loaded version) replaces the
    // document on purpose, with a change that waits.
    throttle.cancel()
    loading.current = true
    try {
      changeEvenIfClosed(editor, () => {
        loadDocument(editor, shown)
      })
    } finally {
      loading.current = false
    }
    const canonical = storedHtmlOf(editor)
    const lost = legacyLoss(shown, canonical, editor.view.dom.ownerDocument)
    lossRef.current = lost
    setLoss(lost)
    lastSeen.current = shown
    loaded.current = shown
    if (!fromForm) {
      storedCanonical.current = canonical
      known.current = { source: shown, canonical }
    } else if (canonical !== shown || canonical === storedCanonical.current) {
      // The editor's form of the copy is what a save stores, and the
      // stored body's own form is no change.
      sendRef.current(canonical, true)
    }
  }, [editor, shown, value, stored, throttle, lossRef])

  // After the two effects above, which take in the body that the save stored.
  const saving = options.saving === true
  useEffect(() => {
    if (
      compareAgain.current &&
      !saving &&
      stored !== undefined &&
      editor !== null &&
      !editor.isDestroyed
    ) {
      sendRef.current(storedHtmlOf(editor))
    }
  }, [editor, saving, stored])

  return { editor, loss, uploadFiles }
}
