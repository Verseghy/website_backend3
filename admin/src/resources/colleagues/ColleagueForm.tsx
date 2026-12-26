/**
 * The create and edit pages of the colleagues, „munkatársak” (parity COL-02:
 * the name, required, up to 255 characters; the jobs, the subjects, the roles
 * and the awards, up to 2,048 characters each; the category, required, one
 * of the five headings of the public page; COL-03: the image; COL-04: the
 * awards one per line).
 *
 * - The free texts are textareas, as in the old admin: the public page keeps
 *   their line breaks, and splits the awards on them, which the help text
 *   under the awards says (COL-04). The server trims each text at its ends
 *   and keeps the line breaks inside; an emptied one is stored as none
 *   (SHR-09).
 * - The category is one of five radio buttons, named as the public page's
 *   headings (`enums.colleague_category`, ADR 0021 §6), in their order. A
 *   new colleague has none chosen: every heading is a real choice, and a
 *   default would file a colleague under it unnoticed.
 *
 * - The image is the shared `ImageInput`, as on the author form: it shows,
 *   replaces and clears the image, and refuses a wrong type or size at once
 *   (SHR-15, SHR-17). A chosen file is uploaded on the save, before the other
 *   fields; on the create page, once the colleague exists (research:
 *   DECISIONS R47 (D205)). Its place is the old admin's, under the name.
 *
 * `required()` gives the name and the category the marker (SHR-07). Every
 * other rule is the server's alone, shown at its input in Hungarian
 * (SHR-18), as on the author form. The edit page ends with the colleague's
 * history (`ResourceEdit`). Its „Törlés”, which `ResourceEdit` shows to an
 * account that may delete colleagues, asks first and then moves the
 * colleague to the trash, image included, and opens the list (parity COL-05,
 * `../trash/TrashButtons.tsx`). A replaced or cleared image's file stays
 * until the colleague's permanent delete.
 */
import { required } from "ra-core"

import { RadioButtonGroupInput, TextInput } from "@/components/admin"
import { useT, type MessageKey } from "@/i18n/keys"
import { ImageInput } from "@/resources/ImageInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import { COLLEAGUE_CATEGORIES } from "./colleague-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The categories as the radio buttons offer them, in the order of the public
 * page's headings; ra-core translates the names.
 */
const CATEGORY_CHOICES = COLLEAGUE_CATEGORIES.map((category) => ({
  id: category,
  name: `enums.colleague_category.${category}` satisfies MessageKey,
}))

/**
 * The colleague form: the name, the image, the four free texts and the
 * category over the save toolbar, in the old admin's order.
 *
 * @returns the form of the surrounding create or edit page.
 */
function ColleagueForm() {
  const t = useT()
  return (
    <ResourceForm>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="name"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      <ImageInput source="image" />
      {/* Textareas: a single-line input would drop the line breaks of a
          stored text. */}
      <TextInput source="jobs" multiline rows={3} />
      <TextInput source="subjects" multiline rows={3} />
      <TextInput source="roles" multiline rows={3} />
      <RadioButtonGroupInput
        source="category"
        choices={CATEGORY_CHOICES}
        validate={REQUIRED}
        // The kit shows no label, and so no marker, unless one is given.
        label="resources.colleagues.fields.category"
        // The visible label names no labelable element, so the group gets
        // the same name for screen readers.
        aria-label={t("resources.colleagues.fields.category")}
        aria-required
      />
      <TextInput
        source="awards"
        multiline
        rows={5}
        helperText="resources.colleagues.help.awards"
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `colleagues` resource.
 *
 * @returns the page.
 */
export function ColleagueCreate() {
  return (
    <ResourceCreate>
      <ColleagueForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `colleagues` resource, with the colleague's history.
 *
 * @returns the page.
 */
export function ColleagueEdit() {
  return (
    <ResourceEdit>
      <ColleagueForm />
    </ResourceEdit>
  )
}
