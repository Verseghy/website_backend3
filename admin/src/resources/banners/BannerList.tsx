/**
 * The „Partnerbannerek” list (parity NEW-02; SHR-02 to SHR-05, SHR-12): the
 * partner banners in the order of the home page, each with its image, its
 * alternative text, its link, its height and whether the home page shows it.
 *
 * A `ResourceList` (25 rows to a page, 10, 25, 50 or 100 on offer, no "all")
 * over `GET /api/admin/banners`. The banners open in their own order, by
 * place, the first first, the server's default (`domain::banners::LIST`), in
 * which each row has „Fel” and „Le” for an account that may edit it
 * (`ListOrderButtons`, ADR 0082); a click on another column's header sorts
 * by it, where the buttons give way to the place alone. The server breaks
 * every tie by id (SHR-03). The search box searches the alternative texts,
 * the links and the images' paths, whatever the case and accents (`q`,
 * ADR 0020 §3). A text longer than 40 characters is cut (SHR-05).
 *
 * A click on a row opens the banner's edit page; so does the row's
 * „Szerkesztés” link. „Törlés” moves the row's banner to the trash, or the
 * selected banners at once (ADR 0056), and the banners after it move up;
 * the „Lomtár” filter lists the trash (`trashed=true`, ADR 0011 §8), where a
 * row shows no place, since the one that it had may be a live banner's by
 * now, and has „Visszaállítás”, which puts the banner last, and, for an
 * admin, „Végleges törlés” (`src/resources/trash/`).
 */
import type { SortPayload } from "ra-core"

import { CanAccessEditButton } from "@/auth/access-buttons"
import type { BannerResponse } from "@/bindings/BannerResponse"
import { DataTable, SearchInput } from "@/components/admin"
import { SEARCH_PARAM, TRASH_PARAM } from "@/data-provider/list-contract"
import { useT } from "@/i18n/keys"
import {
  ListOrderButtons,
  type ListOrderLabels,
} from "@/resources/ListOrderButtons"
import { ResourceList } from "@/resources/ResourceList"
import { TrashDataTable } from "@/resources/trash/TrashDataTable"
import { TrashFilter } from "@/resources/trash/TrashFilter"
import { TruncatedTextField } from "@/resources/TruncatedTextField"

/**
 * The banners' default order: by place, the first first, as the server
 * orders them when a request names no sort (`domain::banners::LIST`).
 */
export const BANNER_LIST_SORT: SortPayload = { field: "position", order: "ASC" }

/** The banners' filters, always in view. */
const BANNER_LIST_FILTERS = [
  <SearchInput key={SEARCH_PARAM} source={SEARCH_PARAM} alwaysOn />,
  <TrashFilter key={TRASH_PARAM} source={TRASH_PARAM} alwaysOn />,
]

/** The texts of „Fel” and „Le”. */
const ORDER_LABELS: ListOrderLabels = {
  up: "resources.banners.order.up",
  upHelp: "resources.banners.order.up_help",
  down: "resources.banners.order.down",
  downHelp: "resources.banners.order.down_help",
  place: "resources.banners.order.place",
}

/**
 * A banner's image, small.
 *
 * @param props.banner - the row's banner.
 * @returns the thumbnail, with the banner's alternative text, or a word for
 *   a stored path that names no file of the library.
 */
function Thumbnail({ banner }: { readonly banner: BannerResponse }) {
  const t = useT()
  if (banner.image_src === null) {
    return <>{t("resources.banners.no_image")}</>
  }
  return (
    <img
      src={banner.image_src}
      alt={banner.alt}
      loading="lazy"
      className="max-h-12 max-w-32 rounded-sm border object-contain"
    />
  )
}

/**
 * A banner's height, in pixels, or the word for the image's own.
 *
 * @param props.banner - the row's banner.
 * @returns the cell's content.
 */
function Height({ banner }: { readonly banner: BannerResponse }) {
  const t = useT()
  return (
    <>
      {banner.height === null
        ? t("resources.banners.natural_height")
        : t("resources.banners.pixels", { height: banner.height })}
    </>
  )
}

/**
 * Whether the home page shows a banner, in words.
 *
 * @param props.banner - the row's banner.
 * @returns the cell's content.
 */
function Visible({ banner }: { readonly banner: BannerResponse }) {
  const t = useT()
  return <>{t(banner.visible ? "ra.boolean.true" : "ra.boolean.false")}</>
}

/**
 * The list screen of the `banners` resource.
 *
 * @returns the list page.
 */
export function BannerList() {
  return (
    <ResourceList<BannerResponse>
      sort={BANNER_LIST_SORT}
      filters={BANNER_LIST_FILTERS}
    >
      <TrashDataTable<BannerResponse> rowButtons={<CanAccessEditButton />}>
        <DataTable.Col<BannerResponse> source="position">
          <ListOrderButtons
            source="position"
            nameSource="alt"
            labels={ORDER_LABELS}
          />
        </DataTable.Col>
        <DataTable.Col<BannerResponse>
          source="image"
          disableSort
          render={(banner) => <Thumbnail banner={banner} />}
        />
        <DataTable.Col<BannerResponse>
          source="alt"
          field={TruncatedTextField}
        />
        <DataTable.Col<BannerResponse>
          source="link"
          field={TruncatedTextField}
        />
        <DataTable.Col<BannerResponse>
          source="height"
          render={(banner) => <Height banner={banner} />}
        />
        <DataTable.Col<BannerResponse>
          source="visible"
          render={(banner) => <Visible banner={banner} />}
        />
      </TrashDataTable>
    </ResourceList>
  )
}
