/**
 * The buttons that choose the site and the window that a body is shown in,
 * for the body editor's preview and for the history panel's versions
 * (editor.md §12.1, §12.3).
 */
import { Monitor, Smartphone } from "lucide-react"

import { ChoiceButtons } from "@/components/ChoiceButtons"
import { useT } from "@/i18n/keys"

import { SITES, VIEWPORTS, type PreviewSite } from "./preview-sites"

/** The props of {@link PreviewChoices}. */
export interface PreviewChoicesProps {
  /** The site that shows the body. */
  readonly site: PreviewSite
  /** Shows the body as the other site does. */
  readonly onSiteChange: (site: PreviewSite) => void
  /** Whether the body is shown as on a phone. */
  readonly phone: boolean
  /** Shows the body as on a phone, or as in a desktop window. */
  readonly onPhoneChange: (phone: boolean) => void
  /**
   * Whether the phone's window is as narrow as its place, and the shown width
   * only the most that it has.
   */
  readonly isPhoneFluid?: boolean
}

/**
 * The two groups of buttons.
 *
 * @param props - see {@link PreviewChoicesProps}.
 * @returns the groups; the pressed button of each is what is shown.
 */
export function PreviewChoices({
  site,
  onSiteChange,
  phone,
  onPhoneChange,
  isPhoneFluid = false,
}: PreviewChoicesProps) {
  const t = useT()
  return (
    <>
      <ChoiceButtons
        label={t("editor.preview.sites")}
        choices={SITES.map((name) => ({
          value: name,
          label: t(`editor.preview.${name}`),
        }))}
        chosen={site}
        onChoose={onSiteChange}
      />
      <ChoiceButtons
        label={t("editor.preview.widths")}
        choices={[
          {
            value: false,
            icon: <Monitor aria-hidden />,
            label: t("editor.preview.desktop", {
              width: VIEWPORTS.desktop.width,
            }),
          },
          {
            value: true,
            icon: <Smartphone aria-hidden />,
            label: t(
              isPhoneFluid
                ? "editor.preview.phone_fluid"
                : "editor.preview.phone",
              { width: VIEWPORTS.phone.width }
            ),
          },
        ]}
        chosen={phone}
        onChoose={onPhoneChange}
      />
    </>
  )
}
