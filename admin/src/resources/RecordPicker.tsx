/**
 * The form input that refers to other records by id (parity POS-F01,
 * POS-H11): one record (a post's author) or several (its labels). The chosen
 * records are shown by name, each with a button that takes it off, and a
 * button opens a popup that searches the live ones.
 *
 * Why it exists: the kit's autocomplete inputs show nothing for an id whose
 * record is in the trash, so the editor could neither see it nor take it off;
 * their search box has no name, and neither do their remove buttons. The list
 * is not the kit's `Command` either: cmdk would bring into the bundle a package
 * without a licence file, which needs a recorded decision first (ADR 0038).
 *
 * - The form's value is the id, or `null`; with `multiple`, the ids in
 *   ascending order, as the server stores them, so a record that was taken
 *   off and added again leaves the form unchanged.
 * - Only live records are offered (ADR 0011 §3): the list answers no other.
 *   An id that it does not answer is shown as a record in the trash, and it
 *   is kept until the editor takes it off.
 * - The server does the matching (ADR 0020), and answers the smallest page of
 *   a list, {@link OFFERED}. The names are shown in the Hungarian alphabet,
 *   and records with the same name newest first (ADR 0020 §4).
 * - A record's name is its `name` unless the field says another
 *   (`nameField`: a page's `title`), and the popup may offer only the records
 *   that a filter of the list lets through (`filter`: the menücsoportok, the
 *   top-level menu items, for a menu item's parent).
 * - {@link RecordPicker} holds its value at its `source`;
 *   {@link RecordPickerControl} is the same field over a value that its
 *   caller holds, for one item of a list input that is one value of the form
 *   (a canteen day's dish slots).
 *
 * The keyboard: Enter chooses the highlighted record, once however long it is
 * held down; on one record that closes the popup, and Escape closes any. The
 * focus is then back on the field's button at once, so that a Tab pressed
 * right after goes on to the next field
 * (`src/components/popup-focus/popup-focus.ts` says why Base UI's own return
 * comes too late).
 */
import { keepPreviousData } from "@tanstack/react-query"
import { CheckIcon, XIcon } from "lucide-react"
import {
  FieldTitle,
  useGetList,
  useGetMany,
  useInput,
  useResourceContext,
  type InputProps,
  type RaRecord,
} from "ra-core"
import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react"
import { get, useFormState } from "react-hook-form"

import { FormError, FormField, FormLabel } from "@/components/admin"
import { InputHelperText } from "@/components/admin/input-helper-text"
import { repeatsEnter, returnFocus } from "@/components/popup-focus/popup-focus"
import { Badge } from "@/components/ui/badge"
import { Button } from "@/components/ui/button"
import { Input } from "@/components/ui/input"
import {
  Popover,
  PopoverContent,
  PopoverTrigger,
} from "@/components/ui/popover"
import { PAGE_SIZES, SEARCH_PARAM } from "@/data-provider/list-contract"
import { useT, type MessageKey } from "@/i18n/keys"
import { cn } from "@/lib/utils"

/** The most records that the popup offers at once. */
const OFFERED = PAGE_SIZES[0]

/** The longest search term that the server takes (`search.term_too_long`). */
const MAX_TERM = 200

/** How long the typing must rest before the server is asked, in ms. */
const TYPING_PAUSE = 250

/** How far the arrow keys move the highlight of the list. */
const STEPS = new Map([
  ["ArrowDown", 1],
  ["ArrowUp", -1],
])

/** What the picker needs of a record: every `name` is one line of text. */
interface NamedRecord {
  readonly id: number
  readonly name: string
}

/** The field of a record that names it, unless a picker says another. */
const NAME_FIELD = "name"

/** No filter: the popup offers every live record. */
const NO_FILTER: Readonly<Record<string, unknown>> = {}

/**
 * What the picker shows of a record of the list.
 *
 * @param record - a record that the list or `getMany` answered.
 * @param nameField - the field that names it.
 * @returns its id and the text of that field, or `#<id>`, as for a record
 *   whose name is not read yet, when the field holds no text: the list's
 *   reader has checked its type, so only a wrong `nameField` gives none.
 */
export function namedRecord(record: RaRecord, nameField: string): NamedRecord {
  const id = Number(record.id)
  const name: unknown = (record as Readonly<Record<string, unknown>>)[nameField]
  return { id, name: typeof name === "string" ? name : `#${String(id)}` }
}

/** The order of names, the same as in the admin lists (ADR 0020 §4). */
const COLLATOR = new Intl.Collator("hu")

/**
 * Compares two records by name, then by id, the higher one first.
 *
 * @param a - a record.
 * @param b - another one.
 * @returns a negative number when `a` comes first, a positive one for `b`.
 */
