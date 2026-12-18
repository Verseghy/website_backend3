/**
 * The create and edit pages of the labels, „címkék” (parity LBL-02: name,
 * required, up to 64 characters; colour, required, `#rrggbb`, with a
 * picker).
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `LabelRequest`. `required()` gives the two fields their marker (SHR-07)
 * and catches an empty one before a request. Every other rule is the
 * server's alone, shown at its input in Hungarian (SHR-18): the length,
 * which the server counts in characters and ra-core's `maxLength` in
 * UTF-16 units, the colour's form, and the name that another label has
 * (`409 label.name_taken`).
 *
 * The edit page's „Törlés” asks first and says how many live posts use the
 * label (`LABEL_DELETE`, parity LBL-04).
 */
import { required } from "ra-core"

import { TextInput } from "@/components/admin"
import { ColorInput } from "@/resources/ColorInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"
import { MoveToTrashButton } from "@/resources/trash/TrashButtons"

import { LABEL_DELETE } from "./LabelUsage"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The label form: the name and the colour over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function LabelForm() {
  return (
    <ResourceForm>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="name"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      <ColorInput source="color" validate={REQUIRED} />
    </ResourceForm>
  )
}

/**
 * The create page of the `labels` resource.
 *
 * @returns the page.
 */
export function LabelCreate() {
  return (
    <ResourceCreate>
      <LabelForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `labels` resource.
 *
 * @returns the page.
 */
export function LabelEdit() {
  return (
    <ResourceEdit
      actions={<MoveToTrashButton leadsToList consequence={LABEL_DELETE} />}
    >
      <LabelForm />
    </ResourceEdit>
  )
}
