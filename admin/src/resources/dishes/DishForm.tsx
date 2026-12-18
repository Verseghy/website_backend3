/**
 * The create and edit pages of the canteen's dishes, „ételek” (parity
 * DSH-02: a name, required, up to 64 characters, and a course, required, one
 * of „Leves”, „Főétel” and „Desszert”; ADR 0018 §4.1).
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `DishRequest`. The course is a group of three radio buttons, in the order
 * of a meal, with „Leves” chosen on a new dish, as backend1's form had it
 * (DSH-02 is a port; SHR-08: explicit defaults). An edit shows the stored
 * course instead. `required()` gives both fields their marker (SHR-07) and
 * catches an empty name before a request. Every other rule is the server's
 * alone, shown at its input in Hungarian (SHR-18): the name's length, which
 * the server counts in characters and ra-core's `maxLength` in UTF-16 units,
 * and a course that is `null`, which no form here sends. A name that another
 * dish has is saved like any other: names are not unique (DSH-03).
 */
import { required } from "ra-core"

import type { DishRequest } from "@/bindings/DishRequest"
import { RadioButtonGroupInput, TextInput } from "@/components/admin"
import { useT, type MessageKey } from "@/i18n/keys"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import { DISH_COURSES } from "./dish-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The courses as the radio buttons offer them; ra-core translates the names. */
const COURSE_CHOICES = DISH_COURSES.map((course) => ({
  id: course,
  name: `enums.dish_course.${course}` satisfies MessageKey,
}))

/**
 * A new dish is a soup until the editor picks another course: backend1's
 * course select offered no empty choice, so its first course, the soup, was
 * always chosen. ra-core puts a stored record over these, so an edit keeps
 * the dish's own course.
 */
const DEFAULT_VALUES = {
  course: "soup",
} as const satisfies Partial<DishRequest>

/**
 * The course's radio buttons, under the field's label with its marker.
 *
 * @returns the input.
 */
function CourseInput() {
  const t = useT()
  return (
    <RadioButtonGroupInput
      source="course"
      choices={COURSE_CHOICES}
      validate={REQUIRED}
      label="resources.dishes.fields.course"
      // The visible label names no labelable element, so the group gets the
      // same name for screen readers; the marker is hidden from them too.
      aria-label={t("resources.dishes.fields.course")}
      aria-required
      row
    />
  )
}

/**
 * The dish form: the name and the course over the save toolbar.
 *
 * @returns the form of the surrounding create or edit page.
 */
function DishForm() {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES}>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="name"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      <CourseInput />
    </ResourceForm>
  )
}

/**
 * The create page of the `dishes` resource.
 *
 * @returns the page.
 */
export function DishCreate() {
  return (
    <ResourceCreate>
      <DishForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `dishes` resource.
 *
 * @returns the page.
 */
export function DishEdit() {
  return (
    <ResourceEdit>
      <DishForm />
    </ResourceEdit>
  )
}
