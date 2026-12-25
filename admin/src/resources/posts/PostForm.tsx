/**
 * The create and edit pages of the posts, „bejegyzések” (parity POS-F01,
 * POS-F02, POS-H04, POS-H11, POS-H13, POS-H14, SHR-06 to SHR-08; ADR 0018 §1):
 * one form with the old admin's tabs, „Tulajdonságok”, „Tartalom”, „Képek” and
 * „Közzététel”. The first one has the title, the short description, the date,
 * the labels, the author and the colour, „Képek” the index image and the
 * gallery, and the last one the switches „Közzétéve” and „Kiemelt” and the
 * post's address on the public website, a draft's preview link
 * (`./PostLink.tsx`, POS-H06, POS-H07). „Tartalom” has the body editor
 * (`SiteRichTextInput`, parity POS-C02) on the edit page.
 *
 * - The date is required on every save. A new post, and a draft without a
 *   date, open with today's date in Europe/Budapest filled in (ADR 0018
 *   §1.3). It is the server's day: the browser's clock or zone may be wrong.
 *   That writes nothing: the date is stored with the first save.
 * - The index image is required on every save, a draft's too, and it can be
 *   replaced, never removed (POS-H13). A draft that came without one needs one
 *   at its next save.
 * - The gallery keeps the order in which its images were added (POS-F02), and
 *   the files of an old post that are no images.
 * - The writer lock (ADR 0018 §1.2): without `publish posts` the two switches
 *   are disabled, every way here is hidden on a published post, and one opened
 *   by its address is shown read only. The form asks `canAccess` with the post
 *   itself: ra-core's edit page asks without a record (ADR 0018 §1.2).
 * - The edit page has `ResourceEdit`'s „Törlés”, which moves the post to the
 *   trash and leads back to the list (POS-H01). The writer lock covers it
 *   too, so a writer sees it on a draft only (`RECORD_RULES`).
 * - The lock can refuse an open form: another editor has published or
 *   featured the post since it was read. The post is then read again, and the
 *   form shows the stored state beside what was typed.
 * - „Visszaállítás erre a változatra” loads every field of the version but the
 *   two switches, which keep what the form holds: the post's stored state,
 *   or what the editor has set since (ADR 0063, which amends ADR 0011 §4;
 *   research: DECISIONS R49 (D209)). Restoring a version from before the post
 *   was published therefore leaves it on the website, and a writer can save
 *   an old version of a draft whatever its switches were then. The notice
 *   above the form names a switch that the version had in the other
 *   position; the editor changes it on purpose, on the „Közzététel” tab. A
 *   draft's version without an author leaves a published post published, so
 *   its save is refused at the author until the editor picks one or turns
 *   „Közzétéve” off (ADR 0018 §1.3).
 * - The body is read through `serve_content` when the edit page opens and
 *   for each newer version that the form shows, and a save sends it only
 *   when the editor changed it (editor.md §4.5). The version of a save that
 *   the open form made itself is not read when the save tells the body that
 *   it stored; `src/data-provider/saved-bodies.ts` lists when it does not
 *   („Mentés így is” without a body, among others). The tab is
 *   `src/resources/RecordBody.tsx`, which the page form shares. A body that
 *   the server refused to serve opens empty with a warning, and a save of a
 *   new body over it asks first (ADR 0108 Q6; research: DECISIONS R69
 *   (D325)). „Visszaállítás erre a
 *   változatra” loads the version's body too, in the editor's form
 *   (editor.md §12.4): a save of it waits until the stored body is read, and
 *   a version whose body came as `""` over a body that holds something asks
 *   before the save empties it.
 * - The labels and the author are picked among the live ones. A draft may
 *   have neither. A label that went to the trash stays on the post until the
 *   editor takes it off, so a restore brings it back (ADR 0011 §3; research:
 *   DECISIONS R48 (D208)). A published post needs a live author, so the
 *   author has the marker of a required field while „Közzétéve” is on
 *   (SHR-07).
 *
 * Every other rule is the server's alone, shown at its input in Hungarian
 * (SHR-18), as on the label form.
 */
import { useQuery, useQueryClient } from "@tanstack/react-query"
import {
  HttpError,
  required,
  useCanAccess,
  useDataProvider,
  useRecordContext,
} from "ra-core"
import { useEffect, type ReactNode } from "react"
import { useWatch } from "react-hook-form"

