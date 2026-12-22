/**
 * The tabs of a resource form (parity SHR-06, "tabs on posts"): one form and
 * one save toolbar over several panels of inputs. A screen puts it into its
 * `ResourceForm`.
 *
 * Why it exists: the kit has no tabbed form, and ra-core has only the parts
 * (the form groups).
 *
 * - Every panel stays mounted, so a save sends and checks the inputs of the
 *   closed ones too, and what was typed there stays.
 * - A tab with a refused input shows a mark that a screen reader names. A
 *   refused save opens the first such tab, unless the open one has a refused
 *   input itself, and moves the focus to the input: react-hook-form cannot
 *   focus an input of a closed panel, and the editor would see a save that
 *   does nothing.
 * - The tabs are buttons that do not submit the form; the arrow keys move
 *   between them (Base UI's `Tabs`).
 * - While a tab marked `wide` is open, the tabs carry `data-wide-tab`, which
 *   `ResourceForm` widens the form for: the body editor's surface needs more
 *   than a column of inputs (editor.md §4.5, "Surface width").
 */
import { Tabs } from "@base-ui/react/tabs"
import { CircleAlertIcon } from "lucide-react"
import { FormGroupContextProvider, useFormGroups } from "ra-core"
import { useEffect, useState, type ReactNode } from "react"
import { get, useFormContext, useFormState } from "react-hook-form"

import { useT, type MessageKey } from "@/i18n/keys"

/** One tab of a {@link FormTabs}. */
export interface FormTab {
  /** The tab's name, unique in the form; also its ra-core form group. */
  readonly name: string
  /** The `hu.ts` key of the tab's label. */
  readonly label: MessageKey
  /** The inputs of the panel. */
  readonly content: ReactNode
  /** Whether the form is wider while this tab is open; off by default. */
  readonly wide?: boolean
}

/** Props of {@link FormTabs}. */
export interface FormTabsProps {
  /** The `hu.ts` key of what a screen reader calls the row of tabs. */
  readonly label: MessageKey
  /** The tabs, at least one; the first is open at the start. */
  readonly tabs: readonly [FormTab, ...FormTab[]]
}

/**
 * Finds the refused inputs of the tabs.
 *
 * @returns a function that gives the first refused input of a tab, by the
 *   tab's name, or `undefined`.
 */
function useRefusedInput(): (tab: string) => string | undefined {
  // Not ra-core's `useFormGroup`: it also reads `validatingFields`, which
  // the kit's inputs must not (`src/components/admin/form.tsx` says why).
  const { errors } = useFormState()
  const groups = useFormGroups()
  return (tab) =>
    groups
      ?.getGroupFields(tab)
      .find((source) => get(errors, source) !== undefined)
}

/**
 * Renders the tabs of the surrounding form.
 *
 * @param props - see {@link FormTabsProps}.
 * @returns the row of tabs and the panels, the open one visible.
 */
export function FormTabs({ label, tabs }: FormTabsProps) {
  const t = useT()
  const refusedInput = useRefusedInput()
  const { submitCount } = useFormState()
  const { setFocus } = useFormContext()
  const [open, setOpen] = useState(tabs[0].name)

  // Once for every save that came back, while the form still renders with
  // its errors. A new object each time, so that a second refusal of the same
  // input moves the focus again.
  const [seenSubmits, setSeenSubmits] = useState(submitCount)
  const [opened, setOpened] = useState<{ readonly input: string }>()
  if (submitCount !== seenSubmits) {
    setSeenSubmits(submitCount)
    const refused = tabs.find(({ name }) => refusedInput(name) !== undefined)
    if (refused !== undefined && refusedInput(open) === undefined) {
      setOpen(refused.name)
      setOpened({ input: refusedInput(refused.name) ?? "" })
    }
  }
  useEffect(() => {
    if (opened !== undefined) {
      setFocus(opened.input)
    }
  }, [opened, setFocus])

  return (
    <Tabs.Root
      value={open}
      onValueChange={(name: string) => {
        setOpen(name)
      }}
      className="flex flex-col gap-4"
      data-wide-tab={
        tabs.some(({ name, wide }) => name === open && wide === true)
          ? ""
          : undefined
      }
    >
      <Tabs.List
        aria-label={t(label)}
        className="flex flex-wrap gap-1 border-b"
      >
        {tabs.map((tab) => (
          <Tabs.Tab
            key={tab.name}
            value={tab.name}
            className="-mb-px flex items-center gap-1 border-b-2 border-transparent px-3 py-2 text-sm font-medium text-muted-foreground outline-none hover:text-foreground focus-visible:ring-3 focus-visible:ring-ring/50 data-active:border-primary data-active:text-foreground"
          >
            {t(tab.label)}
            {refusedInput(tab.name) === undefined ? null : (
              <>
                {/* Keeps the two parts of the tab's name apart. */}{" "}
                <CircleAlertIcon
                  role="img"
                  aria-label={t("app.form.tab_has_error")}
                  className="size-4 text-destructive"
                />
              </>
            )}
          </Tabs.Tab>
        ))}
      </Tabs.List>
      {tabs.map(({ name, content }) => (
        // No display class here: it would beat the `hidden` of a closed panel.
        <Tabs.Panel
          key={name}
          value={name}
          keepMounted
          className="outline-none"
        >
          <FormGroupContextProvider name={name}>
            <div className="flex flex-col gap-4">{content}</div>
          </FormGroupContextProvider>
        </Tabs.Panel>
      ))}
    </Tabs.Root>
  )
}
