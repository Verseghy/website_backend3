/**
 * The create and edit pages of the information pages, „oldalak” (parity
 * PAGE-01, PAGE-02, EDIT-01; ADR 0018 §2): one form with two tabs,
 * „Tulajdonságok”, with the page's properties, the title, the URL-név
 * (slug), the internal note, the SEO description and „Közzétéve”, and
 * „Tartalom”, with the body editor (`SiteRichTextInput`) on the edit page.
 * The copy of a page, „Másolat készítése”, is on the rows of the list
 * (`./ClonePageButton.tsx`).
 *
 * - The body is read and saved as a post's (`src/resources/RecordBody.tsx`,
 *   which the post form shares): through `serve_content` when the edit page
 *   opens and for each newer version that the form shows, sent only when
 *   the editor changed it, and not read again for the version of the open
 *   form's own save when the save tells the body that it stored. A body
 *   that the server refused to serve opens empty with a warning, and a save
 *   of a new body over it asks first (ADR 0108 Q6). The create page has no
 *   editor: the server's create takes no body, so a page gets its body at
 *   its first edit. An empty body is a body too (editor.md §4.5).
 *
 * - The slug of a new page may be left empty: the server then makes it from
 *   the title (ADR 0018 §2.3, "on create"). An edit states the slug, so on
 *   the edit page it is required, with the marker (SHR-07). A changed title
 *   never changes a slug that the form holds, so the form never fills it in
 *   itself.
 * - A published page's slug is its public address. While the form holds
 *   another slug than the stored one of a published page, a warning under
 *   the input says that the old address stops working (ADR 0018 §2.3).
 * - „Megnyitás a honlapon”, beside the title of the edit page and on each
 *   row of the list (`./PageList.tsx`), opens the stored page on the public
 *   site, at the address that the server builds (`public_url`,
 *   `domain::public_urls`), as backend1's „Open” button did on each row. The
 *   public site serves only a published page, so the button is disabled,
 *   with a hint, while the stored page is hidden (ADR 0018 §2.5).
 * - When „Közzétéve” of a published page is switched off, a warning under
 *   it names the live menu items that link the page and those under them,
 *   which the public menu then leaves out (`./PageHideWarning.tsx`, ADR 0018
 *   §2.5, §3.5).
 * - „Törlés”, beside „Megnyitás a honlapon”, moves the page to the trash; the
 *   server refuses it while a live menu item links the page, and the notice
 *   names the items (ADR 0018 §2.5).
 * - „Visszaállítás erre a változatra” loads every field of the version but
 *   „Közzétéve”, which keeps what the form holds, as the post form's switches
 *   do: restoring an old version never hides or publishes a page (ADR 0073,
 *   which extends ADR 0063 to the pages; research: DECISIONS R51 (D223)).
 *   The version's body comes in the editor's form (editor.md §12.4): a save
 *   of it waits until the stored body is read, and a version whose body came
 *   as `""` over a body that holds something asks before the save empties
 *   it. A version from before the page had a body in its history loads the
 *   empty body.
 *
 * `required()` gives the title, and the slug of an edit, the marker
 * (SHR-07). Every other rule is the server's alone, shown at its input in
 * Hungarian (SHR-18), as on the label form: the lengths, which the server
 * counts in characters, the slug's form, and the slug that another live page
 * has (`409 page.slug_taken`).
 */
import { ExternalLink } from "lucide-react"
import { required, useRecordContext } from "ra-core"
import { useId } from "react"
import { useWatch } from "react-hook-form"

import type { PageResponse } from "@/bindings/PageResponse"
import { BooleanInput, TextInput } from "@/components/admin"
import { Button, buttonVariants } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"
import { FormTabs, type FormTabsProps } from "@/resources/FormTabs"
import type { KeptField } from "@/resources/history/LoadedRevision"
import { RecordContent, type RecordBodyTexts } from "@/resources/RecordBody"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"
import { MoveToTrashButton } from "@/resources/trash/TrashButtons"

