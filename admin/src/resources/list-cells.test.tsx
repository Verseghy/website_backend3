/**
 * The cells of every list of the admin (parity SHR-05): a text longer than 40
 * characters is cut there, and the whole of it is the cell's tooltip; the
 * record's form shows it in full.
 *
 * The test opens each list that ra-core has registered, and the trashes that
 * have a page of their own, with a live record and one in the trash whose
 * every text is long, and looks at every text in the rows. A list that is
 * registered without a sample fails, and so does a cell that shows a long
 * text whole, unless it is listed in {@link SHOWN_WHOLE}, and a list in whose
 * rows no long text is found, unless {@link WITHOUT_TEXT} says why.
 */
import { waitFor } from "@testing-library/react"
import { describe, expect, it } from "vitest"

import { hu } from "@/i18n/hu"
import { sampleRecords } from "@/test/sample-records"
import { mountWholeAdmin, registeredScreens } from "@/test/whole-admin"

import { LIST_CELL_MAX_CHARACTERS, truncateText } from "./truncate-text"

/** What follows the member's name in every text of a sample. */
const REST = " árvíztűrő tükörfúrógép 👩‍👩‍👧".repeat(4)

/** Records whose every text is long and starts with its member's name. */
const RECORDS = sampleRecords((member) => `${member}${REST}`)

/** The pages of the lists that are no resource's list page, by their name. */
const OTHER_LISTS: Readonly<Record<string, string>> = {
  media_trash: "/media/trash",
  // The menu is a tree; its trash is a table of its own in the tree's place.
  menu_items_trash: "/menu_items/trash",
}

/** The lists that show no text of a person, with the reason. */
const WITHOUT_TEXT: Readonly<Record<string, string>> = {
  roles: "the names of the roles and the permissions are the admin's own",
  permissions: "as the roles",
}

/** A list whose rows are no text of a person, or are checked elsewhere. */
const NOT_OPENED: Readonly<Record<string, string>> = {
  canteen_weeks:
    "the week's grid is no list of records; it cuts the dishes' names (CanteenWeekPage.test.tsx)",
  site_settings: "one record, whose page is its form",
}

/**
 * The cells that show a long text whole, by the resource (`*` for every one)
 * and the column's heading, „” for the items of a tree.
 */
const SHOWN_WHOLE: Readonly<Record<string, string>> = {
  [`* ${hu.trash.deleted_by}`]:
    "an account's name, which the list's reader may have no page for; the cell wraps",
  [`activity ${hu.resources.activity.fields.actor}`]:
    "an account's name, as in the trash; the cell wraps",
  [`media ${hu.resources.media.fields.name}`]:
    "a file has no form that would show its name in full, and the end of the name tells the files apart; the cell wraps",
  // The tree of folders beside the list, which has no column.
  "media ": "a folder's name, as in the list; the tree wraps",
  [`media_trash ${hu.resources.media.fields.path}`]:
    "as the name in the library: nothing else shows the whole path; the cell wraps",
}

/** What the admin writes before a cut text: a dish's course („Leves: ”). */
const PREFIXES: readonly string[] = Object.values(hu.enums.dish_course).map(
  (course) =>
    hu.resources.canteen_days.dish
      .replace("%{course}", course)
      .replace("%{name}", "")
)

/** One text of a row. */
interface CellText {
  /** The heading of its column, or „” outside a table. */
  readonly column: string
  /** The text. */
  readonly text: string
  /** The tooltip of the closest element that has one. */
  readonly title: string | null
}

/**
 * The texts of the rows on the page.
 *
 * @param container - the page.
 * @returns the texts of every cell, or of every item of a tree.
 */
function rowTexts(container: HTMLElement): readonly CellText[] {
  const main = container.querySelector("main")
  if (main === null) {
    return []
  }
  const headings = [...main.querySelectorAll("thead th")].map((heading) =>
    heading.textContent.trim()
  )
  // An item of a tree holds its children's items, which are looked at on
  // their own; a table's cell may hold a list, which is the cell's text.
  const rows = [
    ...main.querySelectorAll("tbody td, [role=tree] li, nav li"),
  ].filter((row) => row.tagName !== "LI" || row.querySelector("li") === null)
  return rows.flatMap((cell) => {
    const column =
      cell instanceof HTMLTableCellElement
        ? (headings[cell.cellIndex] ?? "")
        : ""
    const walker = document.createTreeWalker(cell, NodeFilter.SHOW_TEXT)
    const texts: CellText[] = []
    while (walker.nextNode() !== null) {
      const node = walker.currentNode
      texts.push({
        column,
        text: node.textContent ?? "",
        title:
          node.parentElement?.closest("[title]")?.getAttribute("title") ?? null,
      })
    }
    return texts
  })
}

