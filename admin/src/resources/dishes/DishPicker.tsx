/**
 * The dish picker of a canteen day's slot (parity CAN-03, DSH-03; ADR 0018
 * §4.3, §4.5): the chosen dish by name with a button that takes it off, and a
 * button that opens a popup with a search box, the slot's course and the
 * dishes that the server offers for the term, grouped by course.
 *
 * Why it is not the record pickers' `RecordPickerControl`
 * (`src/resources/RecordPicker.tsx`): ADR 0018 §4.3 asks for more than a list
 * of names. The server (`GET /api/admin/dishes/picker`) answers at most 20
 * live dishes whose name contains the term without regard to case and
 * accents, grouped by course with the slot's course first, each group by how
 * often the dish is used, then by name in the Hungarian alphabet. Each dish
 * shows its usage count („12 napon”), the live canteen days that use it, and,
 * where another dish of its course has the same name, the last of those days,
 * so that the legacy duplicates can be told apart (DSH-03). The order is the
 * server's: this module never sorts or filters.
 *
 * - **The slot's course** starts as the course that its caller gives it (the
 *   single-day form's slots: soup, main dish, dessert, ADR 0018 §4.2),
 *   follows the chosen dish's course, and is switched with „Fogás” in the
 *   popup; a switch holds until a dish is chosen. It decides which dishes come
 *   first and the course that an inline create gives the new dish.
 * - **„Új étel: <név>”** is offered for the typed term unless a dish of the
 *   slot's course in the answer has that name, compared as the server
 *   compares names, without regard to case and accents. The server marks
 *   such a dish (`exact`), so this module never folds a name itself ("Offer
 *   it unless the exact name exists in the course", research: DECISIONS R66
 *   (D306); ADR 0018 §4.3's editorial note). So it is offered beside dishes
 *   that only contain the term and beside a dish of another course with the
 *   name too, while with such a dish of the slot's course the editor picks
 *   that dish. Choosing it creates the dish in the slot's course
 *   (`POST /api/admin/dishes/picker`) and puts it into the slot. A live dish
 *   of the course with that name refuses the create (`409 dish.name_taken`:
 *   one created meanwhile, or one that the answer's 20 dishes left out); the
 *   popup then shows the refusal and offers that dish instead. Any other
 *   refusal is shown in the popup in Hungarian, and nothing goes into the
 *   slot. While the create runs, „Fogás” cannot be switched, and the dish
 *   that a refusal offers keeps the course that the create asked for.
 * - **A create that is answered late**, such as one that waited for the
 *   in-place sign-in, finds the slot as it is by then: the editor may have
 *   closed the popup and gone on. The dish goes into its slot and changes no
 *   other slot, unless the editor chose or made another dish for the slot
 *   later: what was asked for last counts, in whatever order the answers
 *   come. A popup that was opened again stays open. A create that ended in a
 *   sign-out made no dish: the slot, the popup and the typed name stay as
 *   they are.
 * - **A dish in the trash** that the slot holds is shown by name, marked as
 *   the record pickers mark one (`app.form.picker.unavailable`): the server
 *   refuses it at its slot, so the editor sees which one to replace.
 *
 * The popup's focus stays in the search box, as the ARIA combobox pattern
 * has it: the arrow keys move the highlight over every entry, „Új étel”
 * included, and Enter chooses it, once however long it is held down. The
 * list is a `listbox` of `group`s, each named by its course. When a dish is
 * chosen, and when Escape closes the popup, the focus goes back to the slot's
 * button at once, not only when the popup has faded out, as Base UI's popover
 * gives it back: a Tab pressed before that would be lost, and the next dish
 * would go into the same slot
 * (`src/components/popup-focus/popup-focus.ts`).
 *
 * The week editor's grid asks for two things more (ADR 0018 §4.2); the
 * single-day form has neither:
 *
 * - **Keyboard entry** (`keyboardEntry`): the slot's button is the slot's
 *   one Tab stop, so Tab moves from slot to slot, row by row; a character
 *   typed on it opens the search with that character, and Delete or
 *   Backspace take the dish off, whose „×” is then no Tab stop
 *   (`./slot-keys.ts`; confirmed as built, research: DECISIONS R80 (D364)).
 *   The search box's text is therefore kept here, not in the popup: the
 *   popup moves the focus into its box a frame after it opens, and the
 *   characters typed meanwhile reach the button.
 * - **The slot's course under its label** (`showCourse`), „Fogás: Leves”,
 *   which a screen reader reads as the button's description: the course
 *   filter of the slot, which „Fogás” in the popup switches, so that a day
 *   with two main dishes takes two clicks (open the slot, choose „Főétel”).
 */
