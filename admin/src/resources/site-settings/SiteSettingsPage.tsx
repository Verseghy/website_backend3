/**
 * The „Oldalbeállítások” screen (parity NEW-03; ADR 0019 §5): the one
 * record of the site settings, what the public site's footer shows, edited
 * in place. It has no list, no create and no delete: the resource's list page
 * is this form, which reads record 1 (`SITE_SETTINGS_ID`), and „Mentés”
 * stays on it and shows the record as stored (`ResourceForm`'s `inPlace`).
 *
 * The fields: the postal address, the phone numbers in the order the footer
 * shows them, each with a label that may be left empty, the contact e-mail
 * of the footer's contact block, the website-feedback e-mail of its bottom
 * line, and the OM identifier, six digits with their leading zeros. Every
 * field may be empty, but a phone in the list needs its number, which
 * `required()` marks (SHR-07). The other rules are the server's alone, shown
 * at their inputs in Hungarian (SHR-13, SHR-18), a phone's at its place in
 * the list (`phones.<index>.number`). The list adds a phone at its end, and
 * its arrows move one up or down.
 *
 * Before the first save the record is empty, with the version that a record
 * that was never saved has: the first save sends it back like any other
 * (ADR 0064). Under the form the history panel shows the record's
 * revisions, as on every edit page.
 */
import { required } from "ra-core"

import {
  ArrayInput,
  RemoveItemButton,
  SimpleFormIterator,
  TextInput,
} from "@/components/admin"
import { useT } from "@/i18n/keys"
import { ResourceEdit, ResourceForm } from "@/resources/ResourceForms"

import { SITE_SETTINGS_ID } from "./site-settings-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/**
 * The list of phone numbers: a number and its label in a row for each, in
 * the footer's order.
 *
 * @returns the input.
 */
function PhonesInput() {
  const t = useT()
  return (
    <ArrayInput
      source="phones"
      helperText="resources.site_settings.help.phones"
    >
      {/* A list of a few short rows: one clearing of the whole list is one
          click too many next to each row's own removal. */}
      <SimpleFormIterator
        inline
        disableClear
        // The kit's button names itself only in its tooltip, which a screen
        // reader does not reach.
        removeButton={<RemoveItemButton aria-label={t("ra.action.remove")} />}
      >
        {/* aria-required: the marker itself is hidden from screen readers. */}
        <TextInput
          source="number"
          label="resources.site_settings.phone.number"
          validate={REQUIRED}
          autoComplete="off"
          aria-required
        />
        <TextInput
          source="label"
          label="resources.site_settings.phone.label"
          autoComplete="off"
        />
      </SimpleFormIterator>
    </ArrayInput>
  )
}

/**
 * The page of the `site_settings` resource, which ra-core shows at its list
 * address, `/admin/site_settings`, and at the address of record 1, to which
 * the activity log leads.
 *
 * @returns the page: the title, the form and the history panel.
 */
export function SiteSettingsPage() {
  const t = useT()
  return (
    <ResourceEdit
      id={SITE_SETTINGS_ID}
      // A save stays here: the page is the resource's list page too.
      redirect={false}
      // The record cannot be deleted.
      actions={false}
      // The trail would lead from this page to itself.
      disableBreadcrumb
      title={t("resources.site_settings.name", { smart_count: 1 })}
    >
      <ResourceForm inPlace>
        <TextInput source="address" autoComplete="off" />
        <PhonesInput />
        <TextInput
          source="contact_email"
          type="email"
          autoComplete="off"
          helperText="resources.site_settings.help.contact_email"
        />
        <TextInput
          source="footer_email"
          type="email"
          autoComplete="off"
          helperText="resources.site_settings.help.footer_email"
        />
        <TextInput
          source="om_identifier"
          inputMode="numeric"
          autoComplete="off"
          helperText="resources.site_settings.help.om_identifier"
        />
      </ResourceForm>
    </ResourceEdit>
  )
}