/**
 * The text of a cell that is the record's.
 *
 * @param cell - the text.
 * @returns the text without one of the {@link PREFIXES}.
 */
function ownText({ text }: CellText): string {
  const prefix = PREFIXES.find((one) => text.startsWith(one)) ?? ""
  return text.slice(prefix.length)
}

/**
 * Whether a cell keeps to SHR-05.
 *
 * @param cell - the text.
 * @returns `true` for a short text, and for a cut one whose tooltip is the
 *   whole of it.
 */
function isWithinLimit(cell: CellText): boolean {
  const own = ownText(cell)
  // `truncateText` leaves its own result alone: 40 characters and the
  // ellipsis.
  if (truncateText(own) !== own) {
    return false
  }
  return (
    !isLong(cell) || (cell.title !== null && truncateText(cell.title) === own)
  )
}

/**
 * Whether a cell shows a long text, cut or whole.
 *
 * @param cell - the text.
 * @returns `false` for a text that fits.
 */
function isLong(cell: CellText): boolean {
  const own = ownText(cell)
  return (
    truncateText(own) !== own ||
    (own.length > LIST_CELL_MAX_CHARACTERS && own.endsWith("…"))
  )
}

/**
 * What is wrong with a list in whose rows no long text is found: it would pass
 * whatever its cells do.
 *
 * @param resource - the list's resource.
 * @returns the sentence.
 */
function nothingFound(resource: string): string {
  return `${resource}: SHR-05, no long text is found in the rows, so nothing is checked`
}

/**
 * What is wrong with the texts of a list.
 *
 * @param resource - the list's resource.
 * @param texts - its {@link rowTexts}.
 * @returns one sentence per column that shows too much, or that is cut
 *   without its tooltip, per column of {@link SHOWN_WHOLE} that no longer
 *   shows a long text, and for a list without any long text.
 */
function cellProblems(
  resource: string,
  texts: readonly CellText[]
): readonly string[] {
  const columns = [...new Set(texts.map(({ column }) => column))]
  const problems = columns.flatMap((column) => {
    const isWhole = texts.some(
      (cell) => cell.column === column && !isWithinLimit(cell)
    )
    const mayBeWhole =
      `* ${column}` in SHOWN_WHOLE || `${resource} ${column}` in SHOWN_WHOLE
    const name = `${resource}, „${column}”: SHR-05`
    if (isWhole && !mayBeWhole) {
      return [
        `${name}, shows more than ${LIST_CELL_MAX_CHARACTERS} characters, or cuts them without the whole text in the tooltip`,
      ]
    }
    return mayBeWhole && !isWhole
      ? [`${name}, shows no long text any more: take it out of SHOWN_WHOLE`]
      : []
  })
  const hasLong = texts.some(isLong)
  if (!hasLong && !(resource in WITHOUT_TEXT)) {
    problems.push(nothingFound(resource))
  }
  if (hasLong && resource in WITHOUT_TEXT) {
    problems.push(
      `${resource}: SHR-05, shows a long text: take it out of WITHOUT_TEXT`
    )
  }
  return problems
}

/**
 * The rows of a list: the record, and beside a record that can be deleted
 * one in the trash.
 *
 * @param record - a sample.
 * @returns the rows.
 */
function liveAndTrashed(record: object): readonly object[] {
  if (!("version" in record)) {
    return [record]
  }
  // The trash shows its columns for rows that have `deleted`.
  const trashed = { ...record, id: 2, deleted: RECORDS.trash.deleted }
  return [
    record,
    "parent_name" in record
      ? // A menu item's group, which only its trash names.
        { ...trashed, parent_id: 3, parent_name: `parent_name${REST}` }
      : trashed,
  ]
}

/**
 * The strings of `record` that are neither long nor of a form of their own.
 *
 * @param record - a value of a sample.
 * @param path - its place.
 * @returns their places.
 */
