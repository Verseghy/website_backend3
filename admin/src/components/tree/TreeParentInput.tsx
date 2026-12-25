/**
 * The parent picker of the generic tree (ADR 0018 §3.4, "Parent picker"): a
 * form input that shows a resource's whole tree as radio buttons, with the
 * top level first, and disables every node that the depth cap would not
 * let take a new record (`checkNewParent` of `./tree-moves.ts`, the
 * server's own rule). It is built only from ADR 0018 §3.4 and public
 * documentation (the clean-room rule there).
 *
 * - The form's value is the parent's id, or `null` for the top level. A
 *   value that names no node of the tree (a parent in the trash, say)
 *   leaves every button unchosen; the server refuses it at the input.
 * - The tree is the screen's own read (`useTreeRecords` of
 *   `./tree-queries.ts`), so a picker in the tree screen's pane shows what
 *   the tree shows, and every node is open: a parent is picked at one
 *   glance.
 * - A disabled node says why in its tooltip (`tree.parent_over_cap`), and
 *   the radio group's arrow keys pass it by.
 * - A new record has no subtree of its own, so the picker asks only about
 *   the depth; moving a record to another parent is the tree's work, with
 *   its buttons (`./MoveButtons.tsx`) or by dragging (`./use-tree-drag.ts`),
 *   never a form's (ADR 0018 §3.3: an update never moves a record).
 */
import type { Identifier } from "ra-core"
import { useInput } from "ra-core"
import { useId, useMemo } from "react"

import {
  FormControl,
  FormError,
  FormField,
  FormLabel,
} from "@/components/admin/form"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { Label } from "@/components/ui/label"
import { RadioGroup, RadioGroupItem } from "@/components/ui/radio-group"
import { Skeleton } from "@/components/ui/skeleton"
import { useT, type MessageKey } from "@/i18n/keys"
import { cn } from "@/lib/utils"

import {
  buildTree,
  treeKey,
  type TreeNode,
  type TreeRecord,
} from "./tree-model"
import { checkNewParent } from "./tree-moves"
import { useTreeRecords } from "./tree-queries"

/** The radio value of the top level. */
const TOP_LEVEL = "top"

/**
 * The radio value of a node.
 *
 * @param key - the node's key, the text of its record's id.
 * @returns the value, which never equals {@link TOP_LEVEL}.
 */
const nodeValue = (key: string) => `node:${key}`

/** Props of {@link TreeParentInput}. */
export interface TreeParentInputProps<R extends TreeRecord> {
  /** The form field that holds the parent's id, or `null`. */
  readonly source: string
  /** The ra-core resource whose tree the picker shows. */
  readonly resource: string
  /**
   * The depth cap, 1 being the top level (ADR 0018 §3.2); by default any
   * depth. A node at the cap is disabled.
   */
  readonly maxDepth?: number
  /**
   * A node's name, its button's label.
   *
   * @param record - the node's record.
   */
  readonly nodeName: (record: R) => string
  /** The input's label. */
  readonly label: MessageKey
  /** The label of the top level's button. */
  readonly topLevel: MessageKey
  /** The alert of a read of the tree that failed. */
  readonly failed: MessageKey
  /** The help text under the input. */
  readonly helperText?: MessageKey
}

/** What every option of one picker shares. */
interface OptionContext<R extends TreeRecord> {
  /** The id prefix of the radio buttons. */
  readonly id: string
  /** Every record of the tree, which the depth is counted in. */
  readonly records: readonly R[]
  /** The cap. */
  readonly maxDepth: number | undefined
  /** A node's name. */
  readonly nodeName: (record: R) => string
  /** The tooltip of a disabled node. */
  readonly overCap: string
}

/**
 * One radio button with its label.
 *
 * @param props.id - the button's id, which its label names.
 * @param props.value - its radio value.
 * @param props.label - its label.
 * @param props.disabled - whether it is disabled.
 * @param props.title - its tooltip, if any.
 * @returns the button and its label.
 */
