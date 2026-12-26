/**
 * `SiteRichTextInput`, the body editor of a post and of a page (editor.md
 * §4.5, parity POS-C02, PAGE-02, EDIT-01; its tab is
 * `src/resources/RecordBody.tsx`), forked from shadcn-admin-kit's
 * `rich-text-input.tsx` (v2.0.0, MIT; see `LICENSE` here and
 * `LOCAL_CHANGES.md`).
 *
 * The kit's input holds the engine's `getHTML()` and loads every value that
 * differs from it. This one:
 *
 * - edits the body with the site schema (`siteExtensions`) and the
 *   Hungarian toolbar (`SiteToolbar.tsx`);
 * - holds `undefined` while the body is the stored one and the stored HTML
 *   of the document once it differs (`use-site-editor.ts`), so a save sends
 *   `content` only for a changed body, and a body loaded and saved
 *   unchanged stays byte for byte as stored;
 * - is given the stored body by its page (`stored`), which reads it through
 *   `serve_content` (`GET /posts/{id}/content`, `GET /pages/{id}/content`),
 *   and the reason when the server refused it (`refusal`, D97);
 * - uploads images into the record's folder with the request of its page
 *   (`uploadImage`), for an account with `manage media`, and holds back
 *   every save while one is under way (`noPendingUploads`): the save would
 *   store the body without the image;
 * - has five more validators of its own, four of them read through refs
 *   because react-hook-form validates inside `onChange`, before the state is
 *   rendered, and each refuses only a save that sends a body:
 *   - `noLegacyLoss`, while the loaded body has parts that the editor cannot
 *     keep, named in a banner above the editor (editor.md §4.5, the
 *     load-time loss guard);
 *   - the refused body's question, over a stored body that the server
 *     refused to serve, until the editor ticks that the save replaces it
 *     (ADR 0108 Q6; research: DECISIONS R69 (D325)); each new reading of
 *     the body asks again;
 *   - the empty copy's question, after „Visszaállítás erre a változatra”
 *     loaded a version whose body the server sent as `""` over a stored body
 *     that holds something, and the save would empty the post or the page:
 *     a version whose body was empty (a page's version 1 reads with the
 *     empty body; editor.md §12.4, "As built"). A version whose body the
 *     sanitiser refused is marked by the history panel, which asks before
 *     it loads it; once the editor confirmed that, this question does not
 *     ask again about its `""` ("Mark it and warn before a revert",
 *     research: DECISIONS R70 (D327); `useConfirmedRefusal`), until the
 *     stored body is read again: then the answer was about another body,
 *     and this question asks;
 *   - the read's, while the stored body is still being read: only a
 *     loaded version can put a body into the form then, and the editor
 *     compares it with the stored body only once that is known;
 *   - and `requireImageAlt` (POS-C03), while an image of the body that the
 *     save sends has no alternative text, by the server's own rule and
 *     numbers (`src/rich-text/image-numbers.ts`). It names the images, and
 *     the refused save moves the focus to the badge of the first one, whose
 *     dialog takes the text. An imported body whose images lack their text
 *     loads as it is and stays savable with every other field, until the
 *     body itself is changed: then every image in it needs its text.
 *
 * Once a save that leads to another page was pressed, the body takes nothing
 * more, as the other inputs of its form (`src/resources/SaveOnce.tsx`,
 * `useIsFormClosed`). A press while an image is under way is refused by
 * `noPendingUploads`, so it closes nothing.
 *
 * The focus moves only when react-hook-form asks for it, after a refused
 * save whose first refused input is the body. The checks that run again while
 * the images get their texts, or while somebody types in another field,
 * change the message alone.
 *
 * The body stands on the editing surface (`EditingSurface.tsx`), 960 px wide
 * and styled as website_frontend2 shows it, whatever the admin's theme and
 * window are (editor.md §11). „Előnézet”, the tab beside „Szerkesztés” above
 * it, shows the same body, with the changes that are not saved yet, as the
 * coming site and the live one do (`BodyPreview.tsx`, §12.1).
 *
 * {@link UnreadRichTextGuard} stands in for the input while its page has
 * not read the stored body yet, so that a version loaded meanwhile is not
 * saved past the editor either.
 */