function byName(a: NamedRecord, b: NamedRecord): number {
  return COLLATOR.compare(a.name, b.name) || b.id - a.id
}

/** Props of {@link RecordPicker}. */
export interface RecordPickerProps extends Pick<
  InputProps,
  "source" | "disabled"
> {
  /** The `hu.ts` key of the field's label. */
  readonly label: MessageKey
  /**
   * The resource of the records, whose list takes `q` and sorts on the field
   * that names a record.
   */
  readonly reference: string
  /** The field that names a record, `name` by default. */
  readonly nameField?: string
  /**
   * The filters of the list that the popup offers, beside the search term;
   * none by default. The chosen records are read by id whatever they say.
   */
  readonly filter?: Readonly<Record<string, unknown>>
  /** Whether the field holds several records. */
  readonly multiple?: boolean
  /**
   * Whether the label has the marker of a required field (SHR-07); off by
   * default. The server alone refuses an empty one. The help text must say it
   * too: ARIA has no such state for the button, and the marker is hidden from
   * screen readers.
   */
  readonly isRequired?: boolean
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
}

/** Props of {@link Search}. */
interface SearchProps {
  /** The resource of the records. */
  readonly reference: string
  /** The field that names a record. */
  readonly nameField: string
  /** The filters of the offered records, beside the search term. */
  readonly filter: Readonly<Record<string, unknown>>
  /** Whether the field holds several records. */
  readonly multiple: boolean
  /** The ids that the field holds, which are ticked. */
  readonly chosen: readonly number[]
  /** Called with the record that the editor chose, a ticked one too. */
  readonly onChoose: (record: NamedRecord) => void
}

/**
 * The inside of the popup: the search box, the offered records, and a line
 * that says what else there is. It is mounted while the popup is open, so
 * every opening starts with an empty term and asks the server again.
 *
 * The focus stays in the search box, as the ARIA combobox pattern has it: the
 * arrow keys move the highlight, and Enter chooses the highlighted record.
 *
 * @param props - see {@link SearchProps}.
 * @returns the search.
 */
function Search({
  reference,
  nameField,
  filter,
  multiple,
  chosen,
  onChoose,
}: SearchProps) {
  const t = useT()
  const listId = useId()
  const input = useRef<HTMLInputElement>(null)
  const list = useRef<HTMLUListElement>(null)
  const [text, setText] = useState("")
  const [term, setTerm] = useState("")
  const [highlightedId, setHighlightedId] = useState<number>()
  useEffect(() => {
    const pause = setTimeout(() => {
      setTerm(text.trim())
    }, TYPING_PAUSE)
    return () => {
      clearTimeout(pause)
    }
  }, [text])
  const { data, total, isError, isPending, isPlaceholderData } = useGetList(
    reference,
    {
      pagination: { page: 1, perPage: OFFERED },
      sort: { field: nameField, order: "ASC" },
      filter: term === "" ? filter : { ...filter, [SEARCH_PARAM]: term },
    },
    { placeholderData: keepPreviousData }
  )
  const offered = isError
    ? []
    : (data ?? []).map((record) => namedRecord(record, nameField)).sort(byName)
  // The last answer stays until the next one is there. Nothing can be chosen
  // from it: Enter right after the typing would take a record of the old one.
  const isStale = text.trim() !== term || isPlaceholderData
  // The list is still being filled, before the first answer too, when there
  // is no last one to show.
  const isFilling = isStale || isPending
  // The first record, until the arrow keys or the mouse move on.
  const highlighted = Math.max(
    offered.findIndex(({ id }) => id === highlightedId),
    0
  )

  const choose = (record: NamedRecord) => {
    if (isStale) {
      return
    }
    onChoose(record)
    if (multiple) {
      // The next term replaces this one. One record closes the popup, and the
      // focus is back on the field's button by now.
      input.current?.focus()
      input.current?.select()
    }
  }
  const press = (event: KeyboardEvent) => {
    const step = STEPS.get(event.key)
    if (step === undefined && event.key !== "Enter") {
      return
    }
    event.preventDefault()
    // A held Enter would take the record of several off again, and on again.
    if (offered.length === 0 || repeatsEnter(event)) {
      return
    }
    if (step === undefined) {
      choose(offered[highlighted])
      return
    }
    const last = offered.length - 1
    const next = Math.min(Math.max(highlighted + step, 0), last)
    setHighlightedId(offered[next].id)
    list.current?.children[next].scrollIntoView({ block: "nearest" })
  }

  let status: MessageKey | undefined
  if (isError) {
    status = "app.form.picker.failed"
  } else if (data !== undefined && !isStale) {
    if (offered.length === 0) {
      status = "app.form.picker.no_match"
    } else if ((total ?? 0) > offered.length) {
      status = "app.form.picker.more"
    }
  }
  return (
    <div className="flex min-h-0 flex-col gap-1 p-1 in-data-scrolls:shrink-0">
      <Input
        ref={input}
        className="shrink-0"
        role="combobox"
        aria-label={t("app.form.picker.search")}
        aria-autocomplete="list"
        aria-expanded
        aria-controls={listId}
        aria-activedescendant={
          offered.length === 0
            ? undefined
            : `${listId}-${offered[highlighted].id}`
        }
        autoComplete="off"
        maxLength={MAX_TERM}
        value={text}
        onChange={(event) => {
          setText(event.target.value)
          setHighlightedId(undefined)
        }}
        onKeyDown={press}
      />
      <ul
        ref={list}
        id={listId}
        role="listbox"
        aria-label={t("app.form.picker.offered")}
        aria-multiselectable={multiple}
        aria-busy={isFilling}
        className={cn(
          // In a low window the list gets shorter and the input stays, down to
          // the height of three entries. Where that is still too much, the
          // whole popup scrolls instead, and the list in it does not.
          "max-h-72 overflow-y-auto in-data-scrolls:max-h-none",
          offered.length < 3 ? "shrink-0" : "min-h-24",
          isStale && "opacity-50"
        )}
      >
        {offered.map((record, index) => (
          <li
            key={record.id}
            id={`${listId}-${record.id}`}
            role="option"
            aria-selected={chosen.includes(record.id)}
            className={cn(
              "flex cursor-default items-center gap-2 rounded-sm px-2 py-1.5 text-sm select-none",
              index === highlighted && "bg-muted"
            )}
            onMouseMove={() => {
              setHighlightedId(record.id)
            }}
            onClick={() => {
              choose(record)
            }}
          >
            <span className="min-w-0 wrap-anywhere">{record.name}</span>
            {chosen.includes(record.id) ? (
              <CheckIcon className="ml-auto size-4 shrink-0" />
            ) : null}
          </li>
        ))}
      </ul>
      <p role="status" className="px-2 py-1 text-sm text-muted-foreground">
        {status === undefined ? null : t(status)}
      </p>
    </div>
  )
}

