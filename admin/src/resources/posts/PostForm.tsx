/**
 * The create and edit pages of the posts, „bejegyzések” (parity POS-F01,
 * POS-H11, POS-H14, SHR-06, SHR-08; ADR 0018 §1): one form with the old
 * admin's tabs, „Tulajdonságok”, „Tartalom”, „Képek” and „Közzététel”. Only
 * the first one has its inputs: the title, the short description, the date,
 * the labels, the author and the colour. The other tabs come with their own
 * slices.
 *
 * - The date is required on every save. A new post, and a draft without a
 *   date, open with today's date in Europe/Budapest filled in (ADR 0018
 *   §1.3). It is the server's day: the browser's clock or zone may be wrong.
 *   That writes nothing: the date is stored with the first save.
 * - Only a draft can be edited yet. Every way here is hidden on a published
 *   post, and one opened by its address is shown read only.
 * - The labels and the author are picked among the live ones. A draft may
 *   have neither. A label that went to the trash stays on the post until the
 *   editor takes it off, so a restore brings it back (ADR 0011 §3).
 *
 * Every other rule is the server's alone, shown at its input in Hungarian
 * (SHR-18), as on the label form.
 */
import { useQuery } from "@tanstack/react-query"
import {
  required,
  useCanAccess,
  useDataProvider,
  useRecordContext,
} from "ra-core"

import type { PostResponse } from "@/bindings/PostResponse"
import { TextInput } from "@/components/admin"
import type { AdminDataProvider } from "@/data-provider/data-provider"
import { useT } from "@/i18n/keys"
import { AUTHORS_RESOURCE } from "@/resources/authors/author-handlers"
import { ColorInput } from "@/resources/ColorInput"
import { DateInput } from "@/resources/DateInput"
import { FormTabs, type FormTabsProps } from "@/resources/FormTabs"
import { LABELS_RESOURCE } from "@/resources/labels/label-handlers"
import { RecordPicker } from "@/resources/RecordPicker"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import { POSTS_RESOURCE } from "./post-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * Whether the page's post may not be edited (`RECORD_RULES`).
 *
 * @returns `true` for a published post; `false` on the create page, and until
 *   the question is answered.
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
 * The „Tulajdonságok” tab.
 *
 * @returns the inputs, disabled under a notice for a post that may not be
 *   edited.
 */
function PostProperties() {
  const t = useT()
  const isLocked = useIsLocked()
  return (
    <>
      {isLocked ? (
        <p className="rounded-md border p-3 text-sm">
          {t("errors.post.published_locked")}
        </p>
      ) : null}
      <fieldset disabled={isLocked} className="flex min-w-0 flex-col gap-4">
        {/* aria-required: the marker itself is hidden from screen readers. */}
        <TextInput
          source="title"
          validate={REQUIRED}
          autoComplete="off"
          aria-required
        />
        {/* A textarea, as in the old admin: a single-line input would drop
            the line breaks of a stored description. */}
        <TextInput
          source="description"
          multiline
          rows={4}
          helperText="resources.posts.help.description"
        />
        <DateInput
          source="date"
          validate={REQUIRED}
          invalidMessage="app.form.invalid_day"
          helperText="resources.posts.help.date"
        />
        <RecordPicker
          source="label_ids"
          reference={LABELS_RESOURCE}
          multiple
          label="resources.posts.fields.labels"
          helperText="resources.posts.help.labels"
        />
        <RecordPicker
          source="author_id"
          reference={AUTHORS_RESOURCE}
          label="resources.posts.fields.author_name"
          helperText="resources.posts.help.author"
        />
        <ColorInput
          source="color"
          validate={REQUIRED}
          helperText="resources.posts.help.color"
        />
      </fieldset>
    </>
  )
}

/**
 * What a tab shows until its slice fills it.
 *
 * @returns the notice.
 */
function ComingTab() {
  const t = useT()
  return (
    <p className="text-sm text-muted-foreground">
      {t("resources.posts.tabs.coming")}
    </p>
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
    content: <ComingTab />,
  },
  {
    name: "images",
    label: "resources.posts.tabs.images",
    content: <ComingTab />,
  },
  {
    name: "publishing",
    label: "resources.posts.tabs.publishing",
    content: <ComingTab />,
  },
]

/**
 * Today's date in Budapest, by the server's clock.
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
  const { data, isLoading } = useQuery({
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
    // Asked when a form opens, and kept only as long as it is open.
    staleTime: Infinity,
    gcTime: 0,
    // Without a network it fails at once, as any other request, instead of
    // waiting for one.
    networkMode: "always",
  })
  return { isPending: isLoading, date: data ?? undefined }
}

/**
 * The post form: the tabs over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page; nothing until the
 *   date to fill in is known, because a default that came later would reach a
 *   form that the editor is already typing into.
 */
function PostForm() {
  const post = useRecordContext<PostResponse>()
  const isUndated = (post?.date ?? null) === null
  const { isPending, date } = useToday(isUndated)
  if (isPending) {
    return null
  }
  return (
    <ResourceForm
      defaultValues={{ date, label_ids: [], author_id: null }}
      // ra-core's default values fill in a missing field, not a `null` one, so
      // an undated draft goes into the form as a record with the date.
      record={post?.date === null ? { ...post, date: date ?? null } : post}
    >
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
  return (
    <ResourceEdit>
      <PostForm />
    </ResourceEdit>
  )
}
