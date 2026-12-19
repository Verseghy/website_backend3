/**
 * The create and edit pages of the home page's notices, „értesítések”
 * (parity NEW-01, ADR 0019 §5: the message, required plain text; the link,
 * optional, a path of the public site or an absolute address; the priority,
 * low, medium or high; the end of the visibility, optional).
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `NoticeRequest`. The message is a text area: the server keeps its line
 * breaks. The priority is three radio buttons, and a new notice starts with
 * the lowest. The end of the visibility is a `WallTimeInput`, as an event's
 * start and end: Budapest's time, shown and typed as `2026. 10. 24. 14:05`
 * on the 24-hour clock whatever the browser's language and time zone, and
 * sent as typed, never converted; the server converts it to the instant that
 * it stores (ADR 0010, as ADR 0097 §3 amends its "Wire formats",
 * ADR 0021 §5; research: DECISIONS R62 (D279)). A day picked in its calendar
 * gets 23:59, so that the notice shows to the end of that day; an empty
 * field means that the notice never ends.
 *
 * `required()` gives the message and the priority their marker (SHR-07) and
 * catches an empty one before a request; the date and time input also
 * refuses a text that names no time. Every other rule is the server's alone,
 * shown at its input in Hungarian (SHR-18): the lengths, which the server
 * counts in characters, the link's two shapes, checked in `domain::notices`
 * (`field_invalid_link`), and a time that the clocks skip when summer time
 * starts (`field_invalid_time`, as for an event's times).
 *
 * The edit page ends with the history panel, „Előzmények”, whose revisions
 * show the end as the wall time that the form holds. Its „Visszaállítás
 * erre a változatra” fills every field of the revision but the end of the
 * visibility, which keeps what the form holds: it says until when the home
 * page shows the notice, not what the notice says, so an old text brought
 * back does not take the notice off the home page or bring back an end that
 * has passed (ADR 0097, which amends ADR 0092; research: DECISIONS R62
 * (D280)). The notice above the form names the field by its label,
 * „Látható eddig”, while the form holds another end than the revision. Its
 * „Törlés”, which `ResourceEdit` shows to an account that may delete
 * notices, asks first and then moves the notice to the trash and opens the
 * list (parity NEW-05, `../trash/TrashButtons.tsx`).
 */
import { required } from "ra-core"

import type { NoticeRequest } from "@/bindings/NoticeRequest"
import { RadioButtonGroupInput, TextInput } from "@/components/admin"
import { useT, type MessageKey } from "@/i18n/keys"
import type { KeptField } from "@/resources/history/LoadedRevision"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"
import { WallTimeInput } from "@/resources/WallTimeInput"

import { NOTICE_PRIORITIES } from "./notice-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The time that a picked day gets on an empty end: the day's last minute. */
const WHOLE_DAY_END = "23:59:00"

/**
 * The field that a revert leaves as the form holds it: the end of the
 * visibility, which says until when the home page shows the notice, not
 * what it says (ADR 0097, which amends ADR 0092; research: DECISIONS
 * R62 (D280)). Its input's own label, „Látható eddig”, names it in the
 * notice.
 */
const KEEP_ON_REVERT: readonly KeptField[] = [{ source: "visible_until" }]

/**
 * The priorities as the radio buttons offer them; ra-core translates the
 * names.
 */
const PRIORITY_CHOICES = NOTICE_PRIORITIES.map((priority) => ({
  id: priority,
  name: `enums.notice_priority.${priority}` satisfies MessageKey,
}))

/**
 * A new notice has the lowest priority until the editor picks another, so
 * the radio buttons always hold one. ra-core puts a stored record over
 * these, so an edit keeps the notice's own priority.
 */
const DEFAULT_VALUES = {
  priority: "low",
} as const satisfies Partial<NoticeRequest>

/**
 * The priority's radio buttons, under the field's label with its marker.
 *
 * @returns the input.
 */
function PriorityInput() {
  const t = useT()
  return (
    <RadioButtonGroupInput
      source="priority"
      choices={PRIORITY_CHOICES}
      validate={REQUIRED}
      label="resources.notices.fields.priority"
      helperText="resources.notices.help.priority"
      // The visible label names no labelable element, so the group gets the
      // same name for screen readers; the marker is hidden from them too.
      aria-label={t("resources.notices.fields.priority")}
      aria-required
      row
    />
  )
}

/**
 * The notice form: the message, the link, the priority and the end of the
 * visibility over the save toolbar, in the order of the server's checks.
 *
 * @returns the form of the surrounding create or edit page.
 */
function NoticeForm() {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES} keepOnRevert={KEEP_ON_REVERT}>
      {/* aria-required: the marker itself is hidden from screen readers.
          multiline: a textarea, which keeps the line breaks of a stored
          message. */}
      <TextInput
        source="message"
        validate={REQUIRED}
        multiline
        rows={3}
        helperText="resources.notices.help.message"
        aria-required
      />
      <TextInput
        source="link"
        autoComplete="off"
        helperText="resources.notices.help.link"
      />
      <PriorityInput />
      <WallTimeInput
        source="visible_until"
        pickedTime={WHOLE_DAY_END}
        helperText="resources.notices.help.visible_until"
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `notices` resource.
 *
 * @returns the page.
 */
export function NoticeCreate() {
  return (
    <ResourceCreate>
      <NoticeForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `notices` resource.
 *
 * @returns the page.
 */
export function NoticeEdit() {
  return (
    <ResourceEdit>
      <NoticeForm />
    </ResourceEdit>
  )
}
