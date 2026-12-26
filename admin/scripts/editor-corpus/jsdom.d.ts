/**
 * The parts of jsdom that `dom.ts` uses. jsdom brings no types of its own, and
 * the admin has no `@types/jsdom`: Vitest starts jsdom for the unit tests.
 */
declare module "jsdom" {
  /** Where a page's console messages and jsdom's own errors go. */
  export class VirtualConsole {}

  /** One page with its window. */
  export class JSDOM {
    constructor(
      html: string,
      options: {
        /** The page's address. */
        readonly url: string
        /** Gives the window `requestAnimationFrame`. */
        readonly pretendToBeVisual: boolean
        /** Its console; one that nobody listens to drops every message. */
        readonly virtualConsole: VirtualConsole
      }
    )
    /** The page's window. */
    readonly window: Window & typeof globalThis
  }
}
