/**
 * The data provider's methods of the dish picker, the type-ahead of a canteen
 * day's dish slots (parity CAN-03, DSH-03; ADR 0018 §4.3): their names and
 * types. ra-core has no method for either, so they are backend3's own; they
 * are apart from their handlers (`src/resources/dishes/dish-handlers.ts`)
 * because `./data-provider.ts`, which a handler's module needs, lists them.
 *
 * - `getDishPicker` reads what the picker offers for a term in a slot of a
 *   course, `GET /api/admin/dishes/picker`: at most 20 live dishes, grouped
 *   by course with the slot's first, each with its usage count and, where
 *   its name is repeated in its course, the last day it was used.
 * - `createDishInPicker` is the picker's inline create, „Új étel: <név>”,
 *   `POST /api/admin/dishes/picker`: it creates the dish in the slot's
 *   course, or rejects with `409 dish.name_taken` when a live dish of the
 *   course has the name without regard to case and accents; the rejection's
 *   `body` holds that dish's `id` and `name` in its `params`, which the
 *   picker offers instead (`takenDish` of the handlers' module reads
 *   them).
 *
 * Both need `edit canteens`, as every route of the dishes and the canteen
 * days does (ADR 0007 §4).
 */
import type { DishCourse } from "@/bindings/DishCourse"
import type { DishPickerResponse } from "@/bindings/DishPickerResponse"
import type { DishResponse } from "@/bindings/DishResponse"

/** The names of the methods. */
export const DISH_PICKER_METHODS = [
  "getDishPicker",
  "createDishInPicker",
] as const

/** What {@link DishPickerMethods.getDishPicker} takes. */
export interface DishPickerParams {
  /**
   * The search term as typed; the server trims it, and an empty one filters
   * nothing. At most 200 characters.
   */
  readonly term: string
  /** The course of the slot that the picker fills. */
  readonly course: DishCourse
  /** Ends the request, and its wait for the sign-in. */
  readonly signal?: AbortSignal
}

/** What {@link DishPickerMethods.createDishInPicker} takes. */
export interface DishInPickerParams {
  /** The new dish's name as typed; the server trims and checks it. */
  readonly name: string
  /** The course of the slot, which the new dish gets. */
  readonly course: DishCourse
}

/** The methods; they reject as every call of the provider does. */
export interface DishPickerMethods {
  /**
   * What the dish picker offers for a term in a slot of a course. Writes
   * nothing.
   */
  getDishPicker: (
    resource: string,
    params: DishPickerParams
  ) => Promise<{ data: DishPickerResponse }>
  /**
   * Creates a dish from the picker, with its revision and its activity
   * entry, unless a live dish of the course has its name after case and
   * accent folding: then it rejects with `409 dish.name_taken` and writes
   * nothing.
   */
  createDishInPicker: (
    resource: string,
    params: DishInPickerParams
  ) => Promise<{ data: DishResponse }>
}