import { parseErrorEnvelope } from "@/api/error-envelope"
import { invalidateAccessChecks } from "@/auth/access-checks"
import type { ErrorCode } from "@/bindings/ErrorCode"
import type { PostResponse } from "@/bindings/PostResponse"
import { BooleanInput, TextInput } from "@/components/admin"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT, type MessageKey } from "@/i18n/keys"
import { AUTHORS_RESOURCE } from "@/resources/authors/author-handlers"
import { ColorInput } from "@/resources/ColorInput"
import { DateInput } from "@/resources/DateInput"
import { FormTabs, type FormTabsProps } from "@/resources/FormTabs"
import { GalleryInput } from "@/resources/GalleryInput"
import type { KeptField } from "@/resources/history/LoadedRevision"
import { ImageInput } from "@/resources/ImageInput"
import { LABELS_RESOURCE } from "@/resources/labels/label-handlers"
import { RecordPicker } from "@/resources/RecordPicker"
import { RecordContent, type RecordBodyTexts } from "@/resources/RecordBody"
import type { OwnLabels } from "@/resources/refused-values"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import { POSTS_RESOURCE } from "./post-handlers"
import { PostLink } from "./PostLink"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The label of the „Közzétéve” switch, which the notice of a loaded revision
 * shares. `resources.posts.fields.published` is „Állapot”, the draft or
 * published state that the list and the history show.
 */
const PUBLISHED_LABEL: MessageKey = "enums.post_state.published"

/**
 * What „Visszaállítás erre a változatra” leaves as the form holds it (ADR
 * 0063; research: DECISIONS R49 (D209)): the two switches, which say who sees
 * the post, not what it says. Editors restore a version to get its text back,
 * not to take the post off the website.
 */
const KEEP_ON_REVERT: readonly KeptField[] = [
  { source: "published", label: PUBLISHED_LABEL },
  { source: "featured" },
]

/**
 * What the two pickers are called. `resources.posts.fields` has `label_ids` and
 * `author_id` as the history shows them, „Címkék azonosítói” and „Szerző
 * azonosítója”.
 */
const OWN_LABELS = {
  label_ids: "resources.posts.fields.labels",
  author_id: "resources.posts.fields.author_name",
} as const satisfies OwnLabels

/** The refusals of the writer lock (ADR 0018 §1.2). */
const LOCK_REFUSALS: readonly string[] = [
  "post.published_locked",
  "post.featured_requires_publish",
] satisfies readonly ErrorCode[]

/**
 * Reads the post again when the writer lock refused its save.
 *
 * The form sends both switches as it read them, so without this every further
 * save would be refused too. `ResourceForm` keeps what was typed, an untouched
 * switch gets the stored value, and a post that was published meanwhile
 * becomes read only ({@link useAccessOfShownState}).
 *
 * @returns the `onSettled` of the edit page's save. The notification stays
 *   `ResourceEdit`'s, in `onError`.
 */
function useReadAgainWhenLocked(): (saved: unknown, error: unknown) => void {
  const queryClient = useQueryClient()
  return (_saved, error) => {
    const code =
      error instanceof HttpError
        ? parseErrorEnvelope(error.body)?.error
        : undefined
    if (code !== undefined && LOCK_REFUSALS.includes(code)) {
      // Not returned: the save would count as running until it is read.
      void queryClient.invalidateQueries({
        queryKey: [POSTS_RESOURCE, "getOne"],
      })
    }
  }
}

/**
 * Asks ra-core's access questions again when the page shows another state of
 * the post: after a save that published or unpublished it, and when a newly
 * read record brings what another editor did. ra-core keeps an answer under
 * the post's id, so a post published meanwhile would stay open for a writer.
 */
function useAccessOfShownState(): void {
  const queryClient = useQueryClient()
  const post = useRecordContext<PostResponse>()
  const id = post?.id
  const published = post?.published
  useEffect(() => {
    if (id !== undefined) {
      void invalidateAccessChecks(queryClient)
    }
  }, [queryClient, id, published])
}

/**
 * Whether the page's post may not be edited (`RECORD_RULES`).
 *
 * @returns `true` for a published post without `publish posts`; `false` on the
 *   create page, and until the question is answered.
 */