import { Tabs } from "@base-ui/react/tabs"
import { isNodeEmpty, type Editor } from "@tiptap/core"
import { AlertTriangle } from "lucide-react"
import {
  FieldTitle,
  useCanAccess,
  useInput,
  useNotify,
  type Validator,
} from "ra-core"
import { useCallback, useEffect, useId, useRef, useState } from "react"
import { useFormContext } from "react-hook-form"

import type { ContentRefusal } from "@/bindings/ContentRefusal"
import { FormError, FormField, FormLabel } from "@/components/admin/form"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Alert, AlertDescription, AlertTitle } from "@/components/ui/alert"
import { Checkbox } from "@/components/ui/checkbox"
import { useT, type MessageKey } from "@/i18n/keys"
import {
  useConfirmedRefusal,
  type ConfirmedRefusal,
} from "@/resources/history/LoadedRevision"
import { MEDIA_RESOURCE } from "@/resources/media/media-handlers"
import { useIsFormClosed } from "@/resources/SaveOnce"
import type { NotifyEditor } from "@/rich-text/extensions/editor-notice"
import {
  pendingUploadCount,
  type UploadImage,
} from "@/rich-text/extensions/pending-images"
import { altMissingNumbers, numberedImages } from "@/rich-text/image-numbers"
import { factLabel, type LostFact } from "@/rich-text/loss-guard"
import type { PublicPage } from "@/rich-text/preview/preview-document"
import { storedDocument } from "@/rich-text/serialize/to-stored-html"
import { focusAltBadge } from "@/rich-text/views/alt-badge"

import { BodyPreview } from "./BodyPreview"
import type { PreviewSite } from "./preview-sites"
import { CONTENT_CLASS, EditingSurface, SurfaceButtons } from "./EditingSurface"
import {
  checkedUpload,
  measureImage as measureInBrowser,
  type MeasureImage,
} from "./body-image"
import { REFUSAL_REASONS } from "./refusal-reasons"
import { SiteToolbar } from "./SiteToolbar"
import { useSiteEditor } from "./use-site-editor"
import { useSurfaceRoom } from "./use-surface-room"

/** The props of {@link SiteRichTextInput}. */
export interface SiteRichTextInputProps {
  /** The form field, `content`. */
  readonly source: string
  /** The `hu.ts` key of its label. */
  readonly label: MessageKey
  /** The `hu.ts` key of its help text. */
  readonly helperText?: MessageKey
  /** What the body belongs to, for the preview. */
  readonly publicPage: PublicPage
  /**
   * The stored body as `serve_content` serves it: `""` when the server
   * refused it, `null` for a record without one, `undefined` while it is
   * read. A new reading passes through `undefined`, which is what makes the
   * refused body's question ask again.
   */
  readonly stored: string | null | undefined
  /** Why the server refused the stored body, which it then served as `""`. */
  readonly refusal?: ContentRefusal
  /** Whether the body may not be changed. */
  readonly readOnly?: boolean
  /**
   * Sends an image into the folder of the record; left out for a record that
   * was never saved. Read once, when the editor is made.
   */
  readonly uploadImage?: UploadImage
  /** Reads an image's natural size (tests pass their own). */
  readonly measureImage?: MeasureImage
}

/**
 * Keeps the form's value as it is: ra-core's default `format` shows
 * `undefined` as `""` and its default `parse` stores `""` as `null`, while
 * this input's `undefined` means "unchanged" and `""` is an empty body.
 */
const AS_IS = (value: unknown) => value

/**
 * Where the empty copy's question stands: no empty copy in the form, asked,
 * or answered with the tick.
 */
type EmptyCopyQuestion = "none" | "asked" | "answered"

/** The two views of the body, each a tab. */
type BodyView = "edit" | "preview"

