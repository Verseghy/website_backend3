/**
 * Gives this thread the DOM that the editor needs: jsdom's window, with its
 * members as globals, as Vitest's `jsdom` environment gives them to the unit
 * tests. Imported for its effect, and before any module of the editor:
 * prosemirror-view looks at `navigator` and `document` as it loads.
 *
 * The page's console drops what it gets, because a message can quote a body.
 * jsdom loads no picture, frame or script of a page unless it is told to, so
 * the check asks no server for anything that a body names.
 */
import { JSDOM, VirtualConsole } from "jsdom"

/** The page; its address is that of Vitest's environment. */
const { window } = new JSDOM("<!DOCTYPE html>", {
  url: "http://localhost:3000",
  pretendToBeVisual: true,
  virtualConsole: new VirtualConsole(),
})

/**
 * The globals that Node.js has too and that must be the page's: an event of
 * Node.js is none for the page's elements, and Node.js's `navigator` names no
 * browser.
 */
const REPLACED: ReadonlySet<string> = new Set([
  "CustomEvent",
  "DOMException",
  "Event",
  "EventTarget",
  "navigator",
])

for (const name of Object.getOwnPropertyNames(window)) {
  if (name in globalThis && !REPLACED.has(name)) {
    continue
  }
  const member: unknown = Reflect.get(window, name)
  // A function such as `getComputedStyle` needs its window; a class such as
  // `Element` must stay itself, for `instanceof`.
  const value: unknown =
    typeof member === "function" && !/^[A-Z]/.test(name)
      ? member.bind(window)
      : member
  Object.defineProperty(globalThis, name, {
    value,
    configurable: true,
    writable: true,
  })
}
