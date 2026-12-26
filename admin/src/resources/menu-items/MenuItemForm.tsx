/**
 * The create and edit forms of the Információk menü's items, „menüpontok”
 * (parity MENU-01, MENU-02; ADR 0018 §3), which the details pane of the
 * tree screen shows (`./MenuTree.tsx`, ADR 0018 §3.4): the name, the kind,
 * and the one target that the kind uses.
 *
 * - The kind is one of three radio buttons: „Oldal”, a page of the site,
 *   chosen with the page picker by its title; „Belső link”, a path of the
 *   site such as `/misc/colleagues`; „Külső link”, the full address of
 *   another site. Only the target that the kind uses is shown and sent
 *   (`menuItemEditRequest`), so switching the kind back and forth keeps what
 *   was typed. A hidden page may be chosen; the help text says that the
 *   public menu leaves the item out until the page is published.
 * - A new item goes last into its menücsoport, or onto the top level
 *   (ADR 0018 §3.3), which the generic tree's parent picker offers
 *   (`src/components/tree/TreeParentInput.tsx`): the whole menu, with
 *   „Felső szint” first and every item that the menu's two levels would not
 *   let take an item disabled. An edit never moves an item, so the edit
 *   page shows its menücsoport without an input; the tree's „Fel”, „Le”,
 *   „Beljebb” and „Kijjebb”, or a drag in it, move it. The page names the
 *   menücsoport that the tree beside it shows the item under
 *   (`useTreeParent`), so a move changes that row and nothing else of the
 *   form.
 *
 * `required()` gives the name and the link the marker (SHR-07); the page
 * picker shows it too, and its help text says it. Every other rule is the
 * server's alone, shown at its input in Hungarian (SHR-18): the lengths, the
 * forms of the links, a page in the trash, and a parent that is not a live
 * item or that would make a third level.
 */
import { required, useRecordContext } from "ra-core"
import { useWatch } from "react-hook-form"

import type { MenuItemResponse } from "@/bindings/MenuItemResponse"
import {
  RadioButtonGroupInput,
  TextInput,
  type CreateProps,
  type EditProps,
} from "@/components/admin"
import { useTreeParent } from "@/components/tree/tree-queries"
import { TreeParentInput } from "@/components/tree/TreeParentInput"
import { useT, type MessageKey } from "@/i18n/keys"
import { PAGES_RESOURCE } from "@/resources/pages/page-handlers"
import { RecordPicker } from "@/resources/RecordPicker"
import {
  ResourceCreate,
  ResourceEdit,
  ResourceForm,
} from "@/resources/ResourceForms"

import {
  MENU_ITEMS_RESOURCE,
  MENU_ITEM_KINDS,
  MENU_MAX_DEPTH,
} from "./menu-item-handlers"

/** One validator for every render, so react-hook-form sees no new rule. */
const REQUIRED = required()

/** The kinds as the radio buttons offer them; ra-core translates the names. */
const KIND_CHOICES = MENU_ITEM_KINDS.map((kind) => ({
  id: kind,
  name: `enums.menu_item_kind.${kind}` satisfies MessageKey,
}))

/**
 * A new item links a page, the most common kind in the menu, and has neither
 * a target nor a menücsoport yet.
 */
const DEFAULT_VALUES = {
  kind: "page_link",
  page_id: null,
  link: null,
  parent_id: null,
}

/**
 * An item's name, its button's label in the parent picker.
 *
 * @param item - the item.
 * @returns its name.
 */
const itemName = (item: MenuItemResponse) => item.name

/**
 * The input of the target that the form's kind uses: the page picker of a
 * page link, or the link of the two other kinds, with the help text of its
 * kind.
 *
 * @returns the input.
 */
function TargetInput() {
  const kind: unknown = useWatch({ name: "kind" })
  if (kind === "internal_link" || kind === "external_link") {
    return (
      // aria-required: the marker itself is hidden from screen readers.
      <TextInput
        source="link"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
        helperText={`resources.menu_items.help.${kind}` satisfies MessageKey}
      />
    )
  }
  return (
    <RecordPicker
      source="page_id"
      reference={PAGES_RESOURCE}
      nameField="title"
      label="resources.menu_items.fields.page_id"
      isRequired
      helperText="resources.menu_items.help.page_id"
    />
  )
}