/**
 * Refuses a body in the form while the stored body is not known: the
 * message of the input's read validator and of {@link UnreadRichTextGuard}.
 *
 * @param value - the form's value.
 * @returns the message's key for a loaded body (a string, or the `null` of
 *   a version without one); nothing for `undefined`, which sends no body.
 */
function refuseWhileUnread(value: unknown): MessageKey | undefined {
  return value === undefined ? undefined : "editor.unread.blocked"
}

/** The refusal of a body whose images lack their text; also the start of
 * the key for more images than the refusal names. */
const ALT_REQUIRED = "editor.image.alt_required" satisfies MessageKey

/** The most images that the refusal names; it counts the others. */
const NAMED_IMAGES = 10

/** „1., 2. és 4.” */
const NUMBER_LIST = new Intl.ListFormat("hu", { type: "conjunction" })

/**
 * Refuses a body with an image that has no alternative text, as the server
 * does (`image_alt_missing`), and names every such image, not only the
 * first.
 *
 * @param value - the form's value.
 * @returns the message with the images' numbers; nothing for a body whose
 *   images all have their text, and for `undefined`, which sends no body.
 */
function requireImageAlt(value: unknown): ReturnType<Validator> {
  const numbers = typeof value === "string" ? altMissingNumbers(value) : []
  if (numbers.length === 0) {
    return undefined
  }
  const named = numbers.slice(0, NAMED_IMAGES).map((number) => `${number}.`)
  const others = numbers.length - named.length
  return others === 0
    ? { message: ALT_REQUIRED, args: { numbers: NUMBER_LIST.format(named) } }
    : {
        message: "editor.image.alt_required_more" satisfies MessageKey,
        args: { numbers: named.join(", "), count: others },
      }
}

/**
 * The body editor.
 *
 * @param props - see {@link SiteRichTextInputProps}.
 * @returns the label, the warnings, the toolbar and the editing surface.
 */