import {
  keepPreviousData,
  useMutation,
  useQuery,
  useQueryClient,
} from "@tanstack/react-query"
import { CheckIcon, PlusIcon, XIcon } from "lucide-react"
import {
  FieldTitle,
  HttpError,
  useDataProvider,
  useEvent,
  useGetMany,
  useIsMounted,
  useResourceContext,
} from "ra-core"
import {
  useEffect,
  useId,
  useRef,
  useState,
  type KeyboardEvent,
  type RefObject,
} from "react"
import { get, useFormState } from "react-hook-form"

import {
  REFUSED_WITHOUT_ENVELOPE_KEY,
  envelopeMessage,
  keyMessage,
  parseErrorEnvelope,
  type UiMessage,
} from "@/api/error-envelope"
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerOption } from "@/bindings/DishPickerOption"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"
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
import type { AdminDataProvider } from "@/data-provider/data-provider"
import type { DishInPickerParams } from "@/data-provider/dish-picker-methods"
import { formatDay } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import { MUTATION_GC_TIME } from "@/resources/mutation-gc-time"
import { usePressOnce } from "@/resources/use-press-once"

import {
  DISHES_RESOURCE,
  DISH_COURSES,
  isDishCourse,
  takenDish,
  type TakenDish,
} from "./dish-handlers"
import {
  CLEAR_KEY_SHORTCUTS,
  searchTextAfter,
  slotKeyAction,
} from "./slot-keys"

/** The longest search term that the server takes (`search.term_too_long`). */
const MAX_TERM = 200

/**
 * How many dishes the server answers at most (`TYPE_AHEAD_LIMIT` of
 * `src/models/search.rs`, ADR 0020 §3); an answer that long may leave some
 * out, and it sends no total.
 */
export const PICKER_LIMIT = 20

/** How long the typing must rest before the server is asked, in ms. */
const TYPING_PAUSE = 250

/** How far the arrow keys move the highlight of the list. */
const STEPS = new Map([
  ["ArrowDown", 1],
  ["ArrowUp", -1],
])

/**
 * What the picker's read asks of react-query: the previous answer stays
 * until the next one is there, nothing outlives the popup, and a failure is
 * shown at once.
 */
const PICKER_QUERY = {
  // The counts of the moment: nothing is kept once the popup closes, so a
  // popup opened again never offers an old answer, such as „Új étel” for a
  // name that was created since, while it asks again.
  gcTime: 0,
  placeholderData: keepPreviousData,
  retry: false,
  // Without a network it fails at once, as any other request.
  networkMode: "always",
} as const

/** A dish as the slot holds it: what the picker shows of it. */
export interface PickedDish {
  /** The dish's id. */
  readonly id: number
  /** Its name. */
  readonly name: string
  /** Its course. */
  readonly course: DishCourse
}

/** A dish that the server offered, under the course of its group. */
interface DishEntry {
  readonly kind: "dish"
  /** The dish as the answer sent it. */
  readonly dish: DishPickerOption
  /** The course of its group. */
  readonly course: DishCourse
}

/** „Új étel: <név>”, the inline create of the typed name. */
interface CreateEntry {
  readonly kind: "create"
  /** The trimmed term, which becomes the dish's name. */
  readonly name: string
}

/** The dish that refused an inline create, offered instead. */
interface ExistingEntry {
  readonly kind: "existing"
  /**
   * The dish, as the refusal named it, with the course that the refused
   * create asked for.
   */
  readonly dish: TakenDish
}

/** One entry of the popup's list that the editor can choose. */
export type PickerEntry = DishEntry | CreateEntry | ExistingEntry

/** One group of an answer, with its entries. */
interface ShownGroup {
  /** The group's course, which heads it. */
  readonly course: DishCourse
  /** Its dishes, in the server's order. */
  readonly entries: readonly DishEntry[]
}

/**
 * The key of an entry, unique in one list: the part of its element's id
 * after the list's id.
 *
 * @param entry - the entry.
 * @returns `dish-<id>`, `create` or `existing-<id>`.
 */
export function entryKey(entry: PickerEntry): string {
  switch (entry.kind) {
    case "dish":
      return `dish-${String(entry.dish.id)}`
    case "create":
      return "create"
    case "existing":
      return `existing-${String(entry.dish.id)}`
  }
}

/**
 * The groups of an answer as the list shows them.
 *
 * @param answer - the server's answer, or `undefined` while there is none to
 *   show.
 * @returns every group with its dishes, the server's order kept.
 */
