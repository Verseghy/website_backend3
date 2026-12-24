/**
 * Saves the record of a create form once, and keeps what is typed meanwhile
 * from being lost without a word (parity SHR-06).
 *
 * Why it exists: a create form is still on the screen when its record has
 * been stored. The server's answer leads to the next page, but the router
 * renders that page as a React transition, which leaves the old one in place
 * and at work until the new one is ready: a moment on a fast computer, more
 * than a second on a busy one. react-hook-form gives the save buttons back at
 * the answer, so a second press in that gap stored the record a second time,
 * and whatever was typed into the form went away with it.
 *
 * So the form closes when it is saved, and only a refusal opens it again. A
 * form whose record is stored never opens again: a new one takes its place.
 *
 * - {@link CreateOnce}, which `ResourceCreate` puts around each form that it
 *   opens, lets one save through. Every other save finds the form closed,
 *   however it comes (a button, Enter, a submit event), until the server has
 *   refused the first one. A record that was stored without its images
 *   (`SavedWithoutImageError`) is no refusal: the record exists. „Mentés és
 *   új” mounts a new form with a new `CreateOnce`, which is open.
 * - `ResourceCreate` has a new, empty form ready behind the next page. The
 *   editor sees it only when the create page is still there once the way on
 *   has ended: after a step back before the next page was ready, or a link to
 *   the create page. The saved form would stay closed for good there.
 * - {@link ClosableFields}, which `ResourceForm` puts around the inputs, takes
 *   no input while the form is closed.
 * - {@link useIsFormClosed} tells the `SaveToolbar`, which keeps its save
 *   buttons closed and their sign of work turning. „Mégse” and the rest of
 *   the page work on: an upload can take a while.
 *
 * The fields close at the press, not only at the answer, because a create form
 * never keeps what is typed during its save: every save button leads to
 * another page or to an empty form (awaiting the maintainer). An edit form
 * that stays on its page keeps it, so an edit form is never closed.
 *
 * The fields stay as they are and only stop listening. Disabled or `inert`
 * inputs would throw the keyboard focus to the page's body, also for a save
 * that is refused a moment later, and `inert` hides them from a screen reader;
 * taking the form away would do both and show an empty page. This way nothing
 * on the screen changes but the buttons, which every save closes anyway, and
 * the cursor stays where it was. Text can still be selected and copied.
 * `aria-busy` tells a screen reader that the fields are at work, and the
 * save's notice tells it the outcome.
 *
 * It closes ordinary inputs. The body editor acts on the keys and the clipboard
 * by itself and would take more; no create form has one, because a body is
 * written once its record is saved (`RecordBody.tsx`, editor.md §4.5).
 */
import {
  SaveContextProvider,
  useSaveContext,
  type OnError,
  type OnSuccess,
  type SaveContextValue,
} from "ra-core"
import {
  createContext,
  use,
  useLayoutEffect,
  useRef,
  useState,
  type ReactNode,
  type SyntheticEvent,
} from "react"

import { SavedWithoutImageError } from "@/data-provider/write-handlers"

import { pickCallbacks } from "./save-callbacks"

/** Whether the surrounding form is closed; an edit form never is. */
const FormClosedContext = createContext(false)

/** Props of {@link CreateOnce}. */
export interface CreateOnceProps {
  /**
   * Called right after a button's own `onSuccess`, and after `onRejected` for
   * a record that was stored without its images. The other saves have the
   * page's `onSuccess`, and the page follows that one itself.
   */
  readonly onStored: () => void
  /** What a refused save does when its button says nothing: the page's own. */
  readonly onRejected: OnError
  /** The page's form. */
  readonly children: ReactNode
}

/**
 * Lets one save of the form inside through, and closes the form until the
 * server refuses it. It replaces the page's save context.
 *
 * @param props - see {@link CreateOnceProps}.
 * @returns the children inside the replaced save context.
 */