export function SiteRichTextInput({
  source,
  label,
  helperText,
  publicPage,
  stored,
  refusal,
  readOnly = false,
  uploadImage,
  measureImage = measureInBrowser,
}: SiteRichTextInputProps) {
  const t = useT()
  const notify = useNotify()
  // One callback for the editor's life: its extensions keep the first one.
  const onNotice = useCallback<NotifyEditor>(
    (notice) => notify(notice, { type: "warning" }),
    [notify]
  )
  const { trigger, getFieldState } = useFormContext()
  const isClosed = useIsFormClosed()
  const labelId = useId()
  const ackId = useId()
  const emptyAckId = useId()

  // The refusal whose question the editor answered: a new refusal is a new
  // question, and so is each new reading of the body (set while rendering,
  // as React's "storing information from previous renders" does, so the
  // tick never outlives the reading it answered).
  const [answered, setAnswered] = useState<ContentRefusal | undefined>()
  if (stored === undefined && answered !== undefined) {
    setAnswered(undefined)
  }
  const acknowledged = refusal !== undefined && answered === refusal

  // What the validators read (see the module comment), set below.
  const lossRef = useRef<readonly LostFact[]>([])
  const refusalRef = useRef(refusal)
  const acknowledgedRef = useRef(acknowledged)
  const emptyCopyAskedRef = useRef(false)
  const storedRef = useRef(stored)
  const editorRef = useRef<Editor | null>(null)

  // Whether or not the form holds a body: one whose only change is the image
  // under way is still the stored one.
  const noPendingUploads: Validator = () =>
    editorRef.current !== null &&
    pendingUploadCount(editorRef.current.state) > 0
      ? "editor.image.upload_running"
      : undefined
  const noLegacyLoss: Validator = (value: unknown) =>
    typeof value === "string" && lossRef.current.length > 0
      ? "editor.loss.blocked"
      : undefined
  const refusedBodyAsked: Validator = (value: unknown) =>
    typeof value === "string" &&
    refusalRef.current !== undefined &&
    !acknowledgedRef.current
      ? "editor.refused.confirm_required"
      : undefined
  const emptyCopyAsked: Validator = (value: unknown) =>
    typeof value === "string" && emptyCopyAskedRef.current
      ? "editor.empty_copy.confirm_required"
      : undefined
  const storedBodyRead: Validator = (value: unknown) =>
    storedRef.current === undefined ? refuseWhileUnread(value) : undefined

  const {
    id,
    field: { name, value, onChange, onBlur, ref },
    formState: { isSubmitting },
  } = useInput({
    source,
    format: AS_IS,
    parse: AS_IS,
    validate: [
      noPendingUploads,
      storedBodyRead,
      noLegacyLoss,
      refusedBodyAsked,
      emptyCopyAsked,
      requireImageAlt,
    ],
  })

  // A loaded version's `""`, which the history also sends for a copy that
  // the sanitiser refused (marked there, and asked about: below), is an
  // empty copy until the form holds no body again (the load undone, or the
  // editor found no change); a new reading of the body asks again. The
  // `null` of a version without a body is no such copy: that version had
  // none.
  const [emptyCopy, setEmptyCopy] = useState<EmptyCopyQuestion>("none")
  if (value === "" && emptyCopy === "none") {
    setEmptyCopy("asked")
  } else if (value === undefined && emptyCopy !== "none") {
    setEmptyCopy("none")
  } else if (stored === undefined && emptyCopy === "answered") {
    setEmptyCopy("asked")
  }
  // The panel's question answered for the form's `""`: the editor chose to
  // load a version whose body the server refused (research: DECISIONS R70
  // (D327)), which stands for the empty copy's question. A new reading of
  // the stored body ends it, as it ends a tick (set while rendering, as
  // above): the panel asked about the body that was stored then. The
  // answer is a new object each time, so a later one counts again.
  const confirmedLoad = useConfirmedRefusal(source)
  const [lapsed, setLapsed] = useState<ConfirmedRefusal>()
  if (
    stored === undefined &&
    confirmedLoad !== undefined &&
    lapsed !== confirmedLoad
  ) {
    setLapsed(confirmedLoad)
  }
  const confirmedRefusal =
    confirmedLoad !== undefined && lapsed !== confirmedLoad

  // A version without a body (the first one: a create stores none) loads
  // `null`, which the editor shows as the empty body; it sends the stored
  // HTML of that, or `undefined` when that is no change, so the save sends
  // only a string.
  const held =
    typeof value === "string" ? value : value === null ? "" : undefined

  // The question of the image button (`MediaButtons.tsx`), which is not
  // offered without `manage media`: a file dropped into the text needs the
  // same.
  const { canAccess: mayUpload } = useCanAccess({
    resource: MEDIA_RESOURCE,
    action: "list",
  })

  const { editor, loss, uploadFiles } = useSiteEditor({
    stored,
    lossRef,
    value: held,
    onChange,
    editable: !readOnly,
    saving: isSubmitting,
    closed: isClosed,
    refused: refusal !== undefined,
    attributes: {
      class: CONTENT_CLASS,
      role: "textbox",
      "aria-multiline": "true",
      "aria-labelledby": labelId,
      "aria-describedby": `${id}-description ${id}-message`,
    },
    notify: onNotice,
    uploadImage:
      uploadImage === undefined
        ? undefined
        : checkedUpload(uploadImage, measureImage),
    mayUpload,
    placeholder: t("editor.placeholder"),
  })

  // How the body is seen, not what it is: none of it goes into the form. It
  // stays while the input does, so also when „Szerkesztés” is shown between
  // two looks at the preview.
  const room = useSurfaceRoom()
  const [phone, setPhone] = useState(false)
  const [site, setSite] = useState<PreviewSite>("frontend2")
  const [view, setView] = useState<BodyView>("edit")

  // Asked only while the document is empty (once something is typed, the
  // save no longer empties the body), and only over a stored body that
  // holds something and that the server served: over a refused one the
  // refused body's question asks, and over an empty one nothing is lost.
  // Not about a refused version's `""` that the panel's question loaded.
  const emptyOverBody =
    emptyCopy !== "none" &&
    editor !== null &&
    // A failed upload's placeholder is not stored.
    isNodeEmpty(storedDocument(editor.state.doc)) &&
    refusal === undefined &&
    typeof stored === "string" &&
    stored !== "" &&
    !confirmedRefusal

  useEffect(() => {
    refusalRef.current = refusal
    acknowledgedRef.current = acknowledged
    emptyCopyAskedRef.current = emptyOverBody && emptyCopy === "asked"
    storedRef.current = stored
    editorRef.current = editor
  }, [refusal, acknowledged, emptyOverBody, emptyCopy, stored, editor])

  // When the last upload ends, a save that it held back is no longer refused.
  const uploading = editor !== null && pendingUploadCount(editor.state) > 0
  const wasUploading = useRef(false)
  useEffect(() => {
    if (
      wasUploading.current &&
      !uploading &&
      getFieldState(name).error !== undefined
    ) {
      void trigger(name)
    }
    wasUploading.current = uploading
  }, [uploading, getFieldState, trigger, name])

  // react-hook-form focuses the first refused input through its `ref`: the
  // editor, which has to be shown first while the preview is, or, when an
  // image's text is what is missing, the badge that asks for it. A new object
  // each time, so that a second refusal moves the focus again.
  const [focusAsked, setFocusAsked] = useState<object>()
  useEffect(() => {
    ref({
      focus: () => {
        setView("edit")
        setFocusAsked({})
      },
    })
  }, [ref])
  useEffect(() => {
    if (focusAsked === undefined || editor === null) {
      return
    }
    // The message as ra-core's `useInput` stores it, with the key inside.
    const refusal = getFieldState(name).error?.message
    const image =
      refusal?.includes(ALT_REQUIRED) === true
        ? numberedImages(editor.state.doc).find(({ altMissing }) => altMissing)
        : undefined
    if (image === undefined || !focusAltBadge(editor, image.pos)) {
      editor.commands.focus()
    }
  }, [focusAsked, editor, getFieldState, name])

  return (
    <FormField id={id} name={name}>
      <FormLabel id={labelId} htmlFor={undefined}>
        <FieldTitle label={label} source={source} />
      </FormLabel>
      {loss.length === 0 ? null : (
        <Alert variant="destructive" role="alert">
          <AlertTriangle aria-hidden />
          <AlertTitle>{t("editor.loss.title")}</AlertTitle>
          <AlertDescription>
            {t("editor.loss.body", {
              facts: loss.map((fact) => factLabel(fact)).join(", "),
            })}
          </AlertDescription>
        </Alert>
      )}
      {refusal === undefined ? null : (
        <Alert variant="destructive" role="alert">
          <AlertTriangle aria-hidden />
          <AlertTitle>{t("editor.refused.title")}</AlertTitle>
          <AlertDescription className="grid gap-2">
            <p>
              {t("editor.refused.body", {
                reason: t(REFUSAL_REASONS[refusal]),
              })}
            </p>
            <label className="flex items-center gap-2 text-foreground">
              <Checkbox
                checked={acknowledged}
                disabled={readOnly}
                aria-labelledby={ackId}
                onCheckedChange={(checked) => {
                  // Before the check below, which runs before the render.
                  acknowledgedRef.current = checked
                  setAnswered(checked ? refusal : undefined)
                  void trigger(name)
                }}
              />
              <span id={ackId}>{t("editor.refused.confirm")}</span>
            </label>
          </AlertDescription>
        </Alert>
      )}
      {!emptyOverBody ? null : (
        <Alert variant="destructive" role="alert">
          <AlertTriangle aria-hidden />
          <AlertTitle>{t("editor.empty_copy.title")}</AlertTitle>
          <AlertDescription className="grid gap-2">
            <p>{t("editor.empty_copy.body")}</p>
            <label className="flex items-center gap-2 text-foreground">
              <Checkbox
                checked={emptyCopy === "answered"}
                disabled={readOnly}
                aria-labelledby={emptyAckId}
                onCheckedChange={(checked) => {
                  // Before the check below, which runs before the render.
                  emptyCopyAskedRef.current = !checked
                  setEmptyCopy(checked ? "answered" : "asked")
                  void trigger(name)
                }}
              />
              <span id={emptyAckId}>{t("editor.empty_copy.confirm")}</span>
            </label>
          </AlertDescription>
        </Alert>
      )}
      {/* `min-w-0`: the field is a grid, whose items are otherwise at least
          as wide as their content, and so the page as the surface. */}
      <div
        className="min-w-0 rounded-md border border-input"
        onBlur={(event) => {
          // Leaving the toolbar for the editing surface is no blur of the
          // input.
          if (!event.currentTarget.contains(event.relatedTarget)) {
            onBlur()
          }
        }}
      >
        <Tabs.Root
          value={view}
          onValueChange={(opened: BodyView) => setView(opened)}
        >
          <Tabs.List
            aria-label={t("editor.preview.views")}
            className="flex gap-1 border-b border-border px-1"
          >
            {(["edit", "preview"] as const).map((name) => (
              <Tabs.Tab
                key={name}
                value={name}
                className="border-b-2 border-transparent px-3 py-1.5 text-sm font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 data-active:border-primary data-active:text-foreground"
              >
                {t(`editor.preview.${name}`)}
              </Tabs.Tab>
            ))}
          </Tabs.List>
          {/* Mounted while the preview is shown: the editor holds the
              document, its undo steps and the cursor. */}
          <Tabs.Panel value="edit" keepMounted className="outline-none">
            {editor === null ? null : (
              <SiteToolbar
                editor={editor}
                disabled={readOnly}
                measureImage={measureImage}
                uploadFiles={uploadFiles}
                onNotice={onNotice}
                view={
                  <SurfaceButtons
                    room={room}
                    phone={phone}
                    onPhoneChange={setPhone}
                  />
                }
              />
            )}
            <EditingSurface
              editor={editor}
              containerRef={room.containerRef}
              phone={phone}
            />
          </Tabs.Panel>
          <Tabs.Panel value="preview" className="outline-none">
            {/* `editor.view` is there once the editor has been shown. */}
            {view === "edit" || editor === null ? null : (
              <BodyPreview
                html={held ?? (stored === null ? "" : stored)}
                document={editor.view.dom.ownerDocument}
                publicPage={publicPage}
                site={site}
                onSiteChange={setSite}
                phone={phone}
                onPhoneChange={setPhone}
              />
            )}
          </Tabs.Panel>
        </Tabs.Root>
      </div>
      <InputHelperText helperText={helperText} />
      <FormError />
    </FormField>
  )
}

/** The props of {@link UnreadRichTextGuard}. */
export interface UnreadRichTextGuardProps {
  /** The form field of the body editor that is not shown yet, `content`. */
  readonly source: string
}

/**
 * Holds the body's form field while its page shows no editor, because the
 * stored body is still being read or could not be read: a version loaded
 * meanwhile („Visszaállítás erre a változatra”, editor.md §12.4) puts its
 * body into the form, which a save would send past the editor's
 * canonicalisation and guards. Such a save is refused at the field until
 * the body is read (the editor then loads the version's copy) or the load
 * is undone; a save that sends no body goes through.
 *
 * @param props - see {@link UnreadRichTextGuardProps}.
 * @returns the field's refusal, once a save was refused; nothing otherwise.
 */
export function UnreadRichTextGuard({ source }: UnreadRichTextGuardProps) {
  // No `ref` is given to the field: there is nothing to focus, so the
  // refusal is shown where the editor will be.
  const {
    id,
    field: { name },
  } = useInput({
    source,
    format: AS_IS,
    parse: AS_IS,
    validate: (value: unknown) => refuseWhileUnread(value),
  })
  return (
    <FormField id={id} name={name}>
      <FormError />
    </FormField>
  )
}