function useIsLocked(): boolean {
  const record = useRecordContext<PostResponse>()
  const { canAccess } = useCanAccess({
    action: "edit",
    resource: POSTS_RESOURCE,
    record,
  })
  return record?.id !== undefined && canAccess === false
}

/**
 * Why the form is read only, over every tab.
 *
 * @returns the notice; nothing for a post that may be edited.
 */
function LockNotice() {
  const t = useT()
  return useIsLocked() ? (
    <p className="rounded-md border p-3 text-sm">
      {t("errors.post.published_locked")}
    </p>
  ) : null
}

/**
 * The inputs of a tab that the writer lock covers whole.
 *
 * @param props - `children`: the inputs.
 * @returns the inputs, disabled for a post that may not be edited.
 */
function LockableInputs({ children }: { readonly children: ReactNode }) {
  return (
    <fieldset disabled={useIsLocked()} className="flex min-w-0 flex-col gap-4">
      {children}
    </fieldset>
  )
}

/**
 * The „Tulajdonságok” tab.
 *
 * @returns the inputs.
 */
function PostProperties() {
  const published: unknown = useWatch({ name: "published" })
  return (
    <LockableInputs>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="title"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      {/* A textarea, as in the old admin: a single-line input would drop the
          line breaks of a stored description. */}
      <TextInput
        source="description"
        multiline
        rows={4}
        helperText="resources.posts.help.description"
      />
      <DateInput
        source="date"
        validate={REQUIRED}
        helperText="resources.posts.help.date"
      />
      <RecordPicker
        source="label_ids"
        reference={LABELS_RESOURCE}
        multiple
        label={OWN_LABELS.label_ids}
        helperText="resources.posts.help.labels"
      />
      <RecordPicker
        source="author_id"
        reference={AUTHORS_RESOURCE}
        label={OWN_LABELS.author_id}
        isRequired={published === true}
        helperText="resources.posts.help.author"
      />
      <ColorInput
        source="color"
        validate={REQUIRED}
        helperText="resources.posts.help.color"
      />
    </LockableInputs>
  )
}

/**
 * The „Képek” tab.
 *
 * @returns the inputs of the index image and the gallery.
 */
function PostImages() {
  return (
    <LockableInputs>
      <ImageInput
        source="index_image"
        validate={REQUIRED}
        helperText="resources.posts.help.index_image"
      />
      <GalleryInput source="images" helperText="resources.posts.help.images" />
    </LockableInputs>
  )
}

/**
 * The „Közzététel” tab: the two switches that `publish posts` may change, and
 * the post's address on the public website, which every editor of the post
 * sees.
 *
 * @returns the switches, disabled under a notice for an editor without it,
 *   and the address.
 */
function PostPublishing() {
  const t = useT()
  const { canAccess } = useCanAccess({
    action: "publish",
    resource: POSTS_RESOURCE,
  })
  // `readOnly` and not `disabled`: react-hook-form leaves a disabled input out
  // of the save, which sends both values (`PostRequest`). The kit disables the
  // switch for either.
  const readOnly = canAccess !== true
  return (
    <>
      {canAccess === false ? (
        <p className="rounded-md border p-3 text-sm">
          {t("resources.posts.help.publish_posts_needed")}
        </p>
      ) : null}
      <BooleanInput
        source="published"
        label={PUBLISHED_LABEL}
        helperText="resources.posts.help.published"
        readOnly={readOnly}
      />
      <BooleanInput
        source="featured"
        helperText="resources.posts.help.featured"
        readOnly={readOnly}
      />
      <PostLink />
    </>
  )
}

/** The texts of the post's „Tartalom” tab. */
const POST_BODY_TEXTS: RecordBodyTexts = {
  label: "resources.posts.fields.content",
  helperText: "resources.posts.help.content",
  afterCreate: "resources.posts.content.after_create",
  loading: "resources.posts.content.loading",
  unreadable: "resources.posts.content.unreadable",
  retry: "resources.posts.content.retry",
}

/**
 * The „Tartalom” tab: the body editor on the edit page (parity POS-C02,
 * editor.md §4.5), read only under the writer lock. The create page has
 * none, because the server's create takes no body: the tab says that the
 * body is written after the first save (`RecordContent`).
 *
 * @returns the tab's content.
 */
