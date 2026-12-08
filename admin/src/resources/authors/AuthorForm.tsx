/**
 * The create and edit pages of the authors, „szerzők” (parity AUT-02: name,
 * required, up to 255 characters; description, up to 1024; AUT-03: image).
 *
 * Both pages show the one form. Only the name is required (SHR-07); an emptied
 * description is stored as none (SHR-09). Every other rule is the server's
 * alone, shown at its input in Hungarian (SHR-18), as on the label form.
 *
 * A new author gets its image after the first save: the upload needs the
 * author's id (`ImageInput.tsx`).
 */
import { required } from "ra-core"

import { TextInput } from "@/components/admin"
import { ImageInput } from "@/resources/ImageInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The author form: the name, the description and the image over the save
 * toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function AuthorForm() {
  return (
    <ResourceForm>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="name"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      {/* A textarea, as in the old admin: a single-line input would drop the
          line breaks of a stored description. */}
      <TextInput source="description" multiline rows={4} />
      <ImageInput source="image" />
    </ResourceForm>
  )
}

/**
 * The create page of the `authors` resource.
 *
 * @returns the page.
 */
export function AuthorCreate() {
  return (
    <ResourceCreate>
      <AuthorForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `authors` resource, with the author's history.
 *
 * @returns the page.
 */
export function AuthorEdit() {
  return (
    <ResourceEdit>
      <AuthorForm />
    </ResourceEdit>
  )
}