/**
 * The kind's radio buttons, under the field's label with its marker.
 *
 * @returns the input.
 */
function KindInput() {
  const t = useT()
  return (
    <RadioButtonGroupInput
      source="kind"
      choices={KIND_CHOICES}
      validate={REQUIRED}
      // The kit shows no label, and so no marker, unless one is given.
      label="resources.menu_items.fields.kind"
      // The visible label names no labelable element, so the group gets the
      // same name for screen readers; the marker is hidden from them too.
      aria-label={t("resources.menu_items.fields.kind")}
      aria-required
    />
  )
}

/**
 * The menücsoport of the edited item, which an edit does not change.
 *
 * @returns its name, or „Felső szint”, with why it has no input; nothing
 *   before the item is read.
 */
function FixedParent() {
  const item = useRecordContext<MenuItemResponse>()
  return item === undefined ? null : <ParentOf item={item} />
}

/**
 * The row of {@link FixedParent}, once the item is read.
 *
 * @param props.item - the item. Its `parent_name` is where the item was when
 *   it was read, so it counts only while the tree does not tell, such as
 *   before the tree's first answer.
 * @returns the row.
 */
function ParentOf({ item }: { readonly item: MenuItemResponse }) {
  const t = useT()
  const parent = useTreeParent<MenuItemResponse>(MENU_ITEMS_RESOURCE, item.id)
  const name = parent === undefined ? item.parent_name : parent?.name
  return (
    <dl className="flex flex-col gap-1">
      <dt className="text-sm font-medium">
        {t("resources.menu_items.fields.parent_id")}
      </dt>
      <dd className="wrap-anywhere">
        {name ?? t("resources.menu_items.top_level")}
      </dd>
      <dd className="text-sm text-muted-foreground">
        {t("resources.menu_items.help.parent_fixed")}
      </dd>
    </dl>
  )
}

/**
 * The menu item form: the name, the kind and its target, and the
 * menücsoport, over the save toolbar.
 *
 * @param props.edit - `true` on the edit page, where the menücsoport is
 *   shown and not chosen.
 * @returns the form of the surrounding create or edit page.
 */
function MenuItemForm({ edit }: { readonly edit: boolean }) {
  return (
    <ResourceForm defaultValues={DEFAULT_VALUES}>
      <TextInput
        source="name"
        validate={REQUIRED}
        autoComplete="off"
        aria-required
        helperText="resources.menu_items.help.name"
      />
      <KindInput />
      <TargetInput />
      {edit ? (
        <FixedParent />
      ) : (
        <TreeParentInput<MenuItemResponse>
          source="parent_id"
          resource={MENU_ITEMS_RESOURCE}
          maxDepth={MENU_MAX_DEPTH}
          nodeName={itemName}
          label="resources.menu_items.fields.parent_id"
          topLevel="resources.menu_items.top_level"
          failed="resources.menu_items.tree.failed"
          helperText="resources.menu_items.help.parent_id"
        />
      )}
    </ResourceForm>
  )
}

/**
 * Props of {@link MenuItemCreate}: what the tree's pane sets.
 */
export type MenuItemCreateProps = Pick<
  CreateProps,
  "disableBreadcrumb" | "mutationOptions"
>

/**
 * Props of {@link MenuItemEdit}: what the tree's pane sets.
 */
export type MenuItemEditProps = Pick<
  EditProps,
  "disableBreadcrumb" | "mutationOptions"
>

/**
 * The create page of the `menu_items` resource.
 *
 * @param props - `disableBreadcrumb` inside the tree's pane, which has the
 *   screen's; `mutationOptions`, such as an `onSettled` that reads the tree
 *   again, beside the page's own save handlers.
 * @returns the page.
 */
export function MenuItemCreate(props: MenuItemCreateProps) {
  return (
    <ResourceCreate {...props}>
      <MenuItemForm edit={false} />
    </ResourceCreate>
  )
}

/**
 * The edit page of the `menu_items` resource.
 *
 * @param props - as for {@link MenuItemCreate}.
 * @returns the page.
 */
export function MenuItemEdit(props: MenuItemEditProps) {
  return (
    <ResourceEdit {...props}>
      <MenuItemForm edit />
    </ResourceEdit>
  )
}