export function shownGroups(
  answer: DishPickerResponse | undefined
): ShownGroup[] {
  return (answer?.groups ?? []).map(({ course, dishes }) => ({
    course,
    entries: dishes.map((dish): DishEntry => ({ kind: "dish", dish, course })),
  }))
}

/** What {@link extraEntries} decides on. */
export interface ExtraEntriesState {
  /** The trimmed term that the answer is for. */
  readonly term: string
  /**
   * Whether the answer is the term's and the course's own and was read
   * without a failure.
   */
  readonly isAnswered: boolean
  /** The slot's course, whose dishes decide on „Új étel”. */
  readonly course: DishCourse
  /** The answer's groups, as {@link shownGroups} gives them. */
  readonly groups: readonly ShownGroup[]
  /** The dish that refused the last inline create, if any. */
  readonly taken: TakenDish | undefined
}

/**
 * Whether the answer lists a dish of a course whose name is the term.
 *
 * @param groups - the answer's groups.
 * @param course - the course.
 * @returns `true` when a dish of the course's group carries the server's
 *   mark (`exact`: its name is the term without regard to case and accents).
 */
export function hasExactName(
  groups: readonly ShownGroup[],
  course: DishCourse
): boolean {
  return groups.some(
    (group) =>
      group.course === course && group.entries.some(({ dish }) => dish.exact)
  )
}

/**
 * The entries that follow the groups.
 *
 * „Új étel” is offered unless the slot's course has a dish of the name
 * ("Offer it unless the exact name exists in the course", research:
 * DECISIONS R66 (D306)): beside dishes that only contain the term, and
 * beside a dish of another course with the name, too.
 *
 * @param state - what the popup knows; see {@link ExtraEntriesState}.
 * @returns the dish that refused the last inline create, when one did;
 *   otherwise „Új étel” when an answer for a term lists no dish of the
 *   slot's course with the term's name ({@link hasExactName}); nothing
 *   otherwise.
 */
export function extraEntries({
  term,
  isAnswered,
  course,
  groups,
  taken,
}: ExtraEntriesState): (CreateEntry | ExistingEntry)[] {
  if (taken !== undefined) {
    return [{ kind: "existing", dish: taken }]
  }
  if (isAnswered && term !== "" && !hasExactName(groups, course)) {
    return [{ kind: "create", name: term }]
  }
  return []
}

/**
 * The message of a refused inline create.
 *
 * @param error - the rejection of `createDishInPicker`.
 * @returns the envelope's message (`errors.<code>` with its params, or the
 *   server's text for a code this build does not know), or the message of
 *   an answer without an envelope, such as a network failure's.
 */
export function createFailure(error: unknown): UiMessage {
  const envelope =
    error instanceof HttpError ? parseErrorEnvelope(error.body) : undefined
  return envelope === undefined
    ? keyMessage(REFUSED_WITHOUT_ENVELOPE_KEY)
    : envelopeMessage(envelope)
}

/**
 * The course of a slot.
 *
 * @param switched - the course that the editor switched the slot to, if any.
 * @param chosen - the course of the dish that the slot holds, if known.
 * @param defaultCourse - the slot's own course.
 * @returns the first of the three that is given.
 */
export function slotCourse(
  switched: DishCourse | undefined,
  chosen: DishCourse | undefined,
  defaultCourse: DishCourse
): DishCourse {
  return switched ?? chosen ?? defaultCourse
}

/** A press of „Új étel”, which its answer is compared with. */
interface CreatePress {
  /** Its place in the order of the slot's choices and presses. */
  readonly turn: number
  /** The dish that the slot held then, if any. */
  readonly held: number | undefined
}

/** Props of {@link DishSearch}. */
interface DishSearchProps {
  /**
   * What the search box holds. Its holder keeps it, so that the characters
   * typed on the slot's button while the popup opens join it
   * (`./slot-keys.ts`).
   */
  readonly text: string
  /** Called with what the editor typed into the search box. */
  readonly onText: (text: string) => void
  /** Takes the search box, which the slot's button gives the focus to. */
  readonly input: RefObject<HTMLInputElement | null>
  /** The slot's course. */
  readonly course: DishCourse
  /** Called with the course that the editor switched the slot to. */
  readonly onCourse: (course: DishCourse) => void
  /** The id of the dish that the slot holds, which is ticked. */
  readonly chosen: number | undefined
  /** Called with the dish that the editor chose. */
  readonly onChoose: (dish: PickedDish) => void
  /**
   * Called when „Új étel” is pressed.
   *
   * @returns the press, for `onCreated`.
   */
  readonly onCreate: () => CreatePress
  /**
   * Called with a dish that „Új étel” made, also when this popup is gone.
   *
   * @param dish - the new dish.
   * @param press - what `onCreate` returned for it.
   * @param isShown - whether the popup of the press is still there.
   */
  readonly onCreated: (
    dish: PickedDish,
    press: CreatePress,
    isShown: boolean
  ) => void
  /**
   * Whether the popup is open. A closing popup asks the server nothing more:
   * the chosen dish's course becomes the slot's at once, which would be a
   * new question while the popup goes away.
   */
  readonly isOpen: boolean
}

