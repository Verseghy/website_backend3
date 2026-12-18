/**
 * The create and edit pages of the school calendar's events, „események”
 * (parity EVT-02: title, required, up to 255 characters; description, up to
 * 1024; colour, required, `#rrggbb`, with a picker; start and end, required,
 * the end not before the start; EVT-03: Budapest wall times, a whole-day
 * event entered as 00:00 to 23:59).
 *
 * Both pages show the one form, since `POST` and `PUT` take the same
 * `EventRequest`. The start and the end are `WallTimeInput`s: Budapest's
 * time, shown and typed as `2026. 10. 24. 14:05` on the 24-hour clock
 * whatever the browser's language and time zone, and sent as typed, never
 * converted (ADR 0010, ADR 0021 §5). A day picked in the calendar of an
 * empty start gets 00:00, and that of an empty end 23:59, so that a
 * whole-day event takes two picks; the help texts under both inputs say so.
 *
 * `required()` gives the title, the colour, the start and the end their
 * marker (SHR-07) and catches an empty one before a request; the date and
 * time inputs also refuse a text that names no time. Every other rule is the
 * server's alone, shown at its input in Hungarian (SHR-18): the lengths,
 * which the server counts in characters, the colour's form, a time that the
 * clocks skip when summer time starts (`field_invalid_time`) and an end
 * before the start (`event.ends_before_start`), which the server compares as
 * instants, so the repeated autumn hour needs no rule here.
 *
 * The edit page ends with the history panel, „Előzmények”, whose revisions
 * show the start and the end as the wall times that the form holds. Its
 * „Törlés”, which `ResourceEdit` shows to an account that may delete events,
 * asks first and then moves the event to the trash and opens the list
 * (parity EVT-04, `../trash/TrashButtons.tsx`).
 */
import { required } from "ra-core"

import { TextInput } from "@/components/admin"
import { ColorInput } from "@/resources/ColorInput"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"
import { WallTimeInput } from "@/resources/WallTimeInput"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The time that a picked day gets on an empty start: a whole day's first. */
const WHOLE_DAY_START = "00:00:00"

/** The time that a picked day gets on an empty end: a whole day's last. */
const WHOLE_DAY_END = "23:59:00"

/**
 * The event form: the title, the description, the colour, the start and the
 * end over the save toolbar, in the order of the server's checks.
 *
 * @returns the form of the surrounding create or edit page.
 */
function EventForm() {
  return (
    <ResourceForm>
      {/* aria-required: the marker itself is hidden from screen readers. */}
      <TextInput
        source="title"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
      />
      {/* multiline: a textarea, which keeps the line breaks of a stored
          description. */}
      <TextInput source="description" multiline rows={4} />
      <ColorInput source="color" validate={REQUIRED} />
      <WallTimeInput
        source="starts_at"
        validate={REQUIRED}
        pickedTime={WHOLE_DAY_START}
        helperText="resources.events.help.starts_at"
      />
      <WallTimeInput
        source="ends_at"
        validate={REQUIRED}
        pickedTime={WHOLE_DAY_END}
        helperText="resources.events.help.ends_at"
      />
    </ResourceForm>
  )
}

/**
 * The create page of the `events` resource.
 *
 * @returns the page.
 */
export function EventCreate() {
  return (
    <ResourceCreate>
      <EventForm />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `events` resource.
 *
 * @returns the page.
 */
export function EventEdit() {
  return (
    <ResourceEdit>
      <EventForm />
    </ResourceEdit>
  )
}