export function CreateOnce({
  onStored,
  onRejected,
  children,
}: CreateOnceProps) {
  const saveContext = useSaveContext()
  // Twice: the ref is what a save asks, which may come before React has
  // rendered the state that closes the form.
  const isSaved = useRef(false)
  const [isClosed, setIsClosed] = useState(false)
  const close = (closed: boolean) => {
    isSaved.current = closed
    setIsClosed(closed)
  }

  const save: SaveContextValue["save"] = async (data, callbacks) => {
    if (isSaved.current) {
      return undefined
    }
    close(true)
    const {
      onSuccess,
      onError = onRejected,
      ...others
    } = pickCallbacks(callbacks)
    try {
      return await saveContext.save?.(data, {
        ...others,
        // Only a button's own: ra-core calls the page's also once the editor
        // has left the page, for its notice, but none that is passed here.
        onSuccess:
          onSuccess &&
          ((...args: Parameters<OnSuccess>) => {
            onSuccess(...args)
            onStored()
          }),
        // Always passed: ra-core's save resolves for most refusals, and calls
        // a call-time `onError` in the place of the page's for each of them.
        onError: (...args: Parameters<OnError>) => {
          const isStored = args[0] instanceof SavedWithoutImageError
          if (!isStored) {
            close(false)
          }
          onError(...args)
          if (isStored) {
            onStored()
          }
        },
      })
    } catch (error) {
      // Nothing was sent: the page's or the button's `transform` failed.
      close(false)
      throw error
    }
  }

  return (
    <FormClosedContext value={isClosed}>
      <SaveContextProvider value={{ ...saveContext, save }}>
        {children}
      </SaveContextProvider>
    </FormClosedContext>
  )
}

/**
 * Whether the surrounding form takes no input and no save any more.
 *
 * @returns `true` from a create form's save until the next page, unless the
 *   server refuses it; always `false` on an edit form.
 */
export function useIsFormClosed(): boolean {
  return use(FormClosedContext)
}

/**
 * Keeps an event from the inputs, and the browser from acting on it.
 *
 * @param event - the event, on its way to the input.
 */
function refuse(event: Event | SyntheticEvent): void {
  event.preventDefault()
  event.stopPropagation()
}

/**
 * Keeps an event from the inputs. The browser still acts on it: Tab moves on,
 * Ctrl+C copies, and the arrow keys scroll.
 *
 * @param event - the event, on its way to the input.
 */
function hide(event: SyntheticEvent): void {
  event.stopPropagation()
}

/**
 * What changes an input, caught before the input hears of it: React's own
 * events, which also reach here from a popup that an input has open elsewhere
 * in the page. React puts the value of an input back whose `change` nobody
 * heard: that is what becomes of a letter that an input method composes, which
 * no `beforeinput` holds up.
 */
const CLOSED = {
  "aria-busy": true,
  onClickCapture: refuse,
  onKeyDownCapture: hide,
  onChangeCapture: hide,
} as const

/**
 * The inputs of a form, which change nothing while the form is closed.
 *
 * @param props.children - the inputs.
 * @returns the inputs, in an element that takes no part in the layout.
 */
export function ClosableFields({ children }: { readonly children: ReactNode }) {
  const isClosed = useIsFormClosed()
  const fields = useRef<HTMLDivElement>(null)

  // The browser's own `beforeinput`: React's event of that name does not tell
  // of a deletion or an undo. It keeps the cursor of a text input where it is,
  // which a value that React puts back moves to the end. A layout effect, so
  // that no key comes between.
  useLayoutEffect(() => {
    const element = fields.current
    if (!isClosed || element === null) {
      return
    }
    element.addEventListener("beforeinput", refuse, true)
    return () => {
      element.removeEventListener("beforeinput", refuse, true)
    }
  }, [isClosed])

  return (
    <div ref={fields} className="contents" {...(isClosed ? CLOSED : {})}>
      {children}
    </div>
  )
}