/**
 * The inside of the popup: the search box, which has the focus when the
 * popup opens, the slot's course, the offered dishes and a line that says
 * what else there is. It is mounted while the popup is open, so every
 * opening asks the server again, for the term that it starts with: an empty
 * one, or the characters typed on the slot's button (`./slot-keys.ts`).
 *
 * @param props - see {@link DishSearchProps}.
 * @returns the search.
 */
function DishSearch({
  text,
  onText,
  input,
  course,
  onCourse,
  chosen,
  onChoose,
  onCreate,
  onCreated,
  isOpen,
}: DishSearchProps) {
  const t = useT()
  const listId = useId()
  const courseName = useId()
  const dataProvider = useDataProvider<AdminDataProvider>()
  const queryClient = useQueryClient()
  // An opening with typed characters asks for them at once.
  const [term, setTerm] = useState(() => text.trim())
  const [highlightedKey, setHighlightedKey] = useState<string>()
  // What a refused inline create left: the dish that has the name, and the
  // refusal's message. A new term or course clears both.
  const [taken, setTaken] = useState<TakenDish>()
  const [failure, setFailure] = useState<UiMessage>()
  // The search moves on as the text changes, typed in the box or on the
  // slot's button: the highlight and a refusal's offer go with the old
  // text (React's adjustment of state to a changed prop, during render).
  const [seenText, setSeenText] = useState(text)
  if (seenText !== text) {
    setSeenText(text)
    setTaken(undefined)
    setFailure(undefined)
    setHighlightedKey(undefined)
  }
  // The caret goes after the characters that the slot's button took, once,
  // when the box first gets the focus.
  const placedCaret = useRef(false)
  useEffect(() => {
    const pause = setTimeout(() => {
      setTerm(text.trim())
    }, TYPING_PAUSE)
    return () => {
      clearTimeout(pause)
    }
  }, [text])
  const answer = useQuery({
    queryKey: [DISHES_RESOURCE, "getDishPicker", { term, course }] as const,
    queryFn: async ({ signal }) => {
      const { data } = await dataProvider.getDishPicker(DISHES_RESOURCE, {
        term,
        course,
        signal,
      })
      return data
    },
    ...PICKER_QUERY,
    enabled: isOpen,
  })
  const { isClosed: isCreating, press: pressCreate } = usePressOnce()
  const isShown = useIsMounted()
  // The course goes in with the name, so that a refusal is read with the
  // course that the create asked for, whatever the slot shows when it comes
  // (the chosen dish's record can arrive meanwhile and move the slot's course).
  const { mutate: create } = useMutation({
    // Never held back until the network returns: it would be sent then,
    // whoever is signed in (`admin/CLAUDE.md`, "One sign-out").
    networkMode: "always",
    gcTime: MUTATION_GC_TIME,
    onMutate: () => onCreate(),
    mutationFn: async (params: DishInPickerParams) => {
      const { data } = await dataProvider.createDishInPicker(
        DISHES_RESOURCE,
        params
      )
      return data
    },
    onSuccess: (dish, _params, createPress) => {
      // ra-core answers a call that ended in a sign-out with `{ data: {} }`.
      const { id }: Partial<DishResponse> = dish
      if (id === undefined) {
        return
      }
      // Every list, record and picker answer of the dishes lacks it.
      void queryClient.invalidateQueries({ queryKey: [DISHES_RESOURCE] })
      onCreated(dish, createPress, isShown.current)
    },
    onError: (error, { course: asked }) => {
      setTaken(takenDish(error, asked))
      setFailure(createFailure(error))
      // A click on „Új étel” took the focus: Enter chooses the offered dish.
      input.current?.focus()
    },
  })

  // The last answer stays until the next one is there. Nothing can be chosen
  // from it: Enter right after the typing would take a dish of the old one.
  const isStale = text.trim() !== term || answer.isPlaceholderData
  // The list is still being filled, before the first answer too, when there
  // is no last one to show.
  const isFilling = isStale || answer.isPending
  const groups = answer.isError ? [] : shownGroups(answer.data)
  const offered = groups.flatMap((group) => group.entries)
  const isAnswered = answer.isSuccess && !isStale
  const extras = extraEntries({
    term,
    isAnswered,
    course,
    groups,
    taken,
  })
  const entries: readonly PickerEntry[] = [...offered, ...extras]
  // The first entry, until the arrow keys or the mouse move on.
  const highlighted = Math.max(
    entries.findIndex((entry) => entryKey(entry) === highlightedKey),
    0
  )
  const highlightedEntry = entries.at(highlighted)
  const idOf = (entry: PickerEntry) => `${listId}-${entryKey(entry)}`

  const forget = () => {
    setTaken(undefined)
    setFailure(undefined)
    setHighlightedKey(undefined)
  }
  const choose = (entry: PickerEntry) => {
    if (isCreating) {
      return
    }
    switch (entry.kind) {
      case "dish":
        if (!isStale) {
          onChoose({ ...entry.dish, course: entry.course })
        }
        return
      case "create":
        // A popup that is closed fades out, and its options with it.
        if (!isStale && isOpen) {
          pressCreate((end) => {
            setFailure(undefined)
            create(
              { name: entry.name, course },
              {
                onSettled: (_dish, error) => {
                  end(error)
                },
              }
            )
          })
        }
        return
      case "existing":
        // The refusal named a live dish of the course that the create asked
        // for, which the entry carries.
        onChoose(entry.dish)
        return
    }
  }
  const press = (event: KeyboardEvent) => {
    const step = STEPS.get(event.key)
    if (step === undefined && event.key !== "Enter") {
      return
    }
    event.preventDefault()
    if (highlightedEntry === undefined || repeatsEnter(event)) {
      return
    }
    if (step === undefined) {
      choose(highlightedEntry)
      return
    }
    const next =
      entries[Math.min(Math.max(highlighted + step, 0), entries.length - 1)]
    setHighlightedKey(entryKey(next))
    document.getElementById(idOf(next))?.scrollIntoView({ block: "nearest" })
  }

  /**
   * The props that every entry's `option` element shares.
   *
   * @param entry - the entry.
   * @returns its id, state, look and handlers.
   */
  const optionProps = (entry: PickerEntry) => ({
    id: idOf(entry),
    role: "option",
    "aria-selected": entry.kind === "dish" && entry.dish.id === chosen,
    className: cn(
      "flex cursor-default items-baseline gap-2 rounded-sm px-2 py-1.5 text-sm select-none",
      highlightedEntry !== undefined &&
        entryKey(highlightedEntry) === entryKey(entry) &&
        "bg-muted"
    ),
    onMouseMove: () => {
      setHighlightedKey(entryKey(entry))
    },
    onClick: () => {
      choose(entry)
    },
  })

  let status: MessageKey | undefined
  if (isCreating) {
    status = "resources.dishes.picker.creating"
  } else if (answer.isError) {
    status = "app.form.picker.failed"
  } else if (isAnswered) {
    if (offered.length === 0) {
      status = "app.form.picker.no_match"
    } else if (offered.length >= PICKER_LIMIT) {
      status = "resources.dishes.picker.limit"
    }
  }
  return (
    <div className="flex min-h-0 flex-col gap-2 p-1 in-data-scrolls:shrink-0">
      <Input
        ref={input}
        className="shrink-0"
        role="combobox"
        aria-label={t("app.form.picker.search")}
        aria-autocomplete="list"
        aria-expanded
        aria-controls={listId}
        aria-activedescendant={
          highlightedEntry === undefined ? undefined : idOf(highlightedEntry)
        }
        autoComplete="off"
        maxLength={MAX_TERM}
        value={text}
        onChange={(event) => {
          // The new text clears the highlight and a refusal's offer, above.
          onText(event.target.value)
        }}
        onFocus={(event) => {
          if (!placedCaret.current) {
            placedCaret.current = true
            const { length } = event.currentTarget.value
            event.currentTarget.setSelectionRange(length, length)
          }
        }}
        onKeyDown={press}
      />
      {/* The course stays while an inline create runs: its refusal says that
          this course has the name, and is shown under the course it is about. */}
      <fieldset
        disabled={isCreating}
        className="flex flex-wrap items-center gap-x-4 gap-y-1 px-2 pt-1 text-sm"
      >
        <legend className="float-left mr-2 font-medium">
          {t("resources.dishes.picker.course")}
        </legend>
        {DISH_COURSES.map((one) => (
          <label key={one} className="flex items-center gap-1.5">
            <input
              type="radio"
              name={courseName}
              value={one}
              checked={one === course}
              className="accent-primary"
              onChange={(event) => {
                if (isDishCourse(event.target.value)) {
                  forget()
                  onCourse(event.target.value)
                }
              }}
            />
            {t(`enums.dish_course.${one}`)}
          </label>
        ))}
      </fieldset>
      <div
        id={listId}
        role="listbox"
        aria-label={t("app.form.picker.offered")}
        aria-busy={isFilling || isCreating}
        className={cn(
          // In a low window the list gets shorter and the input stays, down to
          // the height of three entries. Where that is still too much, the
          // whole popup scrolls instead, and the list in it does not.
          "max-h-80 overflow-y-auto in-data-scrolls:max-h-none",
          entries.length < 3 ? "shrink-0" : "min-h-24",
          isStale && "opacity-50"
        )}
      >
        {groups.map((group) => (
          <div
            key={group.course}
            role="group"
            aria-labelledby={`${listId}-${group.course}`}
          >
            <div
              id={`${listId}-${group.course}`}
              role="presentation"
              className="px-2 pt-2 pb-1 text-xs font-medium text-muted-foreground"
            >
              {t(`enums.dish_course.${group.course}`)}
            </div>
            {group.entries.map((entry) => (
              <div key={entry.dish.id} {...optionProps(entry)}>
                <span className="min-w-0 wrap-anywhere">{entry.dish.name}</span>
                {/* A word gap in the option's name, which the flex layout hides. */}{" "}
                <span className="ml-auto shrink-0 text-xs text-muted-foreground">
                  {entry.dish.last_used === null
                    ? t("resources.dishes.picker.usage", {
                        days: entry.dish.days,
                      })
                    : t("resources.dishes.picker.usage_last", {
                        days: entry.dish.days,
                        day: formatDay(entry.dish.last_used),
                      })}
                </span>
                {entry.dish.id === chosen ? (
                  <CheckIcon className="size-4 shrink-0 self-center" />
                ) : null}
              </div>
            ))}
          </div>
        ))}
        {extras.map((entry) => (
          <div key={entryKey(entry)} {...optionProps(entry)}>
            <PlusIcon className="size-4 shrink-0 self-center" />
            <span className="min-w-0 wrap-anywhere">
              {entry.kind === "create"
                ? t("resources.dishes.picker.create", { name: entry.name })
                : t("resources.dishes.picker.existing", {
                    name: entry.dish.name,
                  })}
            </span>
          </div>
        ))}
      </div>
      {failure === undefined ? null : (
        <p role="alert" className="px-2 text-sm text-destructive">
          {failure.kind === "key"
            ? t(failure.key, failure.values)
            : failure.text}
        </p>
      )}
      <p role="status" className="px-2 py-1 text-sm text-muted-foreground">
        {status === undefined ? null : t(status)}
      </p>
    </div>
  )
}