import { PAGES_RESOURCE } from "./page-handlers"
import { PageHideWarning } from "./PageHideWarning"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The label of „Közzétéve”: the field's own label, „Állapot”, names the list
 * column, which shows the state in words.
 */
const PUBLISHED_LABEL: MessageKey = "enums.page_state.published"

/**
 * What a loaded version leaves as the form holds it (ADR 0073): whether the
 * public site shows the page.
 */
const KEEP_ON_REVERT: readonly KeptField[] = [
  { source: "published", label: PUBLISHED_LABEL },
]

/** A new page is hidden until the editor publishes it (ADR 0018 §2.2). */
const DEFAULT_VALUES = { published: false }

/** The text of „Megnyitás a honlapon”. */
const OPEN_ON_SITE = "resources.pages.open_on_site" satisfies MessageKey

/** Why „Megnyitás a honlapon” is disabled for a hidden page. */
const OPEN_ON_SITE_HIDDEN =
  "resources.pages.open_on_site_hidden" satisfies MessageKey

/**
 * Tells whether the slug that the form holds would move a stored page.
 *
 * @param typed - the slug input's value: a string, or `null` once emptied.
 * @param stored - the stored page's slug.
 * @returns `true` when the typed slug, trimmed as the server trims it, is
 *   neither empty nor the stored one. An empty slug moves nothing: an edit
 *   cannot save it, since only a create makes a slug from the title
 *   (ADR 0018 §2.3), and the required input says so.
 */
export function movesSlug(typed: unknown, stored: string): boolean {
  if (typeof typed !== "string") {
    return false
  }
  const slug = typed.trim()
  return slug !== "" && slug !== stored
}

/**
 * The warning under the slug input of a published page whose slug the form
 * changes.
 *
 * @returns a status line, empty unless the stored page is published and the
 *   form holds another slug. It is always there, because a screen reader
 *   announces only a change inside it.
 */
function SlugChangeWarning() {
  const t = useT()
  const page = useRecordContext<PageResponse>()
  const typed: unknown = useWatch({ name: "slug" })
  const warns =
    page?.id !== undefined && page.published && movesSlug(typed, page.slug)
  return (
    <p role="status" className="text-sm text-destructive">
      {warns ? t("resources.pages.slug_change_warning") : null}
    </p>
  )
}

/**
 * „Megnyitás a honlapon”: the stored page of the surrounding record context
 * on the public site, in a new tab.
 *
 * @param props.inRow - `true` on a row of the list, where the hint of a
 *   hidden page is the button's tooltip and its description, because the
 *   row's „Rejtett” already shows the state; otherwise the hint is a line
 *   under the button, as beside the title of the edit page.
 * @returns a link that looks like a button for a published page; for a
 *   hidden one, a disabled button with the hint why; nothing before the page
 *   is read.
 */
export function OpenOnSiteButton({
  inRow = false,
}: {
  readonly inRow?: boolean
}) {
  const t = useT()
  const hintId = useId()
  const page = useRecordContext<PageResponse>()
  if (page === undefined) {
    return null
  }
  if (!page.published) {
    const button = (
      <Button
        type="button"
        variant="outline"
        disabled
        // A disabled button takes no focus, so its own tooltip carries the
        // hint in a row; beside the edit form the hint is a line of text.
        title={inRow ? t(OPEN_ON_SITE_HIDDEN) : undefined}
        aria-describedby={inRow ? undefined : hintId}
      >
        <ExternalLink aria-hidden />
        {t(OPEN_ON_SITE)}
      </Button>
    )
    return inRow ? (
      button
    ) : (
      <div className="flex flex-col items-end gap-1">
        {button}
        <p id={hintId} className="text-sm text-muted-foreground">
          {t(OPEN_ON_SITE_HIDDEN)}
        </p>
      </div>
    )
  }
  return (
    <a
      href={page.public_url}
      // A tab of its own: the form or the list may hold what the editor
      // typed.
      target="_blank"
      rel="noopener noreferrer"
      className={buttonVariants({ variant: "outline" })}
    >
      <ExternalLink aria-hidden />
      {t(OPEN_ON_SITE)}
    </a>
  )
}

