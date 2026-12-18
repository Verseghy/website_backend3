/**
 * The create and edit pages of the Diáktoll issues, „Diáktoll-számok”
 * (parity NEW-04; ADR 0019 §5): a title, required, up to 255 characters; the
 * issue's day, required; its PDF, required, a PDF of the media library in
 * `uploads/diaktoll`; a cover image of the library, optional; and whether
 * the public site lists it, off on a new issue.
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `DiaktollIssueRequest`. The two files are `LibraryFileInput`s, whose picker
 * needs `manage media` (ADR 0019 §5). An account without it keeps the stored
 * files, and so cannot add an issue, whose PDF is required: the create
 * page's PDF help text says so. The PDF's picker opens on
 * `uploads/diaktoll` and refuses a file outside it at once
 * ({@link diaktollPdfRefusal}), with the server's message for it. Whether a
 * file holds a PDF only the server can tell, at the save
 * (`field_not_pdf`), and so whether it is still in the library
 * (`field_missing_library_file`); both are shown at the PDF's input.
 * `required()` gives the required fields their marker (SHR-07) and catches
 * an empty one before a request; every other rule is the server's alone,
 * shown at its input in Hungarian (SHR-18), such as the title's length,
 * which the server counts in characters and ra-core's `maxLength` in UTF-16
 * units.
 *
 * „Visszaállítás erre a változatra” loads every field of the revision but
 * `published`, which keeps what the form holds, as a post's and a page's
 * publishing switches do (ADR 0092, which extends ADR 0063 and ADR 0073 to
 * the Diáktoll issues): restoring an old version never lists or hides an
 * issue on the public site by itself, and the notice above the form names
 * „Közzétéve” when the revision had it otherwise.
 */
import { required } from "ra-core"

import type { MediaEntryResponse } from "@/bindings/MediaEntryResponse"
import { BooleanInput, TextInput } from "@/components/admin"
import { useT, type MessageKey } from "@/i18n/keys"
import { DateInput } from "@/resources/DateInput"
import type { KeptField } from "@/resources/history/LoadedRevision"
import { LibraryFileInput } from "@/resources/LibraryFileInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import {
  DIAKTOLL_FOLDER,
  diaktollPdfRefusal,
  type PdfRefusal,
} from "./diaktoll-pdf"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The label of the publishing switch, the state it turns on. */
const PUBLISHED_LABEL: MessageKey = "resources.diaktoll_issues.state.published"

/**
 * The field that a revert leaves as the form holds it: whether the public
 * site lists the issue, which says who sees it, not what it holds
 * (ADR 0092). The notice names it by its switch, „Közzétéve”, since its field
 * label, „Állapot”, names the list column.
 */
const KEEP_ON_REVERT: readonly KeptField[] = [
  { source: "published", label: PUBLISHED_LABEL },
]

/**
 * A new issue is hidden until the editor publishes it, as the column's
 * default (ADR 0019 §5), and has no cover. ra-core puts a stored record over
 * these.
 */
const DEFAULT_VALUES = { published: false, cover_image: null }

/**
 * Says why a picked file cannot be the issue's PDF, in the picker.
 *
 * @param props.refusal - the refusal of {@link diaktollPdfRefusal}.
 * @returns the message.
 */
function PdfRefusalMessage({ refusal }: { readonly refusal: PdfRefusal }) {
  const t = useT()
  return (
    <p className="text-sm text-destructive">{t(refusal.key, refusal.values)}</p>
  )
}

/**
 * Judges a picked file as the issue's PDF, as the picker's `refuse` asks.
 *
 * @param file - the picked entry of the library.
 * @returns the refusal to show, or `undefined` to take the file.
 */
function refusePdf(file: MediaEntryResponse) {
  const refusal = diaktollPdfRefusal(file.id)
  return refusal === undefined ? undefined : (
    <PdfRefusalMessage refusal={refusal} />
  )
}

/**
 * The issue form: the five fields over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function DiaktollIssueForm() {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES} keepOnRevert={KEEP_ON_REVERT}>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="title"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      <DateInput
        source="date"
        validate={REQUIRED}
        invalidMessage="app.form.invalid_day"
        helperText="resources.diaktoll_issues.help.date"
      />
      <LibraryFileInput
        source="pdf"
        kind="pdf"
        validate={REQUIRED}
        initialFolder={DIAKTOLL_FOLDER}
        refuse={refusePdf}
        helperText="resources.diaktoll_issues.help.pdf"
        noPickerHelperText="resources.diaktoll_issues.help.pdf_no_picker"
        noPickerEmptyHelperText="resources.diaktoll_issues.help.pdf_no_picker_empty"
      />
      <LibraryFileInput
        source="cover_image"
        kind="image"
        initialFolder={DIAKTOLL_FOLDER}
        helperText="resources.diaktoll_issues.help.cover_image"
        noPickerHelperText="resources.diaktoll_issues.help.cover_image_no_picker"
      />
      <BooleanInput
        source="published"
        label={PUBLISHED_LABEL}
        helperText="resources.diaktoll_issues.help.published"
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `diaktoll_issues` resource.
 *
 * @returns the page.
 */
export function DiaktollIssueCreate() {
  return (
    <ResourceCreate>
      <DiaktollIssueForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `diaktoll_issues` resource.
 *
 * @returns the page.
 */
export function DiaktollIssueEdit() {
  return (
    <ResourceEdit>
      <DiaktollIssueForm />
    </ResourceEdit>
  )
}