/** Props of {@link DishPickerControl}. */
export interface DishPickerControlProps {
  /** The id of the field's button, which its label and messages name. */
  readonly id: string
  /**
   * The field's path in the form, whose error the field shows, such as
   * `dish_ids.1`.
   */
  readonly name: string
  /** The form value's source, for the label's marker. */
  readonly source: string
  /** The `hu.ts` key of the field's label. */
  readonly label: MessageKey
  /** The dish's id or `null`, as the form holds it. */
  readonly value: unknown
  /**
   * The slot's course while it holds no dish and the editor has not switched
   * it.
   */
  readonly defaultCourse: DishCourse
  /**
   * Called with the slot's new value. The dishes that „Új étel” made for two
   * slots may be answered between two renders, so a holder of several slots
   * changes their value of that moment, not the one that it rendered.
   *
   * @param value - the chosen dish's id, or `null` when it was taken off.
   */
  readonly onChange: (value: number | null) => void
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
  /** The `hu.ts` key of the help text under the field. */
  readonly helperText?: MessageKey
  /**
   * Whether the slot is entered from the keyboard as a cell of the week
   * editor's grid (`./slot-keys.ts`): its button is its one Tab stop, a
   * character typed on it opens the search with that character, and Delete
   * or Backspace take its dish off, whose „×” is then no Tab stop.
   */
  readonly keyboardEntry?: boolean
  /**
   * Whether the slot shows its course under its label, as the week editor's
   * grid does („Fogás: Leves”, ADR 0018 §4.2, "Slots"): the course that its
   * search offers first and gives a new dish, which „Fogás” in the popup
   * switches.
   */
  readonly showCourse?: boolean
}

