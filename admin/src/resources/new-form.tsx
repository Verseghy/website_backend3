/**
 * A new, empty form in place of the one that a create page has just saved:
 * what „Mentés és új” of the `SaveToolbar` opens when the editor is on a
 * create page already (parity SHR-06).
 *
 * The router keeps the page when it is sent to the address it is at, so the
 * create page itself mounts its form again (`ResourceCreate`). A new form
 * starts as one that the editor opens: everything that it asks the server
 * when it opens it asks again, such as the post form's today, the server's
 * Budapest day (ADR 0018 §1.3), which may have changed since the saved form
 * was opened, at midnight. A reset of the saved form would only bring its
 * own default values back, with the day that they were read on.
 *
 * The create page opens the same new form for an editor who goes back to it
 * before the page that a save led to is there (`CreateOnce.tsx`).
 */
import { createContext, useContext, type ReactNode } from "react"

/** What the create page around a form does to open a new one, if any. */
const NewFormContext = createContext<(() => void) | undefined>(undefined)

/**
 * Lets the forms inside open a new form in place of theirs.
 *
 * @param props.openNewForm - mounts the page's form again, empty.
 * @param props.children - the page's form.
 * @returns the children, with the context.
 */
export function NewFormProvider({
  openNewForm,
  children,
}: {
  readonly openNewForm: () => void
  readonly children: ReactNode
}) {
  return <NewFormContext value={openNewForm}>{children}</NewFormContext>
}

/**
 * What opens a new form in place of the surrounding create form.
 *
 * @returns the create page's function.
 * @throws {Error} outside a create page. There is no other way on: a reset
 *   of the form would keep the day that the saved form was opened with.
 */
export function useOpenNewForm(): () => void {
  const openNewForm = useContext(NewFormContext)
  if (openNewForm === undefined) {
    throw new Error(
      "A create form stands outside ResourceCreate, so „Mentés és új” cannot open a new one: render the form inside ResourceCreate (src/resources/ResourceForms.tsx)."
    )
  }
  return openNewForm
}