function PostContent() {
  const locked = useIsLocked()
  return (
    <RecordContent
      resource={POSTS_RESOURCE}
      readOnly={locked}
      publicPage="post"
      texts={POST_BODY_TEXTS}
    />
  )
}

/** The form's tabs, in the old admin's order. */
const POST_TABS: FormTabsProps["tabs"] = [
  {
    name: "properties",
    label: "resources.posts.tabs.properties",
    content: <PostProperties />,
  },
  {
    name: "content",
    label: "resources.posts.tabs.content",
    content: <PostContent />,
    wide: true,
  },
  {
    name: "images",
    label: "resources.posts.tabs.images",
    content: <PostImages />,
  },
  {
    name: "publishing",
    label: "resources.posts.tabs.publishing",
    content: <PostPublishing />,
  },
]

/**
 * Today's date in Budapest, by the server's clock (ADR 0018 §1.3), never the
 * browser's: asked each time a form opens, also when „Mentés és új” opens a
 * new one on the create page (`new-form.tsx`), so that a form opened after
 * midnight gets the new day.
 *
 * @param needed - whether the form fills the date in; without it nothing is
 *   asked.
 * @returns `isPending` until the server has answered, and `date`, the day as
 *   `YYYY-MM-DD`; `undefined` when it is not needed or could not be read.
 */
function useToday(needed: boolean): {
  readonly isPending: boolean
  readonly date: string | undefined
} {
  const dataProvider = useDataProvider<AdminDataProvider>()
  const { data, isFetchedAfterMount } = useQuery({
    queryKey: [POSTS_RESOURCE, "defaults"],
    queryFn: async ({ signal }) => {
      try {
        const { data } = await dataProvider.getDefaults(POSTS_RESOURCE, {
          signal,
        })
        // A refusal that signed the user out arrives as `{ data: {} }`
        // (ra-core's useDataProvider).
        return (data.date as string | undefined) ?? null
      } catch {
        // The form opens without a date, which the editor must fill in then.
        // An answer, not an error: react-query asks again after an error when
        // the window gets the focus, and the query is pending meanwhile, so
        // the form would go away with what was typed.
        return null
      }
    },
    enabled: needed,
    // Asked when a form opens, also when the answer of the form before it is
    // still kept, and then kept only as long as the form is open: no focus or
    // reconnect asks again.
    staleTime: Infinity,
    gcTime: 0,
    refetchOnMount: "always",
    // Without a network it fails at once, as any other request, instead of
    // waiting for one.
    networkMode: "always",
  })
  // An answer kept from the form before (a „Mentés és új” on the create
  // page) waits for this form's own.
  return {
    isPending: needed && !isFetchedAfterMount,
    date: isFetchedAfterMount ? (data ?? undefined) : undefined,
  }
}

/**
 * The post form: the tabs over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page; nothing until the
 *   date to fill in is known, because a default that came later would reach a
 *   form that the editor is already typing into.
 */
function PostForm() {
  useAccessOfShownState()
  const post = useRecordContext<PostResponse>()
  const isUndated = (post?.date ?? null) === null
  const { isPending, date } = useToday(isUndated)
  if (isPending) {
    return null
  }
  return (
    <ResourceForm
      defaultValues={{
        date,
        label_ids: [],
        author_id: null,
        images: [],
        featured: false,
        published: false,
      }}
      // ra-core's default values fill in a missing field, not a `null` one, so
      // an undated draft goes into the form as a record with the date.
      record={post?.date === null ? { ...post, date: date ?? null } : post}
      keepOnRevert={KEEP_ON_REVERT}
      ownLabels={OWN_LABELS}
    >
      <LockNotice />
      <FormTabs label="resources.posts.tabs.label" tabs={POST_TABS} />
    </ResourceForm>
  )
}

/**
 * The create page of the `posts` resource.
 *
 * @returns the page.
 */
export function PostCreate() {
  return (
    <ResourceCreate>
      <PostForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `posts` resource, with the post's history.
 *
 * @returns the page.
 */
export function PostEdit() {
  const onSettled = useReadAgainWhenLocked()
  return (
    <ResourceEdit mutationOptions={{ onSettled }}>
      <PostForm />
    </ResourceEdit>
  )
}