/**
 * Renders one dish slot whose value its caller holds, such as one of a
 * canteen day's three slots (`src/resources/canteen-days/DishSlotsInput.tsx`).
 *
 * @param props - see {@link DishPickerControlProps}.
 * @returns the label, the chosen dish, the button of the popup, the help text
 *   and the error of `name`.
 */
export function DishPickerControl({
  id,
  name,
  source,
  label,
  value,
  defaultCourse,
  onChange,
  onBlur,
  buttonRef,
  disabled,
  helperText,
  keyboardEntry = false,
  showCourse = false,
}: DishPickerControlProps) {
  const t = useT()
  const resource = useResourceContext()
  const labelId = useId()
  const actionId = useId()
  const courseId = useId()
  const trigger = useRef<HTMLButtonElement>(null)
  const searchInput = useRef<HTMLInputElement>(null)
  const popup = useRef<HTMLDivElement>(null)
  const [isOpen, setOpen] = useState(false)
  // What the popup's search box holds; an opening with the pointer, Enter or
  // Space starts it empty, one with a typed character with that character.
  const [text, setText] = useState("")
  // The course that the editor switched the slot to, until a dish is chosen.
  const [switched, setSwitched] = useState<DishCourse>()
  // The dishes chosen here, until the server has answered them.
  const [picked, setPicked] = useState<readonly PickedDish[]>([])
  // Every choice and every press of „Új étel” takes the next turn. The slot
  // notes the turn of the dish that it got last, at once and not with the next
  // render, since two creates may be answered before that.
  const turns = useRef(0)
  const latest = useRef<{ readonly id: number; readonly turn: number }>(
    undefined
  )
  const { errors } = useFormState({ name })
  const error: unknown = get(errors, name)

  const ids = typeof value === "number" ? [value] : []
  const names = useGetMany(
    DISHES_RESOURCE,
    { ids },
    { placeholderData: keepPreviousData }
  )
  // A refused dish may have gone to the trash since its name was read.
  const { refetch } = names
  useEffect(() => {
    if (error !== undefined) {
      void refetch()
    }
  }, [error, refetch])

  const isAnswered = names.isSuccess && !names.isPlaceholderData
  const stored = names.data?.find((dish) => dish.id === value)
  const known = picked.find((dish) => dish.id === value)
  const storedName: unknown = stored?.name
  const storedCourse: unknown = stored?.course
  const course = slotCourse(
    switched,
    isDishCourse(storedCourse) ? storedCourse : known?.course,
    defaultCourse
  )
  let shown: string | undefined
  if (typeof value === "number") {
    const text = typeof storedName === "string" ? storedName : known?.name
    if (text === undefined && names.isPending) {
      shown = "…"
    } else if (stored === undefined && isAnswered) {
      shown = t("app.form.picker.unavailable", {
        name: text ?? `#${String(value)}`,
      })
    } else {
      shown = text ?? `#${String(value)}`
    }
  }

  const nextTurn = () => {
    turns.current += 1
    return turns.current
  }
  const take = (dish: PickedDish, turn: number) => {
    latest.current = { id: dish.id, turn }
    setPicked((before) => [...before, dish])
    onChange(dish.id)
  }
  const choose = (dish: PickedDish, turn: number) => {
    take(dish, turn)
    setSwitched(undefined)
    // Now, not once the popup has faded out: a Tab pressed before that would
    // go to „Fogás” in the closing popup, and the next dish would replace
    // this one. An inline create may be answered after the editor has moved
    // on, whose focus stays where it is.
    returnFocus(popup.current, trigger.current)
    setOpen(false)
  }
  // `useEvent`: the answer may come when the popup of the press is long gone,
  // and it must meet the value and the holder's `onChange` of that moment.
  // Those of the press would put back what the holder's other slots held.
  const takeCreated = useEvent(
    (dish: PickedDish, { turn, held }: CreatePress, isShown: boolean) => {
      const last = latest.current
      if (last !== undefined && last.turn > turn) {
        // The editor chose or made another dish for the slot later. That one
        // stays, or was taken off again.
        return
      }
      if (typeof value === "number" && value !== held && value !== last?.id) {
        // The form was filled anew since, as with an earlier version, which
        // stays. An older create's dish does not: this one replaces it.
        return
      }
      if (isOpen && !isShown) {
        // Opened again, for another search, which goes on.
        take(dish, turn)
        return
      }
      choose(dish, turn)
    }
  )
  /**
   * Keeps a held Enter from pressing the slot's button again
   * ({@link repeatsEnter}), and applies the grid's keyboard
   * ({@link slotKeyAction}) to every other key pressed on it when the slot
   * has one (`keyboardEntry`).
   *
   * @param event - the key press.
   */
  const pressOnButton = (event: KeyboardEvent<HTMLButtonElement>) => {
    if (repeatsEnter(event)) {
      event.preventDefault()
      return
    }
    if (!keyboardEntry) {
      return
    }
    const keyAction = slotKeyAction(
      {
        key: event.key,
        ctrlKey: event.ctrlKey,
        metaKey: event.metaKey,
        altKey: event.altKey,
        altGraph: event.getModifierState("AltGraph"),
        isComposing: event.nativeEvent.isComposing,
      },
      { holdsDish: typeof value === "number", isOpen }
    )
    switch (keyAction.kind) {
      case "search":
        // The character is the search's, never a key of the page.
        event.preventDefault()
        setText((before) =>
          searchTextAfter(before, isOpen, keyAction.text, MAX_TERM)
        )
        if (isOpen) {
          // The popup is open, and its search box takes the next ones.
          searchInput.current?.focus()
        } else {
          // Base UI moves the focus into the search box a frame later; the
          // characters typed until then come here and join the search.
          setOpen(true)
        }
        return
      case "clear":
        event.preventDefault()
        onChange(null)
        return
      case "pass":
        return
    }
  }
  const action: MessageKey =
    shown === undefined ? "app.form.picker.choose" : "app.form.picker.replace"
  // The ids that the kit gives its help text and its error, after the
  // slot's course.
  const describedBy = [
    showCourse ? courseId : "",
    helperText === undefined ? "" : `${id}-description`,
    error === undefined ? "" : `${id}-message`,
  ]
    .join(" ")
    .trim()
  return (
    <FormField id={id} name={name}>
      <FormLabel id={labelId}>
        <FieldTitle label={label} source={source} resource={resource} />
      </FormLabel>
      {showCourse ? (
        <p id={courseId} className="text-xs text-muted-foreground">
          {t("resources.dishes.picker.slot_course", {
            course: t(`enums.dish_course.${course}`),
          })}
        </p>
      ) : null}
      {shown === undefined ? null : (
        <ul aria-labelledby={labelId} className="flex flex-wrap gap-2">
          <li className="max-w-full">
            <Badge
              variant="secondary"
              className="h-auto max-w-full py-0 pr-0 text-sm whitespace-normal"
            >
              <span className="min-w-0 wrap-anywhere">{shown}</span>
              <Button
                type="button"
                variant="ghost"
                size="icon-xs"
                aria-label={t("app.form.picker.remove", { name: shown })}
                disabled={disabled}
                // In the week editor's grid, Tab moves from slot to slot;
                // Delete and Backspace on the slot's button take the dish
                // off instead (`./slot-keys.ts`).
                tabIndex={keyboardEntry ? -1 : undefined}
                onClick={() => {
                  onChange(null)
                  // This button goes away, and the focus with it.
                  trigger.current?.focus()
                }}
              >
                <XIcon />
              </Button>
            </Badge>
          </li>
        </ul>
      )}
      <Popover
        open={isOpen}
        onOpenChange={(next, { reason }) => {
          // Base UI asks only for the pointer's, Enter's and Space's
          // openings, each with an empty search; a typed character opens
          // the popup in `pressOnButton`, with that character.
          if (next) {
            setText("")
          } else if (reason === "escape-key") {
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
          aria-keyshortcuts={
            keyboardEntry && shown !== undefined
              ? CLEAR_KEY_SHORTCUTS
              : undefined
          }
          disabled={disabled}
          onBlur={onBlur}
          onKeyDown={pressOnButton}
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
          className="w-96 max-w-[calc(100vw-2rem)] p-0"
        >
          <DishSearch
            text={text}
            onText={setText}
            input={searchInput}
            course={course}
            onCourse={setSwitched}
            chosen={typeof value === "number" ? value : undefined}
            onChoose={(dish) => {
              choose(dish, nextTurn())
            }}
            onCreate={() => ({
              turn: nextTurn(),
              held: typeof value === "number" ? value : undefined,
            })}
            onCreated={takeCreated}
            isOpen={isOpen}
          />
        </PopoverContent>
      </Popover>
      <InputHelperText helperText={helperText} />
      <FormError />
    </FormField>
  )
}