/**
 * The „Tulajdonságok” tab: the five properties.
 *
 * @param props.edit - `true` on the edit page, where the slug is required
 *   (ADR 0018 §2.3 makes one from the title only on create), with its own
 *   help text.
 * @returns the tab's content.
 */
function PageProperties({ edit }: { readonly edit: boolean }) {
  return (
    <>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="title"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      <div className="flex flex-col gap-1">
        {edit ? (
          <TextInput
            source="slug"
            validate={REQUIRED}
            autoComplete="off"
            aria-required
            helperText="resources.pages.help.slug_edit"
          />
        ) : (
          <TextInput
            source="slug"
            autoComplete="off"
            helperText="resources.pages.help.slug"
          />
        )}
        <SlugChangeWarning />
      </div>
      <TextInput
        source="internal_note"
        autoComplete="off"
        helperText="resources.pages.help.internal_note"
      />
      <TextInput
        source="seo_description"
        multiline
        rows={3}
        helperText="resources.pages.help.seo_description"
      />
      <div className="flex flex-col gap-1">
        <BooleanInput
          source="published"
          label={PUBLISHED_LABEL}
          helperText="resources.pages.help.published"
        />
        <PageHideWarning />
      </div>
    </>
  )
}

/** The texts of the page's „Tartalom” tab. */
const PAGE_BODY_TEXTS: RecordBodyTexts = {
  label: "resources.pages.fields.content",
  helperText: "resources.pages.help.content",
  afterCreate: "resources.pages.content.after_create",
  loading: "resources.pages.content.loading",
  unreadable: "resources.pages.content.unreadable",
  retry: "resources.pages.content.retry",
}

/**
 * The form's tabs.
 *
 * @param edit - `true` on the edit page.
 * @returns „Tulajdonságok” and „Tartalom”, the body editor (parity PAGE-02,
 *   EDIT-01), which the create page replaces with the text that the body
 *   is written after the first save, as the post form does.
 */
function pageTabs(edit: boolean): FormTabsProps["tabs"] {
  return [
    {
      name: "properties",
      label: "resources.pages.tabs.properties",
      content: <PageProperties edit={edit} />,
    },
    {
      name: "content",
      label: "resources.pages.tabs.content",
      content: (
        <RecordContent
          resource={PAGES_RESOURCE}
          publicPage="page"
          texts={PAGE_BODY_TEXTS}
        />
      ),
      wide: true,
    },
  ]
}

/** The tabs of the create page and of the edit page, made once. */
const CREATE_TABS = pageTabs(false)
const EDIT_TABS = pageTabs(true)

/**
 * The page form: the tabs over the save toolbar.
 *
 * @param props.edit - `true` on the edit page (`pageTabs`).
 * @returns the form of the surrounding create or edit page.
 */
function PageForm({ edit }: { readonly edit: boolean }) {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES} keepOnRevert={KEEP_ON_REVERT}>
      <FormTabs
        label="resources.pages.tabs.label"
        tabs={edit ? EDIT_TABS : CREATE_TABS}
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `pages` resource.
 *
 * @returns the page.
 */
export function PageCreate() {
  return (
    <ResourceCreate>
      <PageForm edit={false} />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `pages` resource, with „Megnyitás a honlapon”,
 * „Törlés” and the page's history.
 *
 * @returns the page.
 */
export function PageEdit() {
  return (
    <ResourceEdit
      actions={
        // items-start: a hidden page's „Megnyitás a honlapon” has its hint
        // under it.
        <div className="flex flex-wrap items-start justify-end gap-2">
          <OpenOnSiteButton />
          <MoveToTrashButton leadsToList />
        </div>
      }
    >
      <PageForm edit />
    </ResourceEdit>
  )
}