function Option({
  id,
  value,
  label,
  disabled,
  title,
}: {
  readonly id: string
  readonly value: string
  readonly label: string
  readonly disabled: boolean
  readonly title?: string
}) {
  return (
    <div className="flex items-center gap-2 py-0.5" title={title}>
      <RadioGroupItem id={id} value={value} disabled={disabled} />
      <Label
        htmlFor={id}
        className={cn(
          "cursor-pointer font-normal wrap-anywhere",
          disabled && "cursor-not-allowed opacity-50"
        )}
      >
        {label}
      </Label>
    </div>
  )
}

/**
 * A node's button and, below it, its children's.
 *
 * @param props.node - the node.
 * @param props.context - what the picker's options share.
 * @returns the node's list item.
 */
function NodeOption<R extends TreeRecord>({
  node,
  context,
}: {
  readonly node: TreeNode<R>
  readonly context: OptionContext<R>
}) {
  const refused =
    checkNewParent(
      context.records,
      undefined,
      node.record.id,
      context.maxDepth
    ) !== undefined
  return (
    <li>
      <Option
        id={`${context.id}-${node.key}`}
        value={nodeValue(node.key)}
        label={context.nodeName(node.record)}
        disabled={refused}
        title={refused ? context.overCap : undefined}
      />
      {node.children.length === 0 ? null : (
        <ul className="ml-5 border-l pl-2">
          {node.children.map((child) => (
            <NodeOption key={child.key} node={child} context={context} />
          ))}
        </ul>
      )}
    </li>
  )
}

/**
 * The parent picker of the module documentation.
 *
 * @param props - see {@link TreeParentInputProps}.
 * @returns the input.
 */
export function TreeParentInput<R extends TreeRecord>({
  source,
  resource,
  maxDepth,
  nodeName,
  label,
  topLevel,
  failed,
  helperText,
}: TreeParentInputProps<R>) {
  const t = useT()
  const labelId = useId()
  const { id, field } = useInput({ source })
  const { data, isError } = useTreeRecords<R>(resource)
  const built = useMemo(() => buildTree(data ?? []), [data])
  const parent = field.value as Identifier | null | undefined
  const chosen =
    parent === null || parent === undefined || parent === ""
      ? TOP_LEVEL
      : nodeValue(treeKey(parent))
  const onValueChange = (value: unknown) => {
    if (value === TOP_LEVEL) {
      field.onChange(null)
      return
    }
    const node = [...built.nodes.values()].find(
      (each) => nodeValue(each.key) === value
    )
    if (node !== undefined) {
      field.onChange(node.record.id)
    }
  }
  let body
  if (data === undefined) {
    body = isError ? (
      <p role="alert" className="text-sm">
        {t(failed)}
      </p>
    ) : (
      <Skeleton className="h-9 w-full" />
    )
  } else {
    const context: OptionContext<R> = {
      id,
      records: data,
      maxDepth,
      nodeName,
      overCap: t("tree.parent_over_cap"),
    }
    body = (
      <FormControl>
        <RadioGroup
          aria-labelledby={labelId}
          value={chosen}
          onValueChange={onValueChange}
          onBlur={field.onBlur}
          className="flex flex-col gap-0"
        >
          <Option
            id={`${id}-${TOP_LEVEL}`}
            value={TOP_LEVEL}
            label={t(topLevel)}
            disabled={false}
          />
          <ul>
            {built.roots.map((node) => (
              <NodeOption key={node.key} node={node} context={context} />
            ))}
          </ul>
        </RadioGroup>
      </FormControl>
    )
  }
  return (
    <FormField id={id} name={field.name}>
      <FormLabel id={labelId}>{t(label)}</FormLabel>
      {body}
      <InputHelperText helperText={helperText} />
      <FormError />
    </FormField>
  )
}
