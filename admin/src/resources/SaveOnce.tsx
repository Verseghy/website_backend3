/**
 * Saves a form that leads away once, and keeps what is typed meanwhile from
 * being lost without a word (parity SHR-06).
 *
 * Why it exists: a form is still on the screen when its record has been
 * stored. The server's answer leads to the next page, but the router renders
 * that page as a React transition, which leaves the old one in place and at
 * work until the new one is ready: a moment on a fast computer, more than a
 * second on a busy one. react-hook-form gives the save buttons back at the
 * answer, so a second press in that gap stored the record a second time, and
 * whatever was typed into the form went away with it.
 *
 * So the form closes at the press of a save that leads away, on an edit page
 * as on a create page, and only a refusal opens it again (research: DECISIONS
 * R89 (D406)). It closes at the press, not only at the answer, because such a
 * form never keeps what is typed during its save, and an image upload can
 * take a while. A form whose record is stored never opens again: a new one
 * takes its place.
 *
 * - {@link SaveOnce}, which `ResourceCreate` and `ResourceEdit` put around
 *   each form that they open, lets one save that leads away through. Every
 *   other save finds the form closed, however it comes (a button, Enter, a
 *   submit event), until the server has refused the first one. A record that
 *   was stored without its images (`SavedWithoutImageError`) is no refusal:
 *   the record exists.
 * - **Whether a save leads away, its button knows**, and says it with the
 *   save's callbacks (`staysOnPage` of `./save-callbacks.ts`): the button is
 *   where the way on is chosen, and „Mentés így is” of the stale-save notice
 *   repeats the callbacks of the button that was pressed last. A save that
 *   says nothing leads away, as Enter in an input does, whose save is the
 *   page's own. „Mentés és szerkesztés” of an edit form and „Mentés” of a
 *   form edited in place stay, and keep what is typed during the save
 *   (`SaveToolbar.tsx`): they pass through here, and close nothing.
 * - The page has a new form ready behind the next page: an empty one on a
 *   create page, and one of the stored record on an edit page. The editor
 *   sees it only when the page is still there once the way on has ended:
 *   after a step back before the next page was ready, or a link to the same
 *   address. The saved form would stay closed for good there.
 * - {@link ClosableFields}, which `ResourceForm` puts around the inputs, takes
 *   no input while the form is closed.
 * - {@link useIsFormClosed} tells the parts that act by themselves: the
 *   `SaveToolbar`, which keeps its save buttons closed and their sign of work
 *   turning; the body editor, whose document then refuses every change
 *   (`src/rich-text/extensions/closed-document.ts`); and the history panel,
 *   which loads no revision into a closed form. „Mégse” and the rest of the
 *   page work on.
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
 * Two inputs may still be at work on a choice that was made before the press:
 * the dish picker, whose new dish the server is storing, and the body editor,
 * which reads the size of an image of the media library before it puts it in.
 * Neither holds the save back, as an image that is being uploaded into the body
 * does (`noPendingUploads` of the body editor). So the save goes out without
 * the choice, which reaches the closed form afterwards: a refused save keeps
 * it, and with a stored one it goes away with the form, without a word
 * (research: DECISIONS R90 (D417)). The new dish itself is stored.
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

/** Whether the surrounding form is closed. */
const FormClosedContext = createContext(false)

/** Props of {@link SaveOnce}. */
export interface SaveOnceProps {
  /**
   * Called right after a button's own `onSuccess` of a save that leads away,
   * and after `onRejected` for a record that was stored without its images.
   * The other saves have the page's `onSuccess`, and the page follows that one
   * itself.
   */
  readonly onStored: () => void
  /** What a refused save does when its button says nothing: the page's own. */
  readonly onRejected: OnError
  /**
   * The page's form, and whatever else must know that it is closed. A scope
   * inside may give the save its own callbacks, but must pass `staysOnPage`
   * on.
   */
  readonly children: ReactNode
}

/**
 * Lets one save of the form inside that leads away through, and closes the
 * form until the server refuses it. It replaces the page's save context.
 *
 * @param props - see {@link SaveOnceProps}.
 * @returns the children inside the replaced save context.
 */
export function SaveOnce({ onStored, onRejected, children }: SaveOnceProps) {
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
    const {
      staysOnPage,
      onSuccess,
      onError = onRejected,
      ...others
    } = pickCallbacks(callbacks)
    if (staysOnPage === true) {
      return saveContext.save?.(data, { ...others, onSuccess, onError })
    }
    close(true)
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
 * @returns `true` from the press of a save that leads away until the next
 *   page, unless the server refuses it; always `false` outside a page of
 *   `ResourceForms.tsx`.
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
 * Refuses what is dragged over the inputs. A browser that finds nobody to
 * take a dragged file opens it in the place of the page, so the drag is
 * answered, with the pointer that says that nothing can be dropped here.
 *
 * @param event - the event, on its way to the input.
 */
function refuseDrag(event: DragEvent): void {
  refuse(event)
  if (event.dataTransfer !== null) {
    event.dataTransfer.dropEffect = "none"
  }
}

/**
 * What changes an input, caught before the input hears of it: React's own
 * events, which also reach here from a popup that an input has open elsewhere
 * in the page. React puts the value of an input back whose `change` nobody
 * heard: that is what becomes of a letter that an input method composes, which
 * no `beforeinput` holds up. A `submit` here is that of a popup with a form of
 * its own, such as the link's of the body editor: the page's form is around
 * these inputs, not inside.
 */
const CLOSED = {
  "aria-busy": true,
  onClickCapture: refuse,
  onKeyDownCapture: hide,
  onChangeCapture: hide,
  onSubmitCapture: refuse,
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

  // The browser's own events, in a layout effect, so that no key comes
  // between.
  useLayoutEffect(() => {
    const element = fields.current
    if (!isClosed || element === null) {
      return
    }
    const listeners = new AbortController()
    const options = { capture: true, signal: listeners.signal }
    // React's event of the name `beforeinput` does not tell of a deletion or
    // an undo. The browser's own keeps the cursor of a text input where it is,
    // which a value that React puts back moves to the end. The other two are
    // for the body editor, which reads the clipboard and a drop by itself, and
    // would say what it did with them.
    for (const type of ["beforeinput", "paste", "drop"] as const) {
      element.addEventListener(type, refuse, options)
    }
    for (const type of ["dragenter", "dragover"] as const) {
      element.addEventListener(type, refuseDrag, options)
    }
    return () => {
      listeners.abort()
    }
  }, [isClosed])

  return (
    <div ref={fields} className="contents" {...(isClosed ? CLOSED : {})}>
      {children}
    </div>
  )
}