/** Props of {@link RecordPickerControl}. */
export interface RecordPickerControlProps extends Omit<
  RecordPickerProps,
  "disabled"
> {
  /** The id of the field's button, which its label and messages name. */
  readonly id: string
  /**
   * The field's path in the form, whose error the field shows: the
   * `source`, or for one item of a list the item's dotted path, such as
   * `dish_ids.1`.
   */
  readonly name: string
  /** The id or `null`, or with `multiple` the ids, as the form holds them. */
  readonly value: unknown
  /**
   * Called with the field's new value: the id or `null`, or with `multiple`
   * the ids in ascending order.
   *
   * @param value - the new value.
   */
  readonly onChange: (value: number | readonly number[] | null) => void
  /** Called when the field's button loses the focus. */
  readonly onBlur?: () => void
  /**
   * Called with the field's button, which react-hook-form focuses when the
   * field is refused.
   *
   * @param button - the button, or `null` when it goes away.
   */
  readonly buttonRef?: (button: HTMLButtonElement | null) => void
  /** Whether the field takes no input. */
  readonly disabled?: boolean
}

/**
 * Renders a field that refers to other records by id, whose value its
 * caller holds: {@link RecordPicker} for a field of its own, or one item of
 * a list input, such as a canteen day's three dish slots, which are one
 * value of the form (`src/resources/canteen-days/DishSlotsInput.tsx`).
 *
 * @param props - see {@link RecordPickerControlProps}.
 * @returns the label, the chosen records, the button of the popup, the help
 *   text and the error of `name`.
 */