function shortTexts(record: unknown, path: string): readonly string[] {
  if (typeof record === "string") {
    const isFormal =
      /^(#[0-9A-F]{6}|\d{4}-\d{2}-\d{2}.*|[\d/-]+|[a-z_ ]+|uploads\/\S+|\/storage\/\S+|https:\/\/\S+)$/
    return record.endsWith(REST) || isFormal.test(record) ? [] : [path]
  }
  return typeof record === "object" && record !== null
    ? Object.entries(record).flatMap(([name, value]) =>
        shortTexts(value, `${path}.${name}`)
      )
    : []
}

describe("the cells of a list (SHR-05)", () => {
  const listed = [
    ...new Set([...Object.keys(RECORDS), ...Object.keys(OTHER_LISTS)]),
  ].filter((name) => !(name in NOT_OPENED))

  it.each(listed)(
    "%s: a long text is cut to 40 characters, with the whole of it in the tooltip",
    async (name) => {
      const { container, unanswered } = mountWholeAdmin(
        OTHER_LISTS[name] ?? `/${name}`,
        RECORDS,
        { rows: liveAndTrashed }
      )
      const problems = await waitFor(() => {
        // The path above a folder's list is there before its rows are.
        const texts = rowTexts(container)
        const found = cellProblems(name, texts)
        expect(texts.length).toBeGreaterThan(0)
        expect(found).not.toContain(nothingFound(name))
        return found
      })
      expect(problems).toEqual([])
      expect(unanswered).toEqual([])
    }
  )

  it("opens every list that the admin registers", async () => {
    const lists = (await registeredScreens(RECORDS))
      .filter(({ hasList }) => hasList)
      .map(({ name }) => name)
    expect(lists).toContain("labels")
    const known = [...listed, ...Object.keys(NOT_OPENED)]
    expect(
      lists.filter((name) => !known.includes(name)),
      "Give these a record in src/test/sample-records.ts"
    ).toEqual([])
  })

  it("takes every text of a person from the test", () => {
    expect(shortTexts(RECORDS, "sample")).toEqual([])
  })

  it("names the list, the column and the rule of a cell that is not cut", () => {
    const text = `Név${REST}`
    const cell = { column: "Név", text, title: null }
    const cut = { ...cell, text: truncateText(text), title: text }
    const problem =
      "labels, „Név”: SHR-05, shows more than 40 characters, or cuts them without the whole text in the tooltip"
    expect(cellProblems("labels", [cut])).toEqual([])
    expect(cellProblems("labels", [cut, cell])).toEqual([problem])
    expect(cellProblems("labels", [{ ...cut, title: null }])).toEqual([problem])
    // A registered cell, and one that no longer needs to be.
    expect(cellProblems("media", [cell])).toEqual([])
    expect(cellProblems("media", [cut])).toEqual([
      "media, „Név”: SHR-05, shows no long text any more: take it out of SHOWN_WHOLE",
    ])
  })

  it("names a list whose rows show no long text, unless it is known to have none", () => {
    const short = { column: "Név", text: "Név", title: null }
    const nothing = nothingFound("labels")
    expect(cellProblems("labels", [short])).toEqual([nothing])
    expect(cellProblems("labels", [])).toEqual([nothing])
    expect(cellProblems("roles", [short])).toEqual([])
    const text = `Név${REST}`
    const cut = { ...short, text: truncateText(text), title: text }
    expect(cellProblems("roles", [cut])).toEqual([
      "roles: SHR-05, shows a long text: take it out of WITHOUT_TEXT",
    ])
  })

  it("reads a list inside a cell, and a tree's innermost items", () => {
    const text = `Gulyásleves${REST}`
    /**
     * What is wrong with a page whose one cell lists one dish.
     *
     * @param shown - the dish's text.
     * @param title - its tooltip.
     */
    const ofDish = (shown: string, title: string) => {
      const page = document.createElement("div")
      page.innerHTML = `<main><table><thead><tr><th>Ételek</th></tr></thead>
        <tbody><tr><td><ul><li></li></ul></td></tr></tbody></table></main>`
      const item = page.querySelector("li")!
      item.textContent = shown
      item.title = title
      return cellProblems("canteen_days", rowTexts(page))
    }
    const problem =
      "canteen_days, „Ételek”: SHR-05, shows more than 40 characters, or cuts them without the whole text in the tooltip"
    expect(ofDish(`Leves: ${truncateText(text)}`, text)).toEqual([])
    expect(ofDish(`Leves: ${text}`, text)).toEqual([problem])
    expect(ofDish(`Leves: ${truncateText(text)}`, "Leves")).toEqual([problem])
    // Other words before a cut text count as its own.
    expect(ofDish(`Köret: ${truncateText(text)}`, text)).toEqual([problem])

    const tree = document.createElement("div")
    tree.innerHTML = `<main><ul role="tree"><li>Iskola<ul><li>Rólunk</li></ul></li></ul></main>`
    expect(rowTexts(tree).map((cell) => cell.text)).toEqual(["Rólunk"])
  })
})
