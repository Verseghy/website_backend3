/**
 * The dashboard's card of the uploaded files (ADR 0019 §6; parity NEW-12): how
 * much they take together, and in each folder of the uploads volume, as a table
 * of bars (`./BarTable.tsx`).
 *
 * The server measures the volume once a day, so the card says when that was,
 * and what a failed or a missing measurement means for the figures under it. It
 * names a folder that the admin itself writes in Hungarian, and any other by
 * its own name; it never shows a path.
 */
import type { MediaMeasurementResponse } from "@/bindings/MediaMeasurementResponse"
import type { MediaPlaceResponse } from "@/bindings/MediaPlaceResponse"
import type { MediaStorageResponse } from "@/bindings/MediaStorageResponse"
import {
  Card,
  CardContent,
  CardDescription,
  CardHeader,
  CardTitle,
} from "@/components/ui/card"
import { formatInstant } from "@/i18n/dates"
import { useT, type MessageKey } from "@/i18n/keys"
import { formatCount, formatSize } from "@/resources/media/media-format"

import { BarTable } from "./BarTable"

/** The names of the folders that the admin writes, by those on the volume. */
const FOLDER_NAMES: ReadonlyMap<string, MessageKey> = new Map([
  ["uploads", "dashboard.media.folders.uploads"],
  ["posts_images", "dashboard.media.folders.posts_images"],
  ["colleagues_images", "dashboard.media.folders.colleagues_images"],
  ["authors_images", "dashboard.media.folders.authors_images"],
])

/**
 * The name of a place, as the reader sees it.
 *
 * @param t - the translate function of `useT`.
 * @param place - the place.
 * @returns the Hungarian name; the folder's own for one that the admin does not
 *   know.
 */
function placeName(
  t: ReturnType<typeof useT>,
  { kind, name }: MediaPlaceResponse
): string {
  switch (kind) {
    case "root":
      return t("dashboard.media.root")
    case "trash":
      return t("media.trash.title")
    case "folder": {
      const key = FOLDER_NAMES.get(name)
      return key === undefined ? name : t(key)
    }
  }
}

/**
 * The figures of a measurement.
 *
 * @param props.measurement - the measurement.
 * @returns the table of the places.
 */
function Places({
  measurement,
}: {
  readonly measurement: MediaMeasurementResponse
}) {
  const t = useT()
  const { places, other_folders: others } = measurement
  return (
    <BarTable
      title={t("dashboard.media.by_folder")}
      rowHeader={t("dashboard.media.folder")}
      valueHeader={t("dashboard.media.size")}
      detailHeader={t("dashboard.media.files")}
      rows={places.map((place) => ({
        key: `${place.kind}/${place.name}`,
        name: placeName(t, place),
        value: place.bytes,
        text: formatSize(place.bytes),
        detail: t("dashboard.media.file_count", {
          files: formatCount(place.files),
        }),
      }))}
      // The server measures nothing only when it fails.
      empty={t("dashboard.media.not_measured")}
      note={
        others === 0
          ? undefined
          : t("dashboard.media.other_folders", { smart_count: others })
      }
    />
  )
}

/** Props of {@link MediaStorage}. */
export interface MediaStorageProps {
  /** The section, as the server answered it. */
  readonly storage: MediaStorageResponse
}

/**
 * The card of the uploaded files.
 *
 * @param props - see {@link MediaStorageProps}.
 * @returns the card with the last figures and the time of their measurement,
 *   and with a line when a later one failed; without figures a sentence in
 *   their place, which tells „not yet” from „failed”.
 */
export function MediaStorage({ storage }: MediaStorageProps) {
  const t = useT()
  const { measurement, failed_at: failedAt } = storage
  const failure = failedAt === null ? null : { date: formatInstant(failedAt) }
  return (
    <Card data-testid="media-storage">
      <CardHeader>
        <CardTitle>
          <h2>{t("dashboard.media.title")}</h2>
        </CardTitle>
        {measurement === null ? (
          <CardDescription>
            {failure === null
              ? t("dashboard.media.not_measured")
              : t("dashboard.media.failed_without_figures", failure)}
          </CardDescription>
        ) : (
          <CardDescription>
            <p>
              {t("dashboard.media.total", {
                size: formatSize(measurement.total_bytes),
                files: formatCount(measurement.total_files),
              })}
            </p>
            <p>
              {t("dashboard.media.measured", {
                date: formatInstant(measurement.measured_at),
              })}
            </p>
            {failure === null ? null : (
              <p className="font-medium text-foreground">
                {t("dashboard.media.failed", failure)}
              </p>
            )}
          </CardDescription>
        )}
      </CardHeader>
      {measurement === null ? null : (
        <CardContent>
          <Places measurement={measurement} />
        </CardContent>
      )}
    </Card>
  )
}