export function RecordPickerControl({
  id,
  name,
  value,
  onChange,
  onBlur,
  buttonRef,
  disabled,
  source,
  label,
  reference,
  nameField = NAME_FIELD,
  filter = NO_FILTER,
  multiple = false,
  isRequired = false,
  helperText,
}: RecordPickerControlProps) {
  const t = useT()
  const resource = useResourceContext()
  const labelId = useId()
  const actionId = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const popup = useRef<HTMLDivElement>(null)
  const [isOpen, setOpen] = useState(false)
  // The names of the records picked here, until the server has answered them.
  const [picked, setPicked] = useState<readonly NamedRecord[]>([])
  const { errors } = useFormState({ name })
  const error: unknown = get(errors, name)

  const ids = [value].flat().filter((one) => typeof one === "number")
  const names = useGetMany(
    reference,
    { ids },
    { placeholderData: keepPreviousData }
  )

  // A refused id may have gone to the trash since its name was read.
  const { refetch } = names
  useEffect(() => {
    if (error !== undefined) {
      void refetch()
    }
  }, [error, refetch])

  const isAnswered = names.isSuccess && !names.isPlaceholderData
  const chosen = ids
    .map((one) => {
      const isSame = (record: NamedRecord) => record.id === one
      const found = names.data?.find(({ id: other }) => other === one)
      const live =
        found === undefined ? undefined : namedRecord(found, nameField)
      const shown = (live ?? picked.find(isSame))?.name
      if (shown === undefined && names.isPending) {
        return { id: one, name: "…" }
      }
      return {
        id: one,
        name:
          live === undefined && isAnswered
            ? t("app.form.picker.unavailable", { name: shown ?? `#${one}` })
            : (shown ?? `#${one}`),
      }
    })
    .sort(byName)

  const give = (next: readonly number[]) => {
    onChange(multiple ? next.toSorted((a, b) => a - b) : (next.at(-1) ?? null))
  }
  const remove = (one: number) => {
    give(ids.filter((other) => other !== one))
  }
  const choose = (record: NamedRecord) => {
    setPicked((known) => [...known, record])
    if (!multiple) {
      give([record.id])
      returnFocus(popup.current, trigger.current)
      setOpen(false)
    } else if (ids.includes(record.id)) {
      remove(record.id)
    } else {
      give([...ids, record.id])
    }
  }

  let action: MessageKey = "app.form.picker.add"
  if (!multiple) {
    action =
      ids.length === 0 ? "app.form.picker.choose" : "app.form.picker.replace"
  }
  // The ids that the kit gives its help text and its error.
  const describedBy = [
    helperText === undefined ? "" : `${id}-description`,
    error === undefined ? "" : `${id}-message`,
  ]
    .join(" ")
    .trim()
  return (
    <FormField id={id} name={name}>
      <FormLabel id={labelId}>
        <FieldTitle
          label={label}
          source={source}
          resource={resource}
          isRequired={isRequired}
        />
      </FormLabel>
      {chosen.length === 0 ? null : (
        <ul aria-labelledby={labelId} className="flex flex-wrap gap-2">
          {chosen.map((record) => (
            <li key={record.id} className="max-w-full">
              <Badge
                variant="secondary"
                className="h-auto max-w-full py-0 pr-0 text-sm whitespace-normal"
              >
                <span className="min-w-0 wrap-anywhere">{record.name}</span>
                <Button
                  type="button"
                  variant="ghost"
                  size="icon-xs"
                  aria-label={t("app.form.picker.remove", {
                    name: record.name,
                  })}
                  disabled={disabled}
                  onClick={() => {
                    remove(record.id)
                    // This button goes away, and the focus with it.
                    trigger.current?.focus()
                  }}
                >
                  <XIcon />
                </Button>
              </Badge>
            </li>
          ))}
        </ul>
      )}
      <Popover
        open={isOpen}
        onOpenChange={(next, { reason }) => {
          if (!next && reason === "escape-key") {
            // Only for Escape: a press outside the popup keeps its target,
            // and Tab out of the popup moves the focus itself.
            returnFocus(popup.current, trigger.current)
          }
          setOpen(next)
        }}
      >
        <PopoverTrigger
          ref={(button: HTMLButtonElement | null) => {
            trigger.current = button
            buttonRef?.(button)
          }}
          id={id}
          // Both: the field's label alone would hide what the button says.
          aria-labelledby={`${labelId} ${actionId}`}
          aria-describedby={describedBy === "" ? undefined : describedBy}
          disabled={disabled}
          onBlur={onBlur}
          onKeyDown={(event) => {
            // The Enter that chose is still down: it opens nothing.
            if (repeatsEnter(event)) {
              event.preventDefault()
            }
          }}
          render={
            <Button
              type="button"
              variant="outline"
              className="justify-self-start"
            />
          }
        >
          <span id={actionId}>{t(action)}</span>
        </PopoverTrigger>
        <PopoverContent
          ref={popup}
          align="start"
          aria-labelledby={labelId}
          className="p-0"
        >
          <Search
            reference={reference}
            nameField={nameField}
            filter={filter}
            multiple={multiple}
            chosen={ids}
            onChoose={choose}
          />
        </PopoverContent>
      </Popover>
      <InputHelperText helperText={helperText} />
      <FormError />
    </FormField>
  )
}

/**
 * Renders the field of the surrounding form, which holds its value at
 * `source`.
 *
 * @param props - see {@link RecordPickerProps}.
 * @returns the label, the chosen records, the button of the popup, the help
 *   text and the error.
 */
export function RecordPicker({
  source,
  disabled,
  ...props
}: RecordPickerProps) {
  const { id, field } = useInput({ source, disabled })
  return (
    <RecordPickerControl
      {...props}
      source={source}
      id={id}
      name={field.name}
      value={field.value}
      onChange={field.onChange}
      onBlur={field.onBlur}
      buttonRef={field.ref}
      disabled={field.disabled}
    />
  )
}
