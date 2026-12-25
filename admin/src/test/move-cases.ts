/**
 * The reader of the shared move cases, `tests/fixtures/menu_move_cases.json`
 * (ADR 0018 §3.4), which the server's plans of a move run too
 * (`tests/domain/menu_move_cases.rs`). The tests of the tree's rules
 * (`src/components/tree/tree-moves.test.ts`) and of its drops
 * (`src/components/tree/tree-drop.test.ts`) both run every case, so the
 * reader is one for both. It holds each case to the file's own description
 * and fails the test that reads a case of another shape, instead of running
 * half of it. The file is read when a test runs, never imported: the image
 * build type-checks `admin/` without the repository's `tests/`.
 */
import { readFileSync } from "node:fs"
import { resolve } from "node:path"

import { expect } from "vitest"

import type { TreeMoveRefusal } from "@/components/tree/tree-moves"

/** One case of the shared table, as the file holds it. */
export interface MoveCase {
  readonly name: string
  readonly siblings: readonly {
    readonly id: number
    readonly position: number
  }[]
  readonly move: { readonly id: number; readonly index: number }
  readonly order: readonly number[] | null
  readonly changed: readonly number[] | null
}

/** The members every case has, and no other. */
const CASE_MEMBERS = ["changed", "move", "name", "order", "siblings"]

/**
 * Tells whether a value is a list of whole numbers.
 *
 * @param value - a member of a case.
 * @returns whether it is an array of safe integers.
 */
function isIntegers(value: unknown): value is number[] {
  return (
    Array.isArray(value) &&
    value.every((each) => Number.isSafeInteger(each as number))
  )
}

/**
 * Reads one case of the file, failing the test with the case's position
 * when it is not what the file's description says.
 *
 * @param value - the parsed case.
 * @param index - its position in the file, for the message.
 * @returns the case.
 */
function readCase(value: unknown, index: number): MoveCase {
  const where = `case ${index} of tests/fixtures/menu_move_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(CASE_MEMBERS)
  const { name, siblings, move, order, changed } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  const label = `${where} (${String(name)})`
  expect(Array.isArray(siblings), `${label}: siblings`).toBe(true)
  for (const sibling of siblings as unknown[]) {
    expect(Object.keys(sibling as object).sort(), label).toEqual([
      "id",
      "position",
    ])
    const { id, position } = sibling as Record<string, unknown>
    expect(
      Number.isSafeInteger(id) && Number.isSafeInteger(position),
      label
    ).toBe(true)
  }
  expect(Object.keys(move as object).sort(), `${label}: move`).toEqual([
    "id",
    "index",
  ])
  const { id, index: moveIndex } = move as Record<string, unknown>
  expect(
    Number.isSafeInteger(id) && Number.isSafeInteger(moveIndex),
    label
  ).toBe(true)
  expect(
    (order === null && changed === null) ||
      (isIntegers(order) && isIntegers(changed)),
    `${label}: order and changed are both null or both lists`
  ).toBe(true)
  return {
    name: name as string,
    siblings: siblings as MoveCase["siblings"],
    move: move as MoveCase["move"],
    order: order as MoveCase["order"],
    changed: changed as MoveCase["changed"],
  }
}

/**
 * Every move among siblings of the file, read and checked.
 *
 * @returns the cases, in the file's order.
 */
export function readMoveCases(): MoveCase[] {
  const text = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../tests/fixtures/menu_move_cases.json"
    ),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Object.keys(file).sort()).toEqual([
    "cases",
    "description",
    "parent_cases",
  ])
  expect(typeof file.description).toBe("string")
  expect(Array.isArray(file.cases)).toBe(true)
  return (file.cases as unknown[]).map(readCase)
}

/** One move in a tree of the shared table, as the file holds it. */
export interface TreeMoveCase {
  readonly name: string
  readonly nodes: readonly {
    readonly id: number
    readonly parent_id: number | null
    readonly position: number
  }[]
  readonly move: {
    readonly id: number
    readonly parentId: number | null
    readonly index: number
  }
  readonly max_depth: number | null
  readonly refusal: TreeMoveRefusal | null
  readonly order: readonly number[] | null
  readonly left: readonly number[] | null
  readonly changed: readonly number[] | null
}

/** The members every tree case has, and no other. */
const TREE_CASE_MEMBERS = [
  "changed",
  "left",
  "max_depth",
  "move",
  "name",
  "nodes",
  "order",
  "refusal",
]

/** The refusals that a tree case may name. */
const REFUSALS = ["not_found", "unknown_parent", "cycle", "max_depth"]

/**
 * Tells whether a value is a whole number or `null`.
 *
 * @param value - a member of a case.
 * @returns whether it is a safe integer or `null`.
 */
function isIntegerOrNull(value: unknown): boolean {
  return value === null || Number.isSafeInteger(value)
}

/**
 * Reads one tree case of the file, failing the test with the case's
 * position when it is not what the file's description says.
 *
 * @param value - the parsed case.
 * @param index - its position in `parent_cases`, for the message.
 * @returns the case.
 */
function readTreeMoveCase(value: unknown, index: number): TreeMoveCase {
  const where = `parent case ${index} of tests/fixtures/menu_move_cases.json`
  expect(typeof value === "object" && value !== null, where).toBe(true)
  const member = value as Record<string, unknown>
  expect(Object.keys(member).sort(), where).toEqual(TREE_CASE_MEMBERS)
  const { name, nodes, move, refusal, order, left, changed } = member
  expect(typeof name === "string" && name.trim() !== "", where).toBe(true)
  const label = `${where} (${String(name)})`
  expect(Array.isArray(nodes), `${label}: nodes`).toBe(true)
  for (const node of nodes as unknown[]) {
    expect(Object.keys(node as object).sort(), label).toEqual([
      "id",
      "parent_id",
      "position",
    ])
    const { id, parent_id, position } = node as Record<string, unknown>
    expect(
      Number.isSafeInteger(id) &&
        isIntegerOrNull(parent_id) &&
        Number.isSafeInteger(position),
      label
    ).toBe(true)
  }
  expect(Object.keys(move as object).sort(), `${label}: move`).toEqual([
    "id",
    "index",
    "parentId",
  ])
  const { id, parentId, index: moveIndex } = move as Record<string, unknown>
  expect(
    Number.isSafeInteger(id) &&
      isIntegerOrNull(parentId) &&
      Number.isSafeInteger(moveIndex),
    label
  ).toBe(true)
  expect(isIntegerOrNull(member.max_depth), `${label}: max_depth`).toBe(true)
  expect(
    refusal === null || REFUSALS.includes(refusal as string),
    `${label}: refusal`
  ).toBe(true)
  expect(
    refusal === null
      ? isIntegers(order) && isIntegers(left) && isIntegers(changed)
      : order === null && left === null && changed === null,
    `${label}: order, left and changed are lists, or null for a refusal`
  ).toBe(true)
  return value as TreeMoveCase
}

/**
 * Every move in a tree of the file, read and checked.
 *
 * @returns the cases, in the file's order.
 */
export function readTreeMoveCases(): TreeMoveCase[] {
  const text = readFileSync(
    resolve(
      import.meta.dirname,
      "../../../tests/fixtures/menu_move_cases.json"
    ),
    "utf8"
  )
  const file = JSON.parse(text) as Record<string, unknown>
  expect(Array.isArray(file.parent_cases)).toBe(true)
  return (file.parent_cases as unknown[]).map(readTreeMoveCase)
}
