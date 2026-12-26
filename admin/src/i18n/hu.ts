/**
 * The Hungarian message file: the single source of every user-visible string
 * in the admin (ADR 0021 §2).
 *
 * Why one file: the admin is Hungarian only (ADR 0021 §1). English exists only
 * as the fallback for a missing key, which is a defect that the completeness
 * checks catch (`hu.test.ts`, `key-usage.test.ts` and the `local/no-ui-literals`
 * lint rule).
 *
 * Provenance: the `ra.*` strings started from `ra-language-hungarian` 1.4.0
 * (MIT; its licence is `LICENSE.ra-language-hungarian` next to this file, and
 * `THIRD_PARTY.md` lists the copy). Every inherited string was reviewed like a
 * new one and most were rewritten. The 19 keys that pack lacks against
 * `ra-language-english` 5.15.5, and the three keys only shadcn-admin-kit uses,
 * were translated for backend3.
 *
 * Conventions every string here follows:
 * - Register: informal (tegező), the register of the public site's update
 *   prompt that ADR 0004 §5 reuses („Kérlek töltsd újra az oldalt!”).
 * - Typography: „…” quotes (»…« inside them), an en dash for ranges, and a
 *   singular noun after a numeral („3 elem”), so most count messages need one
 *   form. Polyglot treats `hu` with the two-form rule (one, other); a string
 *   uses `||||` only where the one-item sentence differs.
 * - Terminology: ADR 0021 §6. In particular „menü” alone is never used (it
 *   clashes with the canteen's dishes), and „Visszaállítás” is reserved for
 *   restoring from the trash, so "reset" is „alaphelyzetbe állítás”.
 * - Variables: only those ra-core and the kit pass (`%{name}`, `%{smart_count}`
 *   …). A test rejects placeholders that the English string does not have.
 *   An `errors.*` message uses only the names the server sends with its code:
 *   the envelope's `params`, or the `index` and `detail` of a rich-text
 *   finding (`ContentError`); `hu.test.ts` lists them per code.
 *
 * Namespaces (ADR 0021 §2, amended by ADR 0030 and ADR 0048): `ra.*` holds
 * exactly the keys of `ra-language-english` plus the three kit-only keys;
 * `kit.*` holds the other strings of the copied kit and shadcn/ui files, which
 * upstream hard-codes in English (ADR 0021 §3); `app.*` holds backend3's
 * application shell (title, footer, about page, update prompt, data-provider
 * notice) and, under `app.form`, the controls that every resource form shares;
 * `dashboard.*` holds the dashboard; `auth.*` holds the sign-in screens and the
 * sign-out of ADR 0006; `recorder.*` holds the development-only clipboard
 * recorder (editor.md §13.1). ADR 0030 §3 says which namespace a new key
 * belongs to.
 * Vertical slices add `resources.*`, `enums.*`, `errors.*` and their own
 * screens' namespaces in the same PR as the screen. A top-level
 * key that the namespace list of `key-usage.test.ts` (ADR 0030 §2's table)
 * lacks fails that test.
 *
 * `errors.*` has one message per stable error code of the admin API, filled
 * from the envelope's `params` (ADR 0021 §4). It is declared
 * `satisfies Record<ErrorCode, string>` against the ts-rs binding, so a code
 * the server adds without a Hungarian message fails `npm run typecheck`.
 * `enums.role` and `enums.permission` are held to their bindings the same
 * way.
 */
import type { ActivityAction } from "../bindings/ActivityAction.ts"
import type { ColleagueCategory } from "../bindings/ColleagueCategory.ts"
import type { DishCourse } from "../bindings/DishCourse.ts"
import type { ErrorCode } from "../bindings/ErrorCode.ts"
import type { MediaKind } from "../bindings/MediaKind.ts"
import type { MenuItemKind } from "../bindings/MenuItemKind.ts"
import type { NoticePriority } from "../bindings/NoticePriority.ts"
import type { Permission } from "../bindings/Permission.ts"
import type { RemovalRuleName } from "../bindings/RemovalRuleName.ts"
import type { RevisionReason } from "../bindings/RevisionReason.ts"
import type { Role } from "../bindings/Role.ts"
import type { Weekday } from "../bindings/Weekday.ts"

export const hu = {
  ra: {
    action: {
      add_filter: "Szűrő hozzáadása",
      add: "Hozzáadás",
      back: "Vissza",
      bulk_actions: "%{smart_count} elem kijelölve",
      cancel: "Mégse",
      clear_array_input: "Lista ürítése",
      clear_input_value: "Érték törlése",
      // Kit-only key (shadcn-admin-kit search-input); not in ra-language-english.
      clear_search: "Keresés törlése",
      clone: "Másolat készítése",
      confirm: "Megerősítés",
      create: "Új",
      create_item: "„%{item}” létrehozása",
      delete: "Törlés",
      edit: "Szerkesztés",
      export: "Exportálás",
      list: "Lista",
      refresh: "Frissítés",
      remove_filter: "Szűrő eltávolítása",
      remove_all_filters: "Összes szűrő eltávolítása",
      remove: "Eltávolítás",
      reset: "Alaphelyzetbe állítás",
      save: "Mentés",
      search: "Keresés",
      search_columns: "Oszlopok keresése",
      select_all: "Összes kijelölése",
      select_all_button: "Összes kijelölése",
      select_row: "Sor kijelölése",
      show: "Megtekintés",
      sort: "Rendezés",
      undo: "Visszavonás",
      unselect: "Kijelölés megszüntetése",
      expand: "Kibontás",
      close: "Bezárás",
      open_menu: "Navigáció megnyitása",
      close_menu: "Navigáció bezárása",
      update: "Módosítás",
      move_up: "Mozgatás felfelé",
      move_down: "Mozgatás lefelé",
      open: "Megnyitás",
      toggle_theme: "Világos vagy sötét mód",
      select_columns: "Oszlopok",
      update_application: "Alkalmazás újratöltése",
    },
    boolean: {
      true: "Igen",
      false: "Nem",
      // ra-core renders this for an empty boolean; a space keeps the cell blank.
      null: " ",
    },
    page: {
      create: "%{name} létrehozása",
      dashboard: "Irányítópult",
      edit: "%{name} szerkesztése: %{recordRepresentation}",
      error: "Hiba történt",
      list: "%{name}",
      loading: "Betöltés",
      not_found: "Nem található",
      show: "%{name}: %{recordRepresentation}",
      // `name` arrives capitalised („Bejegyzések”), so it opens the sentence.
      empty: "%{name}: még nincs egy sem.",
      invite: "Létrehozol egyet?",
      access_denied: "Hozzáférés megtagadva",
      authentication_error: "Hitelesítési hiba",
    },
    input: {
      file: {
        upload_several:
          "Húzd ide a feltöltendő fájlokat, vagy kattints a kiválasztásukhoz.",
        upload_single:
          "Húzd ide a feltöltendő fájlt, vagy kattints a kiválasztásához.",
      },
      image: {
        upload_several:
          "Húzd ide a feltöltendő képeket, vagy kattints a kiválasztásukhoz.",
        upload_single:
          "Húzd ide a feltöltendő képet, vagy kattints a kiválasztásához.",
      },
      references: {
        all_missing: "A hivatkozott adatok nem találhatók.",
        many_missing: "Legalább egy hivatkozott elem már nem érhető el.",
        single_missing: "A hivatkozott elem már nem érhető el.",
      },
      password: {
        toggle_visible: "Jelszó elrejtése",
        toggle_hidden: "Jelszó megjelenítése",
      },
    },
    message: {
      about: "Névjegy",
      access_denied: "Nincs jogosultságod az oldal megtekintéséhez.",
      are_you_sure: "Biztos vagy benne?",
      authentication_error:
        "A hitelesítési szerver hibát jelzett, ezért a belépési adataidat nem sikerült ellenőrizni.",
      auth_error: "Hiba történt a hitelesítési token ellenőrzésekor.",
      bulk_delete_content:
        "Biztosan törlöd a kijelölt elemet? |||| Biztosan törlöd a kijelölt %{smart_count} elemet?",
      bulk_delete_title: "%{name} törlése |||| %{smart_count} elem törlése",
      bulk_update_content:
        "Biztosan módosítod ezt az elemet: %{recordRepresentation}? |||| Biztosan módosítod a kijelölt %{smart_count} elemet?",
      bulk_update_title:
        "%{name} módosítása: %{recordRepresentation} |||| %{smart_count} elem módosítása",
      clear_array_input: "Biztosan kiüríted a teljes listát?",
      delete_content: "Biztosan törlöd ezt az elemet?",
      delete_title: "%{name} törlése: %{recordRepresentation}",
      details: "Részletek",
      error: "Kliensoldali hiba történt, a kérést nem sikerült teljesíteni.",
      invalid_form: "Az űrlap hibás. Ellenőrizd a jelzett mezőket!",
      loading: "Kis türelmet…",
      no: "Nem",
      not_found: "Rossz címet írtál be, vagy hibás linket követtél.",
      select_all_limit_reached:
        "Túl sok elem van ahhoz, hogy mindet kijelöld. Csak az első %{max} elem lett kijelölve.",
      unsaved_changes:
        "Néhány módosításod nincs elmentve. Biztosan elveted őket?",
      yes: "Igen",
      placeholder_data_warning:
        "Hálózati hiba: az adatok frissítése nem sikerült.",
    },
    navigation: {
      // Kit-only keys (shadcn-admin-kit breadcrumb); not in ra-language-english.
      breadcrumb_drawer_title: "Ugrás",
      breadcrumb_drawer_instructions: "Válaszd ki a megnyitandó oldalt.",
      clear_filters: "Szűrők törlése",
      no_filtered_results: "%{name}: a jelenlegi szűrőkkel nincs találat.",
      no_results: "%{name}: nincs találat.",
      no_more_results: "Nincs %{page}. oldal. Próbáld meg az előző oldalt.",
      page_out_of_boundaries: "Nincs %{page}. oldal.",
      page_out_from_end: "Az utolsó oldalnál tovább nem lehet lapozni.",
      page_out_from_begin: "Az első oldal elé nem lehet lapozni.",
      page_range_info: "%{offsetBegin}–%{offsetEnd} / %{total}",
      partial_page_range_info:
        "%{offsetBegin}–%{offsetEnd} / több mint %{offsetEnd}",
      current_page: "%{page}. oldal",
      page: "%{page}. oldal megnyitása",
      first: "Ugrás az első oldalra",
      last: "Ugrás az utolsó oldalra",
      next: "Ugrás a következő oldalra",
      previous: "Ugrás az előző oldalra",
      page_rows_per_page: "Sorok oldalanként:",
      skip_nav: "Ugrás a tartalomra",
    },
    sort: {
      sort_by: "Rendezés: %{field_lower_first}, %{order}",
      ASC: "növekvő",
      DESC: "csökkenő",
    },
    auth: {
      auth_check_error: "A folytatáshoz jelentkezz be.",
      user_menu: "Profil",
      username: "Felhasználónév",
      password: "Jelszó",
      email: "E-mail-cím",
      sign_in: "Bejelentkezés",
      sign_in_error: "A bejelentkezés nem sikerült. Próbáld újra!",
      logout: "Kijelentkezés",
    },
    notification: {
      updated: "Módosítva |||| %{smart_count} elem módosítva",
      created: "Létrehozva",
      deleted: "Törölve |||| %{smart_count} elem törölve",
      bad_item: "Hibás elem",
      item_doesnt_exist: "Az elem nem létezik",
      http_error: "Hiba a szerverrel való kommunikációban",
      data_provider_error:
        "Adatszolgáltatói hiba. A részleteket lásd a böngésző konzolján.",
      i18n_error: "A kiválasztott nyelv fordításai nem tölthetők be.",
      canceled: "Művelet megszakítva",
      logged_out: "A munkamenet lejárt, jelentkezz be újra.",
      not_authorized: "Nincs jogosultságod ennek az elérésére.",
      application_update_available: "Új verzió érhető el.",
      offline: "Nincs hálózati kapcsolat. Az adatokat nem sikerült lekérni.",
    },
    validation: {
      required: "Kötelező",
      minLength: "Legalább %{min} karakter legyen",
      maxLength: "Legfeljebb %{max} karakter lehet",
      minValue: "Legalább %{min} legyen",
      maxValue: "Legfeljebb %{max} lehet",
      number: "Számnak kell lennie",
      email: "Érvényes e-mail-címnek kell lennie",
      oneOf: "Ezek egyike lehet: %{options}",
      regex:
        "Meghatározott formátumúnak kell lennie (reguláris kifejezés): %{pattern}",
      unique: "Egyedinek kell lennie",
    },
    saved_queries: {
      label: "Mentett lekérdezések",
      query_name: "Lekérdezés neve",
      new_label: "Jelenlegi lekérdezés mentése…",
      new_dialog_title: "Jelenlegi lekérdezés mentése ezen a néven",
      remove_label: "Mentett lekérdezés törlése",
      remove_label_with_name: "„%{name}” lekérdezés törlése",
      remove_dialog_title: "Törlöd a mentett lekérdezést?",
      remove_message:
        "Biztosan törlöd ezt az elemet a mentett lekérdezések közül?",
      help: "Szűrd a listát, és mentsd el a lekérdezést későbbre",
    },
    guesser: {
      empty: {
        title: "Nincs megjeleníthető adat",
        message: "Ellenőrizd az adatszolgáltatót",
      },
    },
    configurable: {
      customize: "Testreszabás",
      configureMode: "Az oldal testreszabása",
      inspector: {
        title: "Elemvizsgáló",
        content: "Vidd az egeret a felület elemei fölé a beállításukhoz",
        reset: "Beállítások alaphelyzetbe állítása",
        hideAll: "Összes elrejtése",
        showAll: "Összes megjelenítése",
      },
      Datagrid: {
        title: "Táblázat",
        unlabeled: "%{column}. névtelen oszlop",
      },
      SimpleForm: {
        title: "Űrlap",
        unlabeled: "%{input}. névtelen mező",
      },
      SimpleList: {
        title: "Lista",
        primaryText: "Elsődleges szöveg",
        secondaryText: "Másodlagos szöveg",
        tertiaryText: "Harmadlagos szöveg",
      },
    },
  },
  app: {
    // Orthography: a personal name and a common noun are hyphenated.
    title: "Verseghy-admin",
    // ADR 0004 §5: the public site's wording, reused verbatim.
    update: {
      available: "Frissítés elérhető. Kérlek töltsd újra az oldalt!",
      reload: "Újratöltés",
    },
    footer: {
      about: "Névjegy",
      source_code: "Forráskód",
      source_code_title:
        "A futó verzió forráskódja a GitHubon (AGPL-3.0 licenc)",
    },
    about: {
      intro: "A Verseghy Ferenc Gimnázium honlapjának szerkesztőfelülete.",
      licence:
        "Az admin szabad szoftver: a GNU Affero General Public License 3.0 (AGPL-3.0-only) feltételei szerint használható, módosítható és terjeszthető.",
      source: "A futó verzió forráskódja",
      commit: "Verzió (commit): %{commit}",
      local_build:
        "Helyi build: nincs commithez kötve, ezért a forráskód a master ágra mutat.",
    },
    data_provider: {
      // No placeholders: ra-core shows a data-provider error by translating its
      // `message` with only `_` as an option (useListController `onError`).
      not_available: "Ez a funkció még nem érhető el.",
    },
    // The controls that the resource forms share (SHR-06, LBL-02): the save
    // toolbar, the colour picker, the date inputs and their calendar, and the
    // record picker. ADR 0048 adds them to `app.*`.
    form: {
      save_and_back: "Mentés és vissza",
      save_and_edit: "Mentés és szerkesztés",
      save_and_new: "Mentés és új",
      // A refusal of an input that was changed during the save, or that is no
      // longer there (`src/resources/refused-values.ts`), also on „Fiókom”:
      // `message` is the server's reason, a whole sentence.
      refused_before_change:
        "A mentés nem sikerült. %{field}: %{message} Ha közben már javítottad, mentsd el újra!",
      // The same where the button does not say „Mentés”: the password change,
      // the reset page, the forms of two-factor sign-in, the code step of the
      // sign-in and the dialogs of the media library, where a refused folder's
      // path may stand for `field`.
      request_refused_before_change:
        "A művelet nem sikerült. %{field}: %{message} Ha közben már javítottad, küldd el újra!",
      pick_color: "Szín kiválasztása",
      // A text in a date input that names no day.
      invalid_day: "Ez nem dátum. Így add meg: 2026. 10. 24.",
      // A text in a date-and-time input that names no time of a day.
      invalid_wall_time: "Ez nem időpont. Így add meg: 2026. 10. 24. 14:05",
      // The calendar that a date input's button opens, in place of the
      // browser's own (`src/components/day-calendar/`): its weeks start on
      // Monday (ADR 0021 §5), and its words are these, never the browser's.
      calendar: {
        // The name of the popup.
        label: "Dátum kiválasztása",
        previous_month: "Előző hónap",
        next_month: "Következő hónap",
        // The month shown: „2026. október”.
        month: "%{year}. %{month}",
        // A day's button: „2026. október 24., szombat”; `weekday` is from
        // `weekdays`.
        day: "%{year}. %{month} %{day}., %{weekday}",
        months: {
          january: "január",
          february: "február",
          march: "március",
          april: "április",
          may: "május",
          june: "június",
          july: "július",
          august: "augusztus",
          september: "szeptember",
          october: "október",
          november: "november",
          december: "december",
        },
        // The days of the week inside a sentence, and the full names of the
        // columns.
        weekdays: {
          monday: "hétfő",
          tuesday: "kedd",
          wednesday: "szerda",
          thursday: "csütörtök",
          friday: "péntek",
          saturday: "szombat",
          sunday: "vasárnap",
        } satisfies Record<Weekday, string>,
        // The columns' headings, Monday first.
        weekdays_short: {
          monday: "H",
          tuesday: "K",
          wednesday: "Sze",
          thursday: "Cs",
          friday: "P",
          saturday: "Szo",
          sunday: "V",
        } satisfies Record<Weekday, string>,
      },
      // The mark on the tab of a form whose panel has a refused input.
      tab_has_error: "hibás mezővel",
      // The image of a record: its current one, or a chosen file.
      image: {
        choose: "Kép kiválasztása",
        replace: "Kép cseréje",
        remove: "Kép eltávolítása",
        undo: "Kiválasztás visszavonása",
        // Alternative texts.
        current: "A jelenlegi kép",
        chosen: "A kiválasztott kép",
        // `name` is the chosen file's.
        pending: "%{name}: a mentéssel töltődik fel.",
        // A chosen file that a save uploaded before another part of it was
        // refused: the record has it, and „Mégse” does not take it back.
        stored: "%{name}: már feltöltve és elmentve.",
        // After a create whose upload failed; `reason` is the upload's own
        // message, whole sentences as a rule.
        saved_without:
          "A mentés sikerült, de a kép feltöltése nem. A képet a szerkesztőoldalon újra kiválaszthatod. %{reason}",
      },
      // A file of the media library that a record names by its path, such as
      // a Diáktoll issue's PDF and cover or a partner banner's image
      // (`LibraryFileInput`); `path` is the path. Nothing is uploaded here: the
      // picker offers the library's files.
      library_file: {
        choose: "Választás a médiatárból",
        replace: "Csere a médiatárból",
        remove: "Eltávolítás",
        // Alternative text of a chosen image.
        image: "A kiválasztott kép",
        // A link that opens the chosen file in a tab of its own.
        open: "Megnyitás",
        path: "Fájl: %{path}",
      },
      // The notice above an edit form whose save the server refused because
      // the record was saved again since the form read it (ADR 0064). Both
      // buttons are named in the message: „Újabb változat betöltése” shows
      // the stored record and drops what was typed, „Mentés így is” saves
      // the form over it.
      stale_save: {
        message:
          "A beírt adatok megmaradtak. Az „Újabb változat betöltése” megmutatja az elmentett változatot, de elveti, amit beírtál. A „Mentés így is” a beírt adatokkal felülírja az újabb változatot.",
        load: "Újabb változat betöltése",
        overwrite: "Mentés így is",
      },
      // The list of a record's images, such as a post's gallery.
      gallery: {
        add: "Képek hozzáadása",
        // An image's name there; `number` is its place in the list, from 1.
        item: "%{number}. kép",
        // `name` is the image's, as above, or the file name of a file that is
        // no image.
        remove: "Eltávolítás: %{name}",
        // A chosen file that cannot be uploaded; `reason` is a whole sentence.
        refused: "%{name}: %{reason}",
        // As `image.saved_without`; `names` are the files that are missing.
        saved_without:
          "A mentés sikerült, de ezeknek a képeknek a feltöltése nem: %{names}. A szerkesztőoldalon újra kiválaszthatod őket. %{reason}",
      },
      // The field that refers to other records, such as a post's labels
      // (`RecordPicker`). The first three are its button: for a field with
      // several records, and for one that holds none or one.
      picker: {
        add: "Hozzáadás",
        choose: "Kiválasztás",
        replace: "Csere",
        // What a screen reader calls the search box and the list under it.
        search: "Keresés név szerint",
        offered: "Választható elemek",
        no_match: "Nincs találat.",
        more: "Több találat is van. Írj be többet a névből!",
        failed: "A lista betöltése nem sikerült. Zárd be, és nyisd meg újra!",
        remove: "„%{name}” levétele",
        // A chosen record that the list does not answer; `name` is `#` and
        // its id when the name is not known.
        unavailable: "%{name} (lomtárban vagy törölve)",
      },
    },
  },
  // Strings of the copied shadcn-admin-kit and shadcn/ui files that ra-core
  // has no key for (the `kit.*` row of ADR 0030 §2). The kit hard-codes them
  // in English; ADR 0021 §3 routes them through this file (the edits are
  // listed in src/components/admin/LOCAL_CHANGES.md and
  // src/components/ui/LOCAL_CHANGES.md).
  kit: {
    autocomplete: {
      no_match: "Nincs találat.",
    },
    breadcrumb: {
      label: "Elérési út",
      more: "Továbbiak",
      show_path: "Teljes elérési út megjelenítése",
    },
    data_table: {
      empty: "Nincs megjeleníthető sor.",
    },
    notification: {
      // The region of the notifications; sonner adds its shortcut („alt+T”).
      label: "Értesítések",
    },
    pagination: {
      label: "Lapozás",
      more: "További oldalak",
      previous: "Előző",
      next: "Következő",
    },
    ready: {
      title: "Az admin elindult",
      message: "Még nincs beállított erőforrás.",
    },
    sidebar: {
      title: "Oldalsáv",
      description: "Navigáció mobilnézetben",
      toggle: "Oldalsáv megjelenítése vagy elrejtése",
    },
    theme: {
      light: "Világos",
      dark: "Sötét",
      system: "Rendszerbeállítás szerint",
    },
  },
  // The resources' names and field labels (ADR 0021 §2): ra-core reads
  // `resources.<name>.name` for the sidebar, the page title and the
  // breadcrumb, with `smart_count` (one, other), and
  // `resources.<name>.fields.<field>` for a column header or an input.
  resources: {
    labels: {
      name: "Címke |||| Címkék",
      fields: {
        name: "Név",
        color: "Szín",
      },
    },
    authors: {
      name: "Szerző |||| Szerzők",
      fields: {
        name: "Név",
        description: "Rövid leírás",
        image: "Kép",
      },
      // The thumbnail's alternative text; `name` is the author's name.
      image_alt: "%{name} képe",
    },
    posts: {
      name: "Bejegyzés |||| Bejegyzések",
      fields: {
        title: "Cím",
        description: "Rövid leírás",
        color: "Szín",
        index_image: "Indexkép",
        author_name: "Szerző",
        featured: "Kiemelt",
        date: "Dátum",
        // Draft or published, shown as `enums.post_state`.
        published: "Állapot",
        labels: "Címkék",
        // Only in the history, which shows ids.
        label_ids: "Címkék azonosítói",
        author_id: "Szerző azonosítója",
        images: "Galéria",
        // Only in the history, which shows the server's sanitised display copy
        // of the body, never the stored bytes (ADR 0011 §4).
        content: "Tartalom",
      },
      // The help texts under the inputs (SHR-08): where the public site shows
      // the value.
      help: {
        description:
          "A hírek listájában a cím alatt jelenik meg, és a megosztott hivatkozásoknál is ez látszik.",
        date: "A bejegyzésnél látszik, és a hírek sorrendjét is ez adja.",
        labels:
          "A honlapon a bejegyzésnél látszanak, és rájuk kattintva a többi ilyen bejegyzés is megjelenik.",
        author: "A honlapon a bejegyzésnél látszik. A közzétételhez kötelező.",
        color: "A bejegyzés kártyájának színe a honlapon.",
        index_image:
          "A bejegyzés kártyáján jelenik meg a honlapon. Kötelező, és cserélni lehet, törölni nem.",
        images:
          "A honlapon a bejegyzésnél, a képnézegetőben láthatók, a hozzáadásuk sorrendjében.",
        published:
          "Bekapcsolva a bejegyzés a mentés után megjelenik a honlapon, kikapcsolva piszkozat. A közzétételhez szerző is kell.",
        featured:
          "A közzétett bejegyzés a honlap kiemelt hírei között is megjelenik.",
        // Above the switches, for an editor who may not change them; the
        // permission as `enums.permission` names it.
        publish_posts_needed:
          "Ezeket a »Bejegyzések közzététele« jogosultsággal lehet átállítani.",
        // Under the body editor (POS-C02): the body is saved only when it
        // changed, so a save of the other tabs keeps it as it is.
        content:
          "A bejegyzés szövege, ahogy a honlapon megjelenik. A mentés csak akkor küldi el, ha megváltoztattad.",
      },
      // The „Tartalom” tab around the body editor.
      content: {
        // On the create page: the server's create takes no body.
        after_create:
          "A tartalmat az első mentés után lehet megírni: a „Mentés és szerkesztés” a bejegyzés szerkesztőoldalára visz, ahol a „Tartalom” lapon folytathatod.",
        // While the body is read.
        loading: "A tartalom betöltése…",
        // When it could not be read; „Újra” reads it again.
        unreadable:
          "A tartalmat nem sikerült betölteni, ezért most nem szerkeszthető. A bejegyzés többi adata menthető.",
        retry: "Újra",
      },
      tabs: {
        // What a screen reader calls the row of tabs.
        label: "A bejegyzés lapjai",
        properties: "Tulajdonságok",
        content: "Tartalom",
        images: "Képek",
        publishing: "Közzététel",
      },
      // The post's address on the public website, on the „Közzététel” tab
      // (POS-H06, POS-H07; ADR 0018 §1.5): a draft's preview link, or a
      // published post's own address. It shows the stored post. Both are a
      // „link”, never a „cím”, which on the same form is the post's title
      // (`fields.title`; ADR 0021 §6: one term per concept); the copy's
      // status lines are those of the reset link, which is a link too.
      link: {
        preview: "Előnézeti link",
        public: "Nyilvános link",
        // ADR 0018 §1.5 ("Admin actions") names the preview link's buttons.
        copy_preview: "Előnézeti link másolása",
        copy_public: "Link másolása",
        copied: "A link a vágólapon van.",
        copy_failed:
          "Nem sikerült a másolás. Jelöld ki a linket, és másold ki kézzel!",
        preview_help:
          "Ezzel a linkkel bejelentkezés nélkül is megnézhető a piszkozat a honlapon. Csak annak add tovább, akinek látnia kell!",
        public_help: "Itt olvasható a közzétett bejegyzés a honlapon.",
        // A draft without an author: the public site cannot show its
        // preview (public-api.md O-6, the maintainer's answer D14).
        needs_author:
          "Az előnézeti link akkor használható, ha a piszkozatnak van mentett szerzője. Válassz szerzőt a „Tulajdonságok” lapon, és mentsd a bejegyzést!",
        // On a new post, which has no address yet.
        after_save: "A bejegyzés linkje az első mentés után jelenik meg itt.",
        // The link shows the stored post, not the form's switches.
        saved_state:
          "A link a bejegyzés mentett állapotát mutatja: a változtatások a mentés után látszanak.",
        load_failed: "A linket nem sikerült betölteni.",
        regenerate: "Előnézeti link újragenerálása",
        regenerate_ask:
          "Új előnézeti link készül, és az eddigi nem működik tovább. Akinek a régit elküldted, annak az újat kell elküldened.",
        regenerated: "Új előnézeti link készült. Az eddigi már nem működik.",
      },
      // The thumbnail's alternative text; `title` is the post's title.
      image_alt: "A(z) „%{title}” bejegyzés képe",
    },
    pages: {
      name: "Oldal |||| Oldalak",
      fields: {
        title: "Cím",
        slug: "URL-név",
        internal_note: "Belső megjegyzés",
        seo_description: "SEO-leírás",
        // Published or hidden, shown as `enums.page_state`; the form's
        // switch is labelled `enums.page_state.published`.
        published: "Állapot",
        updated_at: "Utolsó módosítás",
        // Whether a live menu item links the page, as
        // `resources.pages.menu_item` says.
        has_menu_item: "Menüpont",
        // The body editor's label; the history shows the server's sanitised
        // display copy of the body under it, never the stored bytes
        // (ADR 0011 §4).
        content: "Tartalom",
      },
      // The help texts under the inputs (SHR-08): where the public site shows
      // the value. The page's address is its „link”, because „cím” is also
      // the page's title on this form (ADR 0021 §6: one term per concept).
      // `slug` is the create form's, where an empty slug is made from the
      // title; `slug_edit` the edit form's, where it is required (ADR 0018
      // §2.3).
      help: {
        slug: "Az oldal linkjének vége a honlapon (/information/…). Csak kisbetű (a–z), számjegy és kötőjel lehet benne. Ha üresen hagyod, a címből készül; a cím módosítása nem változtatja meg.",
        slug_edit:
          "Az oldal linkjének vége a honlapon (/information/…). Csak kisbetű (a–z), számjegy és kötőjel lehet benne. A cím módosítása nem változtatja meg.",
        internal_note: "Csak itt, az adminban látszik, a honlapon nem.",
        seo_description:
          "A keresők a találatok között, a megosztott hivatkozások az előnézetükben mutatják az oldal leírásaként.",
        published:
          "Bekapcsolva az oldal a mentés után megjelenik a honlapon, kikapcsolva rejtett.",
        // Under the body editor (PAGE-02): the body is saved only when it
        // changed, so a save of the other tab keeps it as it is.
        content:
          "Az oldal szövege, ahogy a honlapon megjelenik. A mentés csak akkor küldi el, ha megváltoztattad.",
      },
      // The „Tartalom” tab around the body editor.
      content: {
        // On the create page: the server's create takes no body.
        after_create:
          "A tartalmat az első mentés után lehet megírni: a „Mentés és szerkesztés” az oldal szerkesztőoldalára visz, ahol a „Tartalom” lapon folytathatod.",
        // While the body is read.
        loading: "A tartalom betöltése…",
        // When it could not be read; „Újra” reads it again.
        unreadable:
          "A tartalmat nem sikerült betölteni, ezért most nem szerkeszthető. Az oldal többi adata menthető.",
        retry: "Újra",
      },
      tabs: {
        // What a screen reader calls the row of tabs.
        label: "Az oldal lapjai",
        properties: "Tulajdonságok",
        content: "Tartalom",
      },
      // Under the slug of a published page whose slug the form changes
      // (ADR 0018 §2.3).
      slug_change_warning:
        "Ez az oldal közzé van téve: ha megváltoztatod az URL-nevét, a régi linkje nem működik tovább, és a máshonnan rá mutató hivatkozások sem.",
      // The edit page's button (ADR 0018 §2.5), and the hint of a hidden
      // page, for which it is disabled.
      open_on_site: "Megnyitás a honlapon",
      open_on_site_hidden:
        "A rejtett oldal nem látszik a honlapon. Kapcsold be a „Közzétéve” kapcsolót, és mentsd az oldalt!",
      // The notice after a copy (ADR 0018 §2.4), on the copy's edit page;
      // `slug` is the copy's. The button is `ra.action.clone`.
      cloned:
        "Elkészült a másolat „%{slug}” URL-névvel. Rejtett, amíg be nem kapcsolod a „Közzétéve” kapcsolót.",
      // The list's column and its filter (ADR 0018 §2.5): whether a live
      // menu item links the page.
      menu_item: {
        linked: "Van",
        none: "Nincs",
        without: "Nincs menüpontja",
      },
      // Under „Közzétéve” of a published page that the form hides, while
      // live menu items link it (ADR 0018 §2.5): the public menu leaves them
      // out with the items under them (§3.5), and the menu tree marks them
      // with `resources.menu_items.page_hidden`. `count` is the number of
      // all; `items` the names of the newest few, in quotation marks, with
      // „…” at the end when there are more, so it ends the text. The count
      // stands in brackets, so that one form serves every number.
      hide_warning:
        "Ha elrejted az oldalt, a rá mutató menüpontok (%{count}) az alájuk tartozókkal együtt eltűnnek a honlap Információk menüjéből, az Információk menü fáján pedig „Rejtett oldal” jelölést kapnak. Menüpontok: %{items}",
      // A line of its own after `hide_warning`, only while live items are
      // under those that link the page: §2.5 names every item that leaves
      // the menu. `count` and `items` as there, of the items under them.
      hide_warning_under:
        "Velük együtt eltűnnek az alájuk tartozó menüpontok is (%{count}): %{items}",
      hide_warning_failed:
        "Nem sikerült lekérdezni, mely menüpontok mutatnak erre az oldalra. Ha elrejted az oldalt, a rá mutató menüpontok eltűnnek a honlap Információk menüjéből.",
    },
    // The Információk menü's items (ADR 0021 §6: an item is a „menüpont”, a
    // top-level one with items under it a „menücsoport”; never „menü”
    // alone). The list's title and the sidebar say „Információk menü”.
    menu_items: {
      name: "Menüpont |||| Információk menü",
      fields: {
        name: "Név",
        // The kind, shown as `enums.menu_item_kind`.
        kind: "Típus",
        page_id: "Oldal",
        // An address on the site or elsewhere: the „link”, as on the page
        // form (ADR 0021 §6: one term per concept).
        link: "Link",
        // The trash list's column of the page or the link, whichever the
        // kind uses (`menuItemTarget`).
        target: "Hová mutat",
        parent_id: "Menücsoport",
        parent_name: "Menücsoport",
        position: "Sorrend",
        updated_at: "Utolsó módosítás",
      },
      // The help texts under the inputs (SHR-08). A picker's button takes no
      // `aria-required`, so the page's says that it is required.
      help: {
        name: "Ez a szöveg látszik a honlap Információk menüjében.",
        page_id:
          "Kötelező. Rejtett oldal is választható, de a menüpont csak akkor látszik a honlapon, ha az oldal közzé van téve.",
        internal_link:
          "A honlap egy címe a domain nélkül, perjellel kezdve, például /misc/colleagues. Szóköz nem lehet benne.",
        external_link:
          "Egy másik weboldal teljes címe http:// vagy https:// kezdettel, például https://example.org/.",
        parent_id:
          "A „Felső szint” választásával a menüpont maga lesz menücsoport. Csak felső szintű menüpont lehet menücsoport, ezért a többi nem választható. Az új menüpont a választott szint végére kerül.",
        parent_fixed:
          "A mentés a menüpontot a helyén hagyja: a menücsoportja és a sorrendje nem változik. Áthelyezni a fán lehet, húzással vagy a „Fel”, „Le”, „Beljebb” és „Kijjebb” gombokkal.",
      },
      // In the menücsoport column, for an item without one.
      top_level: "Felső szint",
      // The badge of an item whose page the public site does not serve
      // (ADR 0018 §3.4, §3.5), with the reason in its tooltip.
      page_hidden: "Rejtett oldal",
      page_hidden_help:
        "Az oldal rejtett vagy a lomtárban van, ezért ez a menüpont nem látszik a honlapon.",
      // The tree screen with its details pane (ADR 0018 §3.4).
      tree: {
        // The name of the tree's navigation landmark.
        label: "Menüpontok",
        // The header's button; the new item goes onto the top level.
        new_top_level: "Új felső szintű menüpont",
        // A menücsoport's button; `name` is the menücsoport's.
        new_child: "Új menüpont ide: %{name}",
        // The details pane while no item is chosen.
        pick: "Válassz egy menüpontot a szerkesztéshez, vagy hozz létre újat!",
        empty: "Az Információk menüben még nincs menüpont.",
        failed: "Az Információk menü betöltése nem sikerült.",
        // The badge of a top-level item without items (ADR 0018 §3.4), with
        // the reason in its tooltip.
        no_children: "Üres menücsoport",
        no_children_help:
          "A felső szintű menüpont a honlapon menücsoport, amely a benne lévő menüpontokat nyitja meg. Tegyél bele legalább egy menüpontot!",
        // The header's link from the trash (`trash.name`) back to the tree.
        back: "Vissza az Információk menühöz",
      },
    },
    // The school's staff (ADR 0021 §6: a colleague is a „munkatárs”).
    colleagues: {
      name: "Munkatárs |||| Munkatársak",
      fields: {
        name: "Név",
        jobs: "Beosztás",
        subjects: "Tantárgyak",
        // Free text, the colleague's other tasks at the school; never
        // „Szerepkör”, which is an account's role (ADR 0021 §6).
        roles: "Feladatok",
        awards: "Kitüntetések",
        image: "Kép",
        // Shown as `enums.colleague_category`.
        category: "Kategória",
      },
      // The help texts under the inputs (SHR-08).
      help: {
        // Parity COL-04: the public page splits the awards on the line
        // breaks.
        awards:
          "Soronként egy kitüntetést írj: a honlap minden sort külön kitüntetésként mutat.",
      },
      // The thumbnail's alternative text; `name` is the colleague's name.
      image_alt: "%{name} képe",
    },
    // The school calendar's events (ADR 0021 §6: „esemény”). The start and
    // the end are Budapest's wall times (ADR 0010).
    events: {
      name: "Esemény |||| Események",
      fields: {
        title: "Cím",
        description: "Leírás",
        color: "Szín",
        starts_at: "Kezdete",
        ends_at: "Vége",
      },
      // Under the start and the end on the event form (parity EVT-03): the
      // times are the school's, and a whole-day event is 00:00 to 23:59.
      help: {
        starts_at:
          "Magyarországi idő szerint, például 2026. 10. 24. 14:05. Egész napos eseménynél 00:00: ezt kapja a naptárból választott nap, ha még nincs megadva idő.",
        ends_at:
          "Nem lehet a kezdés előtt. Egész napos eseménynél az utolsó nap 23:59: ezt kapja a naptárból választott nap, ha még nincs megadva idő.",
      },
    },
    // The home page's notices (parity NEW-01, ADR 0019 §5), the release-1
    // screen „Értesítések” (ADR 0021 §6). The end of the visibility is a
    // Budapest wall time, as an event's times (ADR 0010, as ADR 0097 §3
    // amends its "Wire formats"; research: DECISIONS R62 (D279)).
    notices: {
      name: "Értesítés |||| Értesítések",
      fields: {
        message: "Üzenet",
        // An address on the site or elsewhere: the „link”, as on the menu
        // item form (ADR 0021 §6: one term per concept).
        link: "Link",
        // The priority, shown as `enums.notice_priority`.
        priority: "Fontosság",
        visible_until: "Látható eddig",
      },
      help: {
        message:
          "A honlap nyitóoldalán jelenik meg, egyszerű szövegként, formázás nélkül.",
        link: "A honlap egy címe perjellel kezdve, például /pages/felveteli, vagy egy másik weboldal teljes címe http:// vagy https:// kezdettel. Elhagyható.",
        priority:
          "A honlap a magasabb fontosságú értesítéseket mutatja elöl, egyező fontosságnál a legújabbat.",
        visible_until:
          "Magyarországi idő szerint, például 2026. 10. 24. 14:05: ettől kezdve a honlap nem mutatja az értesítést. Üresen hagyva nem jár le. A naptárból választott nap 23:59-et kap, ha még nincs megadva idő.",
      },
      // The list's cell of a notice without an end of the visibility.
      never: "Nem jár le",
    },
    // The canteen's dishes (ADR 0018 §4): an „étel”, never a „menü”, and
    // its course a „fogás” (ADR 0021 §6).
    dishes: {
      name: "Étel |||| Ételek",
      fields: {
        name: "Név",
        // The course, shown as `enums.dish_course`.
        course: "Fogás",
      },
      // The dish picker of a canteen day's slots (ADR 0018 §4.3). Its
      // button, search box, list and the name of a dish in the trash are
      // `app.form.picker.*`, as for every picker; its groups are headed by
      // `enums.dish_course`.
      picker: {
        // The slot's course, whose dishes come first; the switch above the
        // search box.
        course: "Fogás",
        // The same course under the slot's label in the week editor's grid
        // (ADR 0018 §4.2, "Slots"), with its name (`enums.dish_course`).
        slot_course: "Fogás: %{course}",
        // How many canteen days use the dish („12 napon”), those in the
        // trash left out.
        usage: "%{days} napon",
        // The same with the last of those days, as ADR 0021 §5 writes a
        // day, for a name that another dish of the course has too.
        usage_last: "%{days} napon, utoljára %{day}",
        // The offer to create the typed name in the slot's course, unless a
        // dish of that course has the name (research: DECISIONS R66 (D306)).
        create: "Új étel: %{name}",
        // The dish that refused that create, offered instead.
        existing: "A meglévő „%{name}” választása",
        // The status while the new dish is being saved.
        creating: "Az étel mentése…",
        // The server sends at most 20 dishes, without a total.
        limit: "Legfeljebb 20 étel látszik. Írj be többet a névből!",
      },
    },
    // The canteen's week view, „Heti étlap” (ADR 0018 §4.2, ADR 0021 §6):
    // a screen of its own, one name in both forms, as the sidebar shows it.
    // Its texts are `canteen.*`.
    canteen_weeks: {
      name: "Heti étlap |||| Heti étlap",
    },
    // The canteen's days, „menzanapok” (ADR 0018 §4, ADR 0021 §6).
    canteen_days: {
      name: "Menzanap |||| Menzanapok",
      fields: {
        // The calendar day, shown as ADR 0021 §5's date.
        date: "Dátum",
        // The day of the week, shown as `enums.weekday`.
        weekday: "Nap",
        // The day's dishes by course, each as `dish`.
        dishes: "Ételek",
        // The form's three slots, which the history panel names this way
        // too: the ids of the dishes in the order of their slots.
        dish_ids: "Ételek",
      },
      // One dish of the list's cell: its course (`enums.dish_course`) and
      // its name.
      dish: "%{course}: %{name}",
      // The single-day form's three slots, each one dish (ADR 0018 §4.5).
      slots: {
        first: "1. étel",
        second: "2. étel",
        third: "3. étel",
      },
      // The help texts under the inputs (SHR-08).
      help: {
        date: "Egy napra egy étlap tartozhat. Hétvégi tanítási napot is itt lehet felvenni.",
        dish_ids:
          "Két vagy három étel. A honlap fogásonként mutatja őket, egy fogáson belül ebben a sorrendben; az üresen hagyott hely kimarad.",
      },
    },
    // The site settings (parity NEW-03, ADR 0019 §5): one record, what the
    // public site's footer shows, which the screen edits in place. It has
    // no singular: the activity log names the record by its type too.
    site_settings: {
      name: "Oldalbeállítások |||| Oldalbeállítások",
      fields: {
        address: "Postacím",
        phones: "Telefonszámok",
        contact_email: "Kapcsolattartási e-mail-cím",
        footer_email: "Visszajelzési e-mail-cím",
        om_identifier: "OM-azonosító",
      },
      // The two inputs of one phone number in the list.
      phone: {
        number: "Telefonszám",
        label: "Megnevezés",
      },
      help: {
        phones:
          "A honlap láblécében ebben a sorrendben jelennek meg. A megnevezés, például „Titkárság”, elhagyható.",
        contact_email: "A honlap láblécében, az elérhetőségek között látszik.",
        footer_email:
          "A honlap láblécének alsó sorában látszik, a honlappal kapcsolatos visszajelzésekhez.",
        om_identifier:
          "Hat számjegy, a kezdő nullákkal együtt, például 035992.",
      },
    },
    // The issues of the student paper Diáktoll (parity NEW-04, ADR 0019 §5).
    diaktoll_issues: {
      name: "Diáktoll-szám |||| Diáktoll-számok",
      fields: {
        title: "Cím",
        // The issue's calendar day, shown as ADR 0021 §5's date.
        date: "Dátum",
        // Files of the media library, named by their paths.
        pdf: "PDF-fájl",
        cover_image: "Borítókép",
        // Published or hidden, shown as `state`; the form's switch is
        // labelled `state.published`.
        published: "Állapot",
      },
      // What `published` says, in the list and on the form's switch.
      state: {
        published: "Közzétéve",
        hidden: "Rejtett",
      },
      // The help texts under the inputs (SHR-08). The files come from the
      // media library, whose picker needs `manage media` (ADR 0019 §5):
      // without it the form shows the `*_no_picker` texts, and an empty PDF
      // field, as on the create page, `pdf_no_picker_empty`.
      help: {
        date: "A szám megjelenésének napja. A honlap a legújabb számmal kezdi a listát.",
        pdf: "Kötelező. Egy PDF-fájl a médiatár „uploads/diaktoll” mappájából vagy annak egy almappájából. Új fájlt előbb a Médiatárba tölts fel.",
        pdf_no_picker:
          "Kötelező. Másik PDF-fájlt csak „Médiatár kezelése” jogosultsággal lehet választani.",
        pdf_no_picker_empty:
          "Kötelező. PDF-fájlt csak „Médiatár kezelése” jogosultsággal lehet választani, ezért új Diáktoll-számot is csak azzal lehet felvenni.",
        cover_image:
          "Nem kötelező. Egy kép a médiatárból, amelyet a honlap a szám mellett mutat.",
        cover_image_no_picker:
          "Nem kötelező. Borítóképet csak „Médiatár kezelése” jogosultsággal lehet választani.",
        published: "A honlap csak a közzétett számokat mutatja.",
      },
    },
    // The partner banners of the home page (ADR 0019 §5, ADR 0082).
    banners: {
      name: "Partnerbanner |||| Partnerbannerek",
      fields: {
        // The image of the media library, shown as a thumbnail in the list.
        image: "Kép",
        alt: "Alternatív szöveg",
        // An address on the site or elsewhere: the „link”, as on the menu
        // item form (ADR 0021 §6: one term per concept).
        link: "Link",
        height: "Magasság",
        visible: "Látható a honlapon",
        // The place in the list, with „Fel” and „Le” (`order`).
        position: "Sorrend",
      },
      // The help texts under the inputs (SHR-08). The image's button takes
      // no `aria-required`, so its help says that it is required.
      help: {
        image:
          "Kötelező. A kép a médiatárból választható; új képet előbb a Médiatárba tölts fel.",
        // For an account without „Médiatár kezelése”: on the edit page, which
        // holds an image, and on the create page, which holds none.
        image_no_picker:
          "Kötelező. Másik képet csak a „Médiatár kezelése” jogosultsággal lehet választani.",
        image_no_picker_empty:
          "Kötelező. Képet csak a „Médiatár kezelése” jogosultsággal lehet választani, ezért új partnerbannert is csak azzal lehet felvenni.",
        alt: "Ezt olvassa fel a képernyőolvasó, és ez látszik, ha a kép nem töltődik be: általában a partner neve.",
        link: "A honlap egy címe perjellel kezdve, például /pages/partnereink, vagy egy másik weboldal teljes címe http:// vagy https:// kezdettel.",
        height:
          "Képpontban, 1 és 1000 között. Üresen hagyva a kép a saját magasságában látszik.",
        visible:
          "Kikapcsolva a partnerbanner megmarad, de a honlap nem mutatja. Az új partnerbanner a lista végére kerül.",
      },
      // The list's „Fel” and „Le” (ADR 0082); `name` is the banner's
      // alternative text, `place` its place from 1.
      order: {
        up: "Fel",
        up_help: "„%{name}” mozgatása egy hellyel feljebb",
        down: "Le",
        down_help: "„%{name}” mozgatása egy hellyel lejjebb",
        place: "%{place}.",
      },
      // The height column: a height in pixels, or the image's own.
      pixels: "%{height} px",
      natural_height: "Eredeti",
      // The image column of a stored path that names no file of the library.
      no_image: "Nincs kép",
    },
    roles: {
      name: "Szerepkör |||| Szerepkörök",
      fields: {
        name: "Szerepkör",
        permissions: "Jogosultságok",
        user_count: "Felhasználók",
      },
    },
    permissions: {
      name: "Jogosultság |||| Jogosultságok",
      fields: {
        // The permission's identifier, shown as `enums.permission.<id>`.
        id: "Jogosultság",
        roles: "Szerepkörök",
        // The accounts that hold it as an extra grant („Egyéni
        // jogosultságok”, ADR 0007 §3), not through a role.
        extra_user_count: "Felhasználók egyéni jogosultsággal",
      },
    },
    users: {
      name: "Felhasználó |||| Felhasználók",
      fields: {
        name: "Név",
        email: "E-mail-cím",
        roles: "Szerepkörök",
        extra_permissions: "Egyéni jogosultságok",
        // The same in the changed fields of the activity entries that were
        // written before the revisions took the name above.
        grants: "Egyéni jogosultságok",
        active: "Aktív",
        // The account's page: active, deactivated or in the trash.
        status: "Állapot",
        last_login_at: "Utolsó belépés",
        // The account's page: the lock that failed sign-ins put on its address
        // (ADR 0023 §3).
        sign_in_lock: "Bejelentkezési zárolás",
        // Whether the account's two-factor sign-in is on (ADR 0006 §6).
        totp_enabled: "Kétlépcsős azonosítás",
        // The filters; „Soha nem lépett be” is also what the column shows
        // for such an account.
        role: "Szerepkör",
        extra_permission: "Egyéni jogosultság",
        never_signed_in: "Soha nem lépett be",
        last_login_before: "Utolsó belépés e nap előtt",
      },
      help: {
        // Above the form of a new account (ADR 0006 §5).
        pending:
          "Az új fióknak még nincs jelszava, ezért nem lehet vele bejelentkezni. Ha létrehoztad, adj ki hozzá jelszó-visszaállító linket vagy ideiglenes jelszót!",
        // Under one's own address, which the form does not change (ADR 0006
        // §7).
        own_email:
          "A saját e-mail-címedet a Fiókom oldalon módosíthatod, a jelenlegi jelszavaddal.",
        // Under the two checklists (ADR 0007 §6), another person's and one's
        // own.
        roles:
          "Csak olyan szerepkört adhatsz, amelynek minden jogosultsága neked is megvan. Az Adminisztrátor szerepkört csak adminisztrátor adhatja meg vagy veheti el, és adminisztrátor szerepköreit is csak adminisztrátor módosíthatja.",
        extra_permissions:
          "Ezek a szerepkörök jogosultságain felül járnak. Csak olyat adhatsz, amely neked is megvan.",
        own_grants:
          "A saját szerepköreidet és egyéni jogosultságaidat nem módosíthatod.",
      },
      // „Bejelentkezési zárolás” on the account's page and „Zárolás feloldása”
      // (ADR 0006 §5, ADR 0023 §3). The lock of a client address or of its
      // IPv6 /64 network stays, and the screen says so.
      sign_in_lock: {
        none: "Nincs",
        until: "Zárolva eddig: %{until}",
        help: "Sok sikertelen bejelentkezés után a rendszer egy időre zárolja a fiók e-mail-címét. A feloldás csak ezt a zárolást szünteti meg: ha egy hálózati címről (vagy IPv6-hálózatból) túl sok sikertelen próbálkozás érkezett, onnan továbbra sem lehet bejelentkezni, amíg az a zárolás le nem jár.",
        unlock: "Zárolás feloldása",
        unlocked: "Zárolás feloldva: „%{name}”.",
        load_failed: "Nem sikerült betölteni a bejelentkezési zárolást.",
      },
      // The one-time link for another account (ADR 0006 §5): the question, then
      // the link itself, shown once.
      reset_link: {
        title: "Jelszó-visszaállító link",
        ask: "Egyszer használható linket adsz ki, amellyel %{name} új jelszót állíthat be. A korábban kiadott, még fel nem használt link érvényét veszti, és a fiókot minden eszközön kijelentkeztetjük. Ha a fióknak már van jelszava, az a link felhasználásáig érvényes marad.",
        issue: "Link kiadása",
        once: "Másold ki most, mert többször nem jelenik meg! Személyesen vagy iskolai csatornán add át neki: %{name}.",
        value: "Link",
        copy: "Másolás",
        copied: "A link a vágólapon van.",
        copy_failed:
          "Nem sikerült a másolás. Jelöld ki a linket, és másold ki kézzel!",
        expires: "Eddig használható: %{until}",
      },
      // The temporary password for another account (ADR 0006 §5): the
      // question, then the password itself, shown once. It opens only the
      // forced password change.
      temporary_password: {
        title: "Ideiglenes jelszó",
        ask: "Ideiglenes jelszót adsz ki, amellyel %{name} bejelentkezhet, de utána rögtön új jelszót kell választania. A fiók eddigi jelszava és a még fel nem használt jelszó-visszaállító linkje érvényét veszti, és a fiókot minden eszközön kijelentkeztetjük.",
        issue: "Jelszó kiadása",
        once: "Másold ki most, mert többször nem jelenik meg! Személyesen vagy iskolai csatornán add át neki: %{name}.",
        value: "Jelszó",
        copy: "Másolás",
        copied: "A jelszó a vágólapon van.",
        copy_failed:
          "Nem sikerült a másolás. Jelöld ki a jelszót, és másold ki kézzel!",
        expires: "Eddig lehet vele bejelentkezni: %{until}",
      },
      // Another account's two-factor sign-in on its page: whether it is on,
      // and its reset for a person who lost the device and the recovery codes
      // (ADR 0006 §6).
      two_factor: {
        on: "Bekapcsolva",
        off: "Kikapcsolva",
        reset: "Kétlépcsős azonosítás alaphelyzetbe állítása",
        question:
          "Alaphelyzetbe állítod ennek a fióknak a kétlépcsős azonosítását: „%{name}”?",
        consequence:
          "A titkos kulcsát és a helyreállító kódjait töröljük, és a fiókot minden eszközön kijelentkeztetjük. Ezután a jelszavával, kód nélkül léphet be, és a Fiókom oldalon újra bekapcsolhatja a kétlépcsős azonosítást. Csak akkor tedd meg, ha meggyőződtél róla, hogy valóban ő kéri!",
        done: "Kétlépcsős azonosítás alaphelyzetbe állítva: „%{name}”.",
      },
    },
    // The singular names an item of the media trash, a file or a folder, as
    // the global trash and the activity log show its type (ADR 0111); the
    // plural is the screen's name.
    media: {
      name: "Fájl |||| Médiatár",
      fields: {
        name: "Név",
        kind: "Típus",
        size: "Méret",
        modified_at: "Módosítva",
        public_url: "URL",
        // An entry's id is its path, which names it.
        id: "Útvonal",
        // The media trash's column: where the item was.
        path: "Eredeti hely",
      },
    },
    // The global trash; its other columns are `trash.deleted_at` and
    // `trash.deleted_by`.
    trash: {
      name: "Lomtár |||| Lomtár",
      fields: {
        resource: "Típus",
        label: "Elem",
        // The filter.
        id: "Elem azonosítója",
      },
    },
    // The activity log of all records; its actions are `activity.action`.
    activity: {
      name: "Tevékenységnapló |||| Tevékenységnapló",
      fields: {
        occurred_at: "Időpont",
        actor: "Ki",
        action: "Művelet",
        entity_type: "Típus",
        label: "Elem",
        changed_fields: "Módosult",
        revision_no: "Változat",
        client_address: "IP-cím",
        // The filters; the last day belongs to the range.
        entity_id: "Elem azonosítója",
        occurred_from: "Első nap",
        occurred_until: "Utolsó nap",
      },
    },
  },
  // Display names of values the server sends as English identifiers
  // (ADR 0021 §2, §6).
  enums: {
    // ADR 0021 §6 settles the roles' names here. A writer is „író”, not
    // „szerző”, which is a post's by-line.
    role: {
      writer: "Író",
      secretary: "Titkár",
      supervisor: "Főszerkesztő",
      admin: "Adminisztrátor",
    } satisfies Record<Role, string>,
    // What an account's `active` and `deleted_at` say together.
    user_status: {
      active: "Aktív",
      inactive: "Inaktív",
      trashed: "Lomtárban",
    },
    // What a post's `published` says; „Piszkozat” is also the list's filter.
    post_state: {
      draft: "Piszkozat",
      published: "Közzétéve",
    },
    // What a page's `published` says (ADR 0018 §2.2).
    page_state: {
      published: "Közzétéve",
      hidden: "Rejtett",
    },
    // What a menu item links (ADR 0018 §3.1), in the order the form offers
    // them.
    menu_item_kind: {
      page_link: "Oldal",
      internal_link: "Belső link",
      external_link: "Külső link",
    } satisfies Record<MenuItemKind, string>,
    // A colleague's category, by the public page's heading for it (parity
    // COL-02, ADR 0021 §6), in the order of the headings.
    colleague_category: {
      management: "Vezetőség",
      teachers: "Tanárok",
      lecturers: "Óraadók",
      administration: "Nevelő, oktató munkát közvetlenül segítők",
      maintenance: "Karbantartók, portások, takarítók",
    } satisfies Record<ColleagueCategory, string>,
    // A dish's course, „fogás” (ADR 0018 §4.1, ADR 0021 §6), in the order of
    // a meal, which the form offers them in.
    dish_course: {
      soup: "Leves",
      main_dish: "Főétel",
      dessert: "Desszert",
    } satisfies Record<DishCourse, string>,
    // A notice's priority (ADR 0019 §5: the values of the Angular enum), the
    // lowest first, as the form offers them.
    notice_priority: {
      low: "Alacsony",
      medium: "Közepes",
      high: "Magas",
    } satisfies Record<NoticePriority, string>,
    // The days of the week, Monday first (ADR 0021 §5), as the canteen day
    // list shows a day's.
    weekday: {
      monday: "Hétfő",
      tuesday: "Kedd",
      wednesday: "Szerda",
      thursday: "Csütörtök",
      friday: "Péntek",
      saturday: "Szombat",
      sunday: "Vasárnap",
    } satisfies Record<Weekday, string>,
    // ADR 0007 §1's labels.
    permission: {
      "edit posts": "Bejegyzések szerkesztése",
      "publish posts": "Bejegyzések közzététele",
      "edit labels": "Címkék szerkesztése",
      "edit authors": "Szerzők szerkesztése",
      "edit events": "Események szerkesztése",
      "edit canteens": "Menza szerkesztése",
      "edit colleagues": "Munkatársak szerkesztése",
      "edit users": "Felhasználók kezelése",
      "edit pages": "Oldalak szerkesztése",
      "edit menu": "Információk menü szerkesztése",
      "manage media": "Médiatár kezelése",
      "view logs": "Tevékenységnapló megtekintése",
      "edit notices": "Értesítések szerkesztése",
      "edit banners": "Partnerbannerek szerkesztése",
      "edit site settings": "Oldalbeállítások szerkesztése",
      "edit diaktoll": "Diáktoll-számok szerkesztése",
    } satisfies Record<Permission, string>,
    // What an entry of the media library is, by its extension.
    media_kind: {
      folder: "Mappa",
      image: "Kép",
      pdf: "PDF-dokumentum",
      document: "Word-dokumentum",
      spreadsheet: "Excel-munkafüzet",
      presentation: "PowerPoint-bemutató",
      other: "Egyéb fájl",
    } satisfies Record<MediaKind, string>,
  },
  // The generic tree of ADR 0018 §3.4 (`src/components/tree/`). A screen
  // that shows a tree names it and its records with keys of its own.
  tree: {
    // The disclosure button of a node with children; `name` is the node's.
    // Its state is in aria-expanded, so the label stays the same.
    toggle: "„%{name}” alatti elemek megjelenítése vagy elrejtése",
    // The moves of the selected node (ADR 0018 §3.4, "Keyboard and
    // buttons"), with what each does in its tooltip: up and down among its
    // siblings, in (last under the sibling above it) and out (right after
    // its parent).
    move_up: "Fel",
    move_up_help: "„%{name}” mozgatása egy hellyel feljebb, a saját szintjén",
    move_down: "Le",
    move_down_help: "„%{name}” mozgatása egy hellyel lejjebb, a saját szintjén",
    move_in: "Beljebb",
    move_in_help:
      "„%{name}” áthelyezése a fölötte lévő elem alá, annak utolsó elemeként",
    move_out: "Kijjebb",
    move_out_help:
      "„%{name}” áthelyezése egy szinttel kijjebb, közvetlenül a mostani szülője után",
    // The tooltip of a node's handle, which only a mouse finds: the buttons
    // above do every move that a drag does.
    drag_help: "„%{name}” áthelyezése húzással",
    // The status line after a move, which a screen reader reads: where the
    // node went among how many; after a move to another parent, also under
    // which one (`parent` is its name), or that it is on the top level.
    moved: "„%{name}” új helye: %{place}. a(z) %{count} közül.",
    moved_under:
      "„%{name}” új helye: „%{parent}” alatt %{place}. a(z) %{count} közül.",
    moved_top:
      "„%{name}” új helye: a felső szinten %{place}. a(z) %{count} közül.",
    // The parent picker of a form (ADR 0018 §3.4, "Parent picker"): an
    // option that the depth cap rules out says why in its tooltip.
    parent_over_cap: "Ez alá nem kerülhet új elem: túl mély lenne.",
  },
  // The canteen's week view, „Heti étlap” (ADR 0018 §4.2; ADR 0021 §2, §5).
  canteen: {
    week: {
      // The week picker's label, as ADR 0018 §4.2 writes it: the ISO year,
      // the week's number and its Monday to Friday, each a `short_day`
      // („2026. 44. hét (okt. 26. – okt. 30.)”).
      label: "%{year}. %{week}. hét (%{from} – %{to})",
      // A day of the label: the month's abbreviation (`canteen.months`) and
      // the day of the month.
      short_day: "%{month} %{day}.",
      // The picker's buttons, which step one week back and forth.
      previous: "Előző hét",
      next: "Következő hét",
      // The picker's group, for a screen reader.
      picker: "Hét választása",
      // The grid's columns: the day with its date, its dishes by course, and
      // the link to the single-day form.
      columns: {
        day: "Nap",
        dishes: "Ételek",
        actions: "Műveletek",
      },
      // A weekday without a canteen day: no menu that day (ADR 0018 §4.2,
      // "Empty row").
      no_menu: "Nincs étlap",
      // The links to the single-day form: a new day with the date filled
      // in, and the form of an existing day.
      create: "Étlap felvétele",
      edit: "Szerkesztés",
      // The Saturday and Sunday days of the week, read-only (ADR 0018 §4.2).
      weekend: "Hétvégi napok",
      weekend_help:
        "Hétvégi tanítási napot a menzanap űrlapján lehet felvenni és szerkeszteni.",
      // What `canteen.week.edit` opens, for a screen reader: the day's date.
      edit_day: "%{date} étlapjának szerkesztése",
      create_day: "Étlap felvétele erre a napra: %{date}",
      // A week that the server refused or could not read: back to the week
      // that the page opens on.
      opening: "Ugrás a következő hétre",
      // The week editor's rule above its rows (ADR 0018 §4.2, §4.4): what a
      // row takes, what an empty row means, and what emptying a saved day's
      // row does. The server's refusals say the same at their row.
      help: "Egy napra 2 vagy 3 ételt válassz. Az üres sor azt jelenti, hogy aznap nincs étlap. Ha egy mentett nap sorát kiüríted, a mentés a lomtárba helyezi azt a napot.",
      // The week editor's keyboard: Tab from slot to slot, row by row, and
      // Enter on the highlighted dish (ADR 0018 §4.2, "Keyboard"); typing on
      // a slot, Delete and Backspace as
      // `src/resources/dishes/slot-keys.ts` has them (research: DECISIONS
      // R80 (D364)); and where the slot's course is switched.
      keyboard:
        "Billentyűzettel: a Tab mezőről mezőre lép, sorról sorra. Ha egy mezőben gépelni kezdesz, megnyílik a keresés; a nyilakkal léphetsz a találatok között, az Enter a kiemelt ételt választja ki. A Delete vagy a Backspace kiüríti a mezőt. A mező fogását a keresésnél állíthatod át.",
      // The notice of a week save that the server stored.
      saved: "A heti étlap mentve.",
      // What the week editor adds below `errors.record_changed` when the
      // server refused a save because a day of the week was saved, deleted
      // or entered elsewhere since the page read it (`409 record_changed`,
      // ADR 0018 §4.4, ADR 0064 §5): the week has no „Mentés így is”, the
      // page has read the week again and shows it as it is stored now.
      changed:
        "A hét egyik napját máshol mentették, törölték vagy vették fel. Most a hét mentett állapota látszik: vidd fel újra a módosításaidat.",
      // The question before a save that empties the row of a saved day
      // (ADR 0018 §4.4): it lists the affected dates, each as
      // `confirm_trash.day`, and moves those days to the trash only on
      // „Mentés és törlés”.
      confirm_trash: {
        title: "Kiürített napok törlése",
        content:
          "Ezeknek a napoknak a sorát kiürítetted. A mentés a lomtárba helyezi őket, ahonnan visszaállíthatók:",
        // One affected date: its day of the week and its date. The notice of a
        // refused row that was changed during the save names the day so too.
        day: "%{weekday}, %{date}",
        confirm: "Mentés és törlés",
      },
    },
    // The months' abbreviations of ADR 0021 §5's Hungarian dates, as the
    // week picker's label writes a day („okt. 26.”).
    months: {
      january: "jan.",
      february: "febr.",
      march: "márc.",
      april: "ápr.",
      may: "máj.",
      june: "jún.",
      july: "júl.",
      august: "aug.",
      september: "szept.",
      october: "okt.",
      november: "nov.",
      december: "dec.",
    },
  },
  // The media library screen (ADR 0015 §5).
  media: {
    tree: {
      label: "Mappák",
      toggle: "„%{name}” almappáinak megjelenítése vagy elrejtése",
      empty: "Nincs almappa",
      failed: "A mappák betöltése nem sikerült.",
    },
    new_folder: {
      open: "Új mappa",
      // `path` is the folder that gets the new one.
      description: "Az új mappa ide kerül: %{path}",
      name: "A mappa neve",
      submit: "Létrehozás",
      created: "A mappa elkészült.",
    },
    copy: {
      button: "URL másolása",
      // The button's name for a screen reader: every row has one.
      button_for: "URL másolása: %{name}",
      copied: "Az URL a vágólapra került.",
      // The browser refused the clipboard: the URL is there to copy by hand.
      failed: "A másolás nem sikerült. Másold ki innen: %{url}",
    },
    upload: {
      open: "Feltöltés",
      // The file input's name for a screen reader.
      input: "Feltöltendő fájlok",
      hint: "Fájlokat a Feltöltés gombbal tölthetsz fel, vagy húzd őket ide az oldalra.",
      drop: "Engedd el a fájlokat, és feltöltjük őket ebbe a mappába.",
      title: "Fájlok feltöltése",
      // `path` is the folder that gets the files.
      description: "A fájlok ide kerülnek: %{path}",
      // A refused or skipped file is done too.
      progress: "Kész: %{done} / %{total}",
      // ADR 0015 §6 names the two choices.
      exists: "Ebben a mappában már van „%{name}” nevű fájl.",
      // A replaced file goes to the media trash (ADR 0109 §1; research:
      // DECISIONS R42 (D191)).
      exists_hint:
        "Csere esetén az új fájl lép a régi helyére, ugyanazon az URL-en, a régi pedig a médiatár lomtárába kerül, ahonnan visszaállítható. Ha mindkettőt megtartod, az új fájl nevébe sorszám kerül.",
      replace: "Csere",
      keep_both: "Mindkettő megtartása",
      skip: "Kihagyás",
      cancel: "Megszakítás",
      // Where each file is.
      state: {
        waiting: "Várakozik",
        sending: "Feltöltés folyamatban…",
        asking: "Már van ilyen nevű fájl",
        stored: "Feltöltve",
        stored_as: "Feltöltve „%{name}” néven",
        skipped: "Kihagyva",
      },
      // `max` is a size with its unit („128 MB”).
      too_large: "A fájl túl nagy: legfeljebb %{max} lehet.",
      done: "%{smart_count} fájl feltöltve.",
    },
    // The dialog that picks a file, for the editor and the forms.
    picker: {
      title: "Választás a médiatárból",
      folder: "Mappa: %{path}",
      up: "Vissza a szülőmappába",
      empty: "Ebben a mappában nincs választható fájl.",
    },
    // „Átnevezés” of a row (ADR 0015 §5). `path` is the entry's path.
    rename: {
      open: "Átnevezés",
      // The button's name for a screen reader: every row has one.
      open_for: "Átnevezés: %{name}",
      description: "Ezt nevezed át: %{path}",
      name: "Az új név",
      // A file keeps its extension (`errors.media.extension_changed`).
      // `extension` is the old name's, with its dot.
      keeps_extension:
        "A kiterjesztés nem változhat: az új név is „%{extension}” végű legyen.",
      no_extension:
        "Ennek a fájlnak nincs kiterjesztése, ezért az új nevében sem lehet pont.",
      submit: "Átnevezés",
      // When something only links to the file: the press confirms the
      // warning.
      submit_anyway: "Átnevezés így is",
      done: "Az átnevezés megtörtént.",
    },
    // „Áthelyezés” of a row: the dialog browses the folders.
    move: {
      open: "Áthelyezés",
      open_for: "Áthelyezés: %{name}",
      description: "Ezt helyezed át: %{path}",
      // `path` is the folder that the dialog shows, where the entry goes.
      folder: "Ide kerül: %{path}",
      up: "Vissza a szülőmappába",
      empty: "Ebben a mappában nincs almappa.",
      // The folder shown is the entry's own.
      same_folder: "Most is ebben a mappában van. Válassz másik mappát!",
      submit: "Áthelyezés ide",
      submit_anyway: "Áthelyezés ide így is",
      done: "Az áthelyezés megtörtént.",
    },
    // The records that name the file, or a file of the folder, read when the
    // dialog opens (ADR 0015 §5). Release 1 rewrites no link, so the
    // warning says so; a Diáktoll issue and a partner banner that use the file
    // keep it (`blocked_…`).
    references: {
      loading: "Megnézzük, hol szerepel…",
      file: "Ez a fájl %{count} helyen szerepel.",
      folder: "A mappa fájljai %{count} helyen szerepelnek.",
      // These name the places that the server reads: of a notice only its
      // link, not its message (ADR 0015 §5).
      none_file:
        "Ez a fájl egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepel.",
      none_folder:
        "A mappa fájljai egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepelnek.",
      blocked_file:
        "Ezt a fájlt Diáktoll-szám vagy partnerbanner használja, ezért nem nevezhető át, nem helyezhető át és nem törölhető:",
      blocked_folder:
        "A mappa egyik fájlját Diáktoll-szám vagy partnerbanner használja, ezért a mappa nem nevezhető át, nem helyezhető át és nem törölhető:",
      blocked_hint:
        "Előbb válassz ott másik fájlt. Ha a lomtárban van, állítsd vissza, vagy töröld véglegesen.",
      // Under the records above that keep the file, those that only link to
      // it (research: DECISIONS R81 (D366)).
      linked_file:
        "Ezek csak hivatkoznak a fájlra, a műveletet nem akadályozzák:",
      linked_folder:
        "Ezek csak hivatkoznak a mappa fájljaira, a műveletet nem akadályozzák:",
      not_rewritten:
        "A hivatkozásokat a rendszer nem írja át: ezeken a helyeken a régi cím marad, amely ezután nem vezet sehova, amíg kézzel ki nem javítod.",
      failed:
        "Nem sikerült megnézni, hol szerepel. A hivatkozásokat a rendszer így sem írja át.",
      // One place; `title` is the record's title, a menu item's name, a
      // banner's alternative text or the start of a notice's message. An
      // issue's `date` is written as ADR 0021 §5 says, and a banner's `place`
      // is that of the banners' list, which shows none for one in the trash.
      // `banners` is one whose image is the file, `banner_links` one whose
      // „Link” field points at it; a banner may be both.
      diaktoll_issues: "Diáktoll-szám: %{date} „%{title}”",
      banners: "Partnerbanner: %{place}. „%{title}”",
      banners_unplaced: "Partnerbanner: „%{title}”",
      posts: "Bejegyzés: %{title}",
      pages: "Oldal: %{title}",
      menu_items: "Menüpont: %{title}",
      notices: "Értesítés: %{title}",
      banner_links: "Partnerbanner linkje: %{place}. „%{title}”",
      banner_links_unplaced: "Partnerbanner linkje: „%{title}”",
      events: "Esemény: %{title}",
      // `place` is one of the above.
      trashed: "%{place} (a lomtárban)",
    },
    // „Törlés” of a row and of the ticked rows (ADR 0111, ADR 0110): into
    // the media trash, a folder whole. The warning is `references`, and for
    // several entries the keys with `references` below.
    delete: {
      open: "Törlés",
      // The button's name for a screen reader: every row has one.
      open_for: "Törlés: %{name}",
      description: "Ezt törlöd: %{path}",
      description_many: "A kijelölt elemeket törlöd (%{count}).",
      consequence_file:
        "A fájl a médiatár lomtárába kerül, onnan visszaállítható. Amíg ott van, a címe nem működik.",
      consequence_folder:
        "A mappa a teljes tartalmával a médiatár lomtárába kerül, onnan egészben visszaállítható. Amíg ott van, a fájljainak címe nem működik.",
      consequence_many:
        "Az elemek a médiatár lomtárába kerülnek, a mappák a teljes tartalmukkal; onnan visszaállíthatók. Amíg ott vannak, a fájlok címe nem működik.",
      submit: "Törlés",
      // When something only links to an entry: the press confirms the
      // warning.
      submit_anyway: "Törlés így is",
      // The entries that stay; `records` is their places of `references`.
      kept: "Ezek a helyükön maradnak, mert Diáktoll-szám vagy partnerbanner használja őket:",
      kept_entry: "%{path} (%{records})",
      references:
        "Ezek bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben vagy partnerbanner linkjében szerepelnek, de ez nem akadálya a törlésnek:",
      // `path` is the entry's, `count` the number of its places.
      references_entry: "%{path}: %{count} helyen",
      references_none:
        "A kijelölt elemek egyetlen bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben, Diáktoll-számban és partnerbannerben sem szerepelnek.",
      references_failed:
        "Nem sikerült minden elemről megnézni, hol szerepel. A hivatkozásokat a rendszer így sem írja át.",
      // One delete takes at most `max` paths (`MAX_STEP_RECORDS`).
      too_many:
        "Egyszerre legfeljebb %{max} elem törölhető. Szűkítsd a kijelölést!",
    },
    // The media trash's screen, „Lomtár” (ADR 0111); its steps are those of
    // `trash`.
    trash: {
      title: "A médiatár lomtára",
      back: "Vissza a médiatárba",
      empty: "A médiatár lomtára üres.",
    },
  },
  // The trash of every resource (ADR 0011 §3, §6, §8). `name` is the list's
  // filter, `deleted_at` and `deleted_by` the columns that it adds. The keys
  // with `_many`, `refused`, `record` and `refusal` are for the steps that
  // take several records: the global trash's, and those of a list's selected
  // rows (ADR 0056).
  trash: {
    name: "Lomtár",
    deleted_at: "Törölve",
    deleted_by: "Törölte",
    // `type` is the name of the record's resource, as in „Címke: Sport”.
    record: "%{type}: %{name}",
    // One refused record, with the message of its `errors.<code>`.
    refusal: "%{record} – %{reason}",
    delete: {
      question: "Törlöd ezt: „%{name}”?",
      consequence: "Az elem a lomtárba kerül, onnan visszaállítható.",
      done: "A lomtárba került: „%{name}”.",
      question_many: "Törlöd a kijelölt elemeket (%{count})?",
      consequence_many:
        "Az elemek a lomtárba kerülnek, onnan visszaállíthatók.",
      done_many: "%{count} elem a lomtárba került.",
      refused: "Nem sikerült törölni:",
      // An account's delete keeps ADR 0011 §8's sentence and adds what more
      // it does: it also ends the account's sessions, as its deactivation
      // does. It says nothing of a sign-in after the restore, which brings
      // back the account's earlier active flag but not its sessions
      // (ADR 0006 §7): an account deactivated before its delete still cannot
      // sign in once restored.
      account_consequence:
        "Az elem a lomtárba kerül, onnan visszaállítható. A lomtárban lévő fiókkal nem lehet bejelentkezni, és minden eszközön kijelentkeztetjük.",
      account_consequence_many:
        "Az elemek a lomtárba kerülnek, onnan visszaállíthatók. A lomtárban lévő fiókokkal nem lehet bejelentkezni, és minden eszközön kijelentkeztetjük őket.",
      // A label's delete warns first with how many live posts use it
      // (LBL-04, ADR 0011 §3), and that of several selected labels with how
      // many use at least one of them, each post once (ADR 0056 §4 keeps the
      // warning): the posts keep the labels until their purge. Hungarian
      // keeps the noun singular after a numeral, so one form serves every
      // number, 0 included.
      label_usage: "Ezt a címkét %{count} élő bejegyzés használja.",
      label_usage_many: "A kijelölt címkéket %{count} élő bejegyzés használja.",
      label_usage_failed:
        "Nem sikerült lekérdezni, hány élő bejegyzés használja ezt a címkét.",
      label_usage_failed_many:
        "Nem sikerült lekérdezni, hány élő bejegyzés használja a kijelölt címkéket.",
    },
    restore: {
      action: "Visszaállítás",
      done: "Visszaállítva: „%{name}”.",
      done_many: "%{count} elem visszaállítva.",
      refused: "Nem sikerült visszaállítani:",
    },
    purge: {
      action: "Végleges törlés",
      question: "Végleg törlöd ezt: „%{name}”?",
      consequence:
        "Az elem a korábbi változataival együtt törlődik. Ezt nem lehet visszavonni.",
      done: "Véglegesen törölve: „%{name}”.",
      question_many: "Végleg törlöd a kijelölt elemeket (%{count})?",
      consequence_many:
        "Az elemek a korábbi változataikkal együtt törlődnek. Ezt nem lehet visszavonni.",
      done_many: "%{count} elem véglegesen törölve.",
      refused: "Nem sikerült véglegesen törölni:",
      // An item of the media trash has no earlier versions, and the links to
      // it stay as they are, while a Diáktoll issue or a partner banner that
      // uses it keeps it (ADR 0111 §4).
      media_consequence:
        "Az elem (mappa esetén a teljes tartalmával) végleg törlődik a tárhelyről, kivéve, ha Diáktoll-szám vagy partnerbanner használja. A rá mutató hivatkozások (bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben vagy partnerbanner linkjében) nem változnak. Ezt nem lehet visszavonni.",
      media_consequence_many:
        "Az elemek (a mappák a teljes tartalmukkal) végleg törlődnek a tárhelyről, kivéve azokat, amelyeket Diáktoll-szám vagy partnerbanner használ. A rájuk mutató hivatkozások (bejegyzésben, oldalon, menüpontban, értesítés linkjében, eseményben vagy partnerbanner linkjében) nem változnak. Ezt nem lehet visszavonni.",
      // An account's permanent delete is its anonymisation (ADR 0011 §6): the
      // row stays, named by its id, so that what the account did keeps its
      // author; the person's data, the account's own earlier versions and
      // the address of its sign-ins go. `id` is the account's.
      account_consequence:
        "A fiók „Törölt felhasználó #%{id}” néven marad meg: törlődik az e-mail-címe, a jelszava, a kétlépcsős azonosítása, a szerepkörei, az egyéni jogosultságai és a korábbi változatai, a bejelentkezéseinél pedig az IP-cím. Amit a fiókkal végeztek, az előzményekben megmarad. Ezt nem lehet visszavonni.",
      account_consequence_many:
        "A fiókok „Törölt felhasználó” néven, a sorszámukkal maradnak meg: törlődik az e-mail-címük, a jelszavuk, a kétlépcsős azonosításuk, a szerepköreik, az egyéni jogosultságaik és a korábbi változataik, a bejelentkezéseiknél pedig az IP-cím. Amit a fiókokkal végeztek, az előzményekben megmarad. Ezt nem lehet visszavonni.",
      // Beside `consequence_many`, when the selected records of the global
      // trash hold accounts and records of other types.
      accounts_among:
        "A kijelölt fiókok nem törlődnek, hanem „Törölt felhasználó” néven, a sorszámukkal, személyes adatok nélkül maradnak meg.",
    },
    // The accounts' deactivation and activation (ADR 0006 §7): no trash steps,
    // but asked and reported as they are.
    deactivate: {
      action: "Deaktiválás",
      question: "Deaktiválod ezt a fiókot: „%{name}”?",
      consequence:
        "A fiókkal az újbóli aktiválásig nem lehet bejelentkezni, és minden eszközön kijelentkeztetjük.",
      done: "Deaktiválva: „%{name}”.",
      question_many: "Deaktiválod a kijelölt aktív fiókokat (%{count})?",
      consequence_many:
        "A fiókokkal az újbóli aktiválásig nem lehet bejelentkezni, és minden eszközön kijelentkeztetjük őket.",
      done_many: "%{count} fiók deaktiválva.",
      refused: "Nem sikerült deaktiválni:",
    },
    activate: {
      action: "Aktiválás",
      done: "Aktiválva: „%{name}”.",
    },
  },
  // The history panel of every edit page (ADR 0011 §8, ADR 0021 §6).
  history: {
    title: "Előzmények",
    failed: "Az előzmények betöltése nem sikerült.",
    revisions: "Változatok",
    revision: "%{number}. változat",
    no_revisions: "Ennek az elemnek még nincs mentett változata.",
    only_one: "Még csak egy változat van, ezért nincs mit összehasonlítani.",
    older_revisions: "Korábbi változatok betöltése",
    columns: {
      revision: "Változat",
      time: "Időpont",
      actor: "Ki",
      reason: "Miért készült",
      field: "Mező",
      changed: "Módosult",
      action: "Művelet",
    },
    // Why a revision was written. The old site's own text is the only kind
    // that no check has seen (editor.md §12.3). `import` is also the reason of
    // the release-1 seed's records, which were in the old site's code and never
    // in its admin (ADR 0142 §3), so its text names the site.
    reason: {
      create: "Létrehozás",
      update: "Módosítás",
      revert: "Visszaállítás egy korábbi változatra",
      import: "Importálás a régi honlapról",
      import_original: "A régi adminban tárolt eredeti (nem ellenőrzött)",
    } satisfies Record<RevisionReason, string>,
    compare: {
      title: "Összehasonlítás",
      // The two radio columns; each button's name says which revision it
      // picks.
      before: "Előtte",
      after: "Utána",
      pick_before: "Előtte: %{number}. változat",
      pick_after: "Utána: %{number}. változat",
      changed: "módosult",
      // Only what the comparison shows. A rich-text body is compared by the
      // server's display copies (editor.md §12.4), and two versions whose
      // copies are equal may still differ in what is stored, as an imported
      // body and the old admin's original of it do. So the text does not say
      // that the two versions are the same.
      same: "Az itt látható mezők a két változatban megegyeznek.",
      // Heard, not seen, when another pair is on the screen. `fields` are the
      // labels of the changed fields.
      shown:
        "%{before}. és %{after}. változat összehasonlítva. Módosult: %{fields}.",
      shown_same: "%{before}. és %{after}. változat összehasonlítva.",
      empty: "üres",
      // A rich-text field whose stored body the server refused, and so sent
      // as `""` (D97) with the reason, in the words of `editor.refused.*`:
      // not an empty body (research: DECISIONS R70 (D327)).
      refused: "a változat tárolt tartalma nem jeleníthető meg (%{reason})",
    },
    // Two versions of a rich-text body (editor.md §12.3). The sites and the
    // widths have the names of the body editor's preview (`editor.preview.*`).
    body: {
      views: "A tartalom összehasonlításának nézetei",
      rendered: "Megjelenés",
      text: "Szöveg",
      source: "HTML-forrás",
      // The name of a version's frame: the field's label, the version's
      // number and the site that it is shown as.
      frame: "%{field}, %{number}. változat: %{site}",
      inert:
        "A hivatkozások itt nem nyílnak meg, a videók és a Padletek helyén szürke doboz áll, és a betűtípus eltérhet a honlapétól.",
      // Only what is shown here, as `history.compare.same` says it: what is
      // stored may still differ.
      same: "A tartalom itt látható alakja a két változatban megegyezik.",
      both: "%{before}. és %{after}. változat",
      // Of an `import_original` revision, whose display copy is what the
      // import makes of the stored original. The import's own revision, the
      // next one, has the same copy, and this says why there are two.
      converted:
        "%{number}. változat: itt az importáláskor átalakított tartalom látszik, nem a régi adminban tárolt eredeti. Az eredeti a „Változatok” táblázatban, a változat sorában tölthető le.",
      // A version that has no body at all, as a post's first one.
      missing: "Ehhez a változathoz nem tartozik tartalom.",
      empty: "A tartalom ebben a változatban üres.",
      // The site's own steps failed on the body, or gave a link that no
      // cleaning takes the address off (`preview-document.ts`).
      failed:
        "Ezt a változatot ennek a honlapnak a megjelenésével nem sikerült megmutatni.",
      legend:
        "Ami kikerült, az áthúzva és − jellel, ami bekerült, az aláhúzva és + jellel látszik.",
      // Beside the legend, when a comparison has such a sign: it stands for
      // white space that changed, and is not in the body (`diff-rows.ts`).
      signs:
        "A módosult szóközt és sorvéget jel mutatja: · szóköz, ° nem törhető szóköz, ¶ sorvége.",
      // Heard before a changed part, not seen.
      removed: "kikerült:",
      added: "bekerült:",
      // The only difference is one that a text does not show.
      text_same:
        "A két változat szövege megegyezik. Ami eltér, például formázás, kép vagy hivatkozás, azt a „HTML-forrás” nézet mutatja.",
      source_same: "A két változat HTML-forrása csak szóközökben tér el.",
      // The limit of the comparison's work was reached (`text-diff.ts`).
      lines_only:
        "A változás túl nagy ahhoz, hogy minden szó össze legyen hasonlítva, ezért egyes sorok egészben látszanak kikerültnek és bekerültnek.",
      not_compared:
        "A két változat túl hosszú, és túl sok helyen tér el, ezért nem készült összehasonlítás. A „Megjelenés” nézetben egymás mellett megnézhetők.",
      // One of the bodies has too many elements to be written as lines
      // (`MAX_ELEMENTS`), however little the two differ.
      too_long:
        "A tartalom túl hosszú, ezért nem készült összehasonlítás. A két változat a „Megjelenés” nézetben egymás mellett megnézhető.",
      // Lines without a change that are left out between two changes.
      unchanged: "%{smart_count} változatlan sor",
      more: "További sorok megjelenítése (még %{count})",
    },
    // The body of an `import_original` revision as the old admin had stored
    // it, as a file (editor.md §12.3): the one version that no sanitiser has
    // seen, which the link says.
    original: {
      download: "Eredeti tartalom letöltése (nem ellenőrzött)",
      // The link's name, which also says which revision it belongs to.
      download_for:
        "Eredeti tartalom letöltése (nem ellenőrzött): %{number}. változat",
    },
    // Loading an earlier revision into the edit form (ADR 0011 §4, "Revert").
    // Nothing is stored until the form is saved, which the notice says.
    revert: {
      action: "Visszaállítás erre a változatra",
      // The button's name, which also says which revision it loads.
      action_for: "Visszaállítás erre a változatra: %{number}. változat",
      loaded:
        "Betöltve az űrlapba: %{number}. változat. Még semmi sem változott: a visszaállításhoz mentsd el az űrlapot!",
      // The labels of the fields whose stored value named something that is
      // gone for good.
      dropped:
        "Az azóta véglegesen törölt elemek kimaradtak. Érintett mezők: %{fields}.",
      // The labels of the fields that a revert leaves as the form holds them
      // (ADR 0063: a post's „Közzétéve” and „Kiemelt”), where the revision
      // had another value; `smart_count` is how many. It only states the
      // fact: a writer sees both switches read only, so a request to set
      // them would ask for what the reader may not do.
      kept: "Ez a mező a betöltött változatban másként állt, de a mostani értéke maradt: %{fields}. |||| Ezek a mezők a betöltött változatban másként álltak, de a mostani értékük maradt: %{fields}.",
      undo: "Betöltés visszavonása",
      // The question before a revision whose rich-text body the server
      // refused, and so sent as `""`, is loaded into the form (research:
      // DECISIONS R70 (D327)): `number` is the revision's, `reasons` the
      // words of `editor.refused.*`, separated by commas. Cancelling loads
      // nothing. It is the one warning before the save: once confirmed, the
      // body editor does not ask `editor.empty_copy.*` about that body.
      refused: {
        title: "A tartalom nem jeleníthető meg: %{number}. változat",
        body: "A szerver nem tudta biztonságosan beolvasni ennek a változatnak a tárolt tartalmát (%{reasons}), ezért betöltéskor a tartalom üres lenne. Ha így elmented, a jelenlegi tartalom helyére üres tartalom kerül; a változat tárolt tartalmát csak a honlap üzemeltetője tudja visszahozni. A „Betöltés visszavonása” a betöltés után is visszahozza a jelenlegi tartalmat.",
        confirm: "Betöltés üres tartalommal",
      },
    },
    actor: {
      system: "Rendszer",
      import: "Importálás",
      inactive: "Inaktív",
    },
  },
  // The activity entries (ADR 0011 §5): in the history panel those of one
  // record, on the „Tevékenységnapló” screen all of them.
  activity: {
    title: "Tevékenységnapló",
    none: "Ehhez az elemhez nincs bejegyzés a tevékenységnaplóban.",
    older: "Korábbi tevékenységek betöltése",
    // A choice of the actor filter, as „Inaktív” marks the name in a list.
    inactive_actor: "%{name} (inaktív)",
    // The paths of a media file that was renamed or moved.
    moved: "%{from} → %{to}",
    // Where a menu item's move to another parent took it (ADR 0098;
    // research: DECISIONS R63 (D285)): each side a menücsoport's name, `#12`
    // for one whose name is not known, or `top_level` for the top of the
    // menu, lower-case in the middle of the line.
    parent_change: "Áthelyezve: %{from} → %{to}",
    top_level: "felső szint",
    action: {
      create: "Létrehozás",
      update: "Módosítás",
      revert: "Visszaállítás egy korábbi változatra",
      delete: "Lomtárba helyezés",
      restore: "Visszaállítás a lomtárból",
      purge: "Végleges törlés",
      publish: "Közzététel",
      unpublish: "Közzététel visszavonása",
      reorder: "Átrendezés",
      preview_link_regenerated: "Új előnézeti link",
      import: "Importálás",
      login: "Bejelentkezés",
      login_failed: "Sikertelen bejelentkezés",
      logout: "Kijelentkezés",
      password_changed: "Jelszó módosítása",
      reset_link_issued: "Új jelszó beállítására szolgáló link kiadása",
      temporary_password_issued: "Ideiglenes jelszó kiadása",
      totp_enabled: "Kétlépcsős azonosítás bekapcsolása",
      totp_disabled: "Kétlépcsős azonosítás kikapcsolása",
      totp_reset: "Kétlépcsős azonosítás alaphelyzetbe állítása",
      recovery_code_used: "Helyreállító kód használata",
      recovery_codes_regenerated: "Új helyreállító kódok",
      account_locked: "Bejelentkezési zárolás",
      account_unlocked: "Bejelentkezési zárolás feloldása",
      user_activated: "Aktiválás",
      user_deactivated: "Deaktiválás",
      roles_changed: "Szerepkörök módosítása",
      grants_changed: "Egyéni jogosultságok módosítása",
      media_folder_create: "Mappa létrehozása",
      media_upload: "Fájl feltöltése",
      media_rename: "Fájl vagy mappa átnevezése",
      media_move: "Fájl vagy mappa áthelyezése",
      // A delete, a restore and a purge take a folder too, as a rename and a
      // move do (research: DECISIONS R68 (D317) for those two labels).
      media_delete: "Fájl vagy mappa lomtárba helyezése",
      media_restore: "Fájl vagy mappa visszaállítása a lomtárból",
      media_purge: "Fájl vagy mappa végleges törlése",
    } satisfies Record<ActivityAction, string>,
  },
  dashboard: {
    welcome: "Üdv a Verseghy-adminban!",
    // For every account, also for one that sees no figure below it.
    intro: "A menüben azt találod, amihez jogosultságod van.",
    // Under the figures that the server keeps for a few minutes.
    age: "Az adatok néhány percesek is lehetnek.",
    // What a table or a column counts: today and the days before it,
    // `smart_count` in all.
    last_days: "Utolsó %{smart_count} nap",
    // The drafts that wait for somebody who may publish them.
    drafts: {
      title: "Közzétételre váró piszkozatok",
      count: "%{smart_count} piszkozat, a legrégebbi elöl",
      none: "Most egy piszkozat sem vár közzétételre.",
      created: "Létrehozva: %{date}",
      // `created` is the text above.
      author_and_created: "%{author} · %{created}",
      all: "Az összes piszkozat",
    },
    // The weekdays without a canteen day among the next fourteen days. `from`
    // and `through` are the first and the last of these days. The words are
    // the week view's („Nincs étlap”) and say nothing about right or wrong,
    // because backend3 does not know the school holidays.
    canteen: {
      title: "Hétköznapok étlap nélkül",
      missing: "%{smart_count} hétköznapon nincs étlap (%{from} – %{through}).",
      none: "Minden hétköznapra van étlap (%{from} – %{through}).",
      holidays:
        "A tanítási szünet napjai is itt vannak, mert az admin nem tudja, mikor van szünet.",
      // The link to the week view: the ISO year and the week's number.
      week: "%{year}. %{week}. hét",
      // A missing day: `enums.weekday` and the week view's short day.
      day: "%{weekday}, %{date}",
    },
    // The posts and the pages that the public API is asked for most. Always
    // „API-olvasások”, never visitors (ADR 0019 §6); `meaning` says why.
    // `smart_count` of `none` is the number of days, as in `last_days`.
    reads: {
      posts: "Legolvasottabb bejegyzések",
      pages: "Legolvasottabb oldalak",
      meaning:
        "API-olvasások: egy megnyitás többször is számíthat, és a keresőrobotok is olvasnak, ezért a számok csak egymáshoz mérve mondanak valamit, a látogatók számát nem mutatják.",
      post: "Bejegyzés",
      page: "Oldal",
      count: "API-olvasások",
      none: "Az utolsó %{smart_count} napban nem volt API-olvasás.",
    },
    // How often each person changed the site's content, for administrators
    // only. `meaning` says what counts (`src/domain/dashboard.rs`, "What an
    // edit is"); `smart_count` of `none` is the number of days.
    edits: {
      title: "Szerkesztések",
      meaning:
        "Egy mentés vagy más művelet egy szerkesztés, a vele együtt feltöltött képek nem számítanak külön. A bejelentkezés, a felhasználók kezelése és a médiatár használata nem számít bele.",
      by_user: "Felhasználónként",
      user: "Felhasználó",
      none: "Az utolsó %{smart_count} napban nem volt szerkesztés.",
      other_users: "És még %{smart_count} felhasználó",
    },
    // The published posts, counted. `smart_count` of `window` and `none` is
    // the number of months, the current one included.
    posts: {
      title: "Közzétett bejegyzések",
      window: "Az utolsó %{smart_count} hónapban, a bejegyzések dátuma szerint",
      none: "Az utolsó %{smart_count} hónapban nem volt közzétett bejegyzés.",
      count: "Bejegyzések száma",
      month: "Hónap",
      label: "Címke",
      by_month: "Havonta",
      by_author: "Szerzőnként",
      by_label: "Címkénként",
      no_labels: "Ezeken a bejegyzéseken nincs címke.",
      // How many more have a post beside the ones that the table names.
      other_authors: "És még %{smart_count} szerző",
      other_labels: "És még %{smart_count} címke",
    },
    // What the uploaded files take, measured once a day. `size` is a size of
    // the media library, as „1,7 GB”, and `files` a written number of files,
    // as „12 345”.
    media: {
      title: "A feltöltött fájlok mérete",
      total: "Összesen %{size}, %{files} fájl",
      measured: "Mérés: %{date}",
      not_measured:
        "Még nincs adat. A szerver naponta egyszer méri meg a fájlokat.",
      failed:
        "A legutóbbi mérés (%{date}) nem sikerült, ezért az adatok régebbiek.",
      // No earlier measurement has succeeded either.
      failed_without_figures:
        "Még nincs adat, mert a legutóbbi mérés (%{date}) nem sikerült. A szerver naponta egyszer méri meg a fájlokat.",
      by_folder: "Mappánként",
      folder: "Mappa",
      size: "Méret",
      files: "Fájlok száma",
      file_count: "%{files} fájl",
      // The folders that the admin itself writes, by their names on the
      // volume; any other shows its own name.
      folders: {
        uploads: "Médiatár",
        posts_images: "Bejegyzések képei",
        colleagues_images: "Munkatársak képei",
        authors_images: "Szerzők képei",
      },
      // The files that lie in no folder, such as the sitemap.
      root: "Mappán kívüli fájlok",
      other_folders: "És még %{smart_count} mappa",
    },
  },
  // The sign-in screens and the sign-out of ADR 0006 (ADR 0021 §2's `auth.*`
  // row). A wrong address or password shows `errors.invalid_credentials`, the
  // one generic message of every failed sign-in (ADR 0006 §4).
  auth: {
    sign_in: {
      title: "Bejelentkezés",
      intro: "Jelentkezz be a szerkesztőfelület használatához.",
      email: "E-mail-cím",
      password: "Jelszó",
      submit: "Bejelentkezés",
      // A network failure, or an answer without a readable error envelope
      // (a server error without one, a proxy's page, an unknown step).
      failed: "A bejelentkezés most nem sikerült. Próbáld újra később!",
      // The code step of an account with two-factor on (ADR 0006 §4): the
      // password was right, and no session is open until the code is.
      totp_title: "Kétlépcsős azonosítás",
      totp_intro:
        "Írd be a hitelesítő alkalmazásod által most mutatott hatjegyű kódot.",
      totp_back: "Vissza",
      // The code step with a recovery code in place of the app's code
      // (ADR 0006 §4, §6).
      recovery_intro:
        "Írd be az egyik helyreállító kódodat. Mindegyik kód csak egyszer használható.",
      // `401 unauthorized` at the code step: its five minutes are over, or
      // the account changed since the password step.
      totp_expired:
        "Lejárt a kód megadására szánt idő, vagy közben megváltozott a fiók. Jelentkezz be újra a jelszavaddal!",
    },
    // The user menu's „Kijelentkezés” (`ra.auth.logout`), which ends every
    // session of the account on the server (ADR 0006 §2).
    sign_out: {
      // The server did not confirm the sign-out (a network failure, a
      // server error without an envelope): the session still holds, so the
      // user stays signed in and is told so.
      failed:
        "A kijelentkezés nem sikerült, továbbra is be vagy jelentkezve. Próbáld újra!",
    },
    // The in-place sign-in that opens over the page when the session has
    // ended (ADR 0006, "Follow-up work"); its inputs and its submit button
    // reuse the `auth.sign_in.*` labels.
    session_expired: {
      title: "Lejárt a munkamenet",
      intro:
        "Jelentkezz be újra a jelszavaddal. Az oldal nyitva marad: amit beírtál, megmarad, és a félbemaradt művelet a bejelentkezés után folytatódik.",
      leave_notice:
        "Ha kilépsz, a bejelentkezési oldalra jutsz, és a nem mentett módosítások elvesznek.",
      leave: "Kilépés",
    },
    // The own account's page, from the user menu (ADR 0006 §7). The password
    // input and its wrong password reuse `auth.change_password.*`.
    account: {
      title: "Fiókom",
      name: "Név",
      email: "E-mail-cím",
      password_hint:
        "Új e-mail-címhez a jelenlegi jelszavadat is meg kell adnod.",
      saved: "A fiókod adatait elmentettük.",
      // No answer, or one without a readable envelope: the server may have
      // saved the account all the same.
      failed:
        "Nem tudjuk, sikerült-e a mentés. Frissítsd az oldalt, és nézd meg, hogy az új adatok látszanak-e!",
    },
    // Two-factor sign-in on the same page (ADR 0006 §6): a set-up with a QR
    // code or a typed key, the password and one code to turn it on
    // (ADR 0069), and the password and a code to turn it off.
    two_factor: {
      title: "Kétlépcsős azonosítás",
      on: "A kétlépcsős azonosítás be van kapcsolva: a jelszavad mellett a hitelesítő alkalmazásod hatjegyű kódjával jelentkezel be.",
      off: "A kétlépcsős azonosítás ki van kapcsolva. Bekapcsolása után a jelszavad mellett a telefonodon futó hitelesítő alkalmazás hatjegyű kódja is kell a bejelentkezéshez.",
      start: "Bekapcsolás",
      scan: "Olvasd be a QR-kódot a hitelesítő alkalmazással, vagy írd be kézzel a kulcsot. A kulcsot csak most mutatjuk meg.",
      qr: "QR-kód a hitelesítő alkalmazásnak",
      secret: "Kulcs",
      code: "Hatjegyű kód",
      code_hint: "Az a kód, amelyet a hitelesítő alkalmazás most mutat.",
      // The set-up asks for the password too (ADR 0069), as the turn-off.
      confirm_intro:
        "A bekapcsoláshoz add meg a jelszavadat és a hitelesítő alkalmazás által most mutatott kódot.",
      confirm: "Megerősítés",
      cancel: "Mégse",
      enabled:
        "Bekapcsoltad a kétlépcsős azonosítást. A többi eszközön és böngészőben újra be kell jelentkezned.",
      disable_intro:
        "A kikapcsoláshoz add meg a jelszavadat és a hitelesítő alkalmazás által most mutatott kódot.",
      disable_recovery_intro:
        "A kikapcsoláshoz add meg a jelszavadat és az egyik helyreállító kódodat.",
      disable: "Kikapcsolás",
      disabled:
        "Kikapcsoltad a kétlépcsős azonosítást. A többi eszközön és böngészőben újra be kell jelentkezned.",
      // The `401 invalid_credentials` at `code` of a turn-off and of the
      // sign-in's code step (`POST /auth/totp`): a wrong code, or one whose
      // 30 seconds were used already (ADR 0006 §6, "Replay").
      code_wrong:
        "A kód hibás, vagy már felhasználtad. Írd be a hitelesítő alkalmazás következő kódját!",
      // The recovery codes, „Helyreállító kódok” (ADR 0006 §6): ten codes
      // that each stand in for the app's code once, at the sign-in and to
      // turn two-factor off.
      recovery_code: "Helyreállító kód",
      recovery_code_hint:
        "Tíz betű és számjegy, ahogy leírtad; a kötőjel elhagyható.",
      use_recovery_code: "Helyreállító kódot használok",
      use_app_code: "A hitelesítő alkalmazás kódját használom",
      // The `401 invalid_credentials` at `recovery_code`: none of the
      // account's unused codes.
      recovery_code_wrong: "A helyreállító kód hibás, vagy már felhasználtad.",
      recovery_codes_title: "Helyreállító kódok",
      recovery_codes_intro:
        "Ha nem éred el a hitelesítő alkalmazást, egy helyreállító kóddal is bejelentkezhetsz. Mindegyik kód csak egyszer használható.",
      // Shown once, with a new set; the server keeps only their hashes.
      codes_shown:
        "Írd le vagy nyomtasd ki ezeket a kódokat, és őrizd őket biztonságos helyen. Ha nem éred el a hitelesítő alkalmazást, mindegyikkel egyszer bejelentkezhetsz. A kódokat csak most mutatjuk meg.",
      codes_saved: "Elmentettem a kódokat",
      regenerate: "Új helyreállító kódok",
      regenerate_intro:
        "Az új kódokhoz add meg a jelszavadat és a hitelesítő alkalmazás által most mutatott kódot. A régi kódok ezzel érvénytelenné válnak.",
      regenerate_submit: "Új kódok kérése",
      // A new set ends no session: ADR 0006 §2 names only turning
      // two-factor on and off among the events that end every session.
      regenerated:
        "Új helyreállító kódokat kaptál; a régiek már nem érvényesek.",
      // No answer, or one without the new codes: the old set may be void
      // all the same.
      regenerate_failed:
        "Nem tudjuk, sikerült-e az új kódok kérése. Kérj új kódokat még egyszer, mert lehet, hogy a régiek már nem érvényesek!",
      // No answer, or one without a readable envelope: a turn-on or turn-off
      // may have happened all the same.
      failed:
        "Nem tudjuk, sikerült-e a művelet. Frissítsd az oldalt, és nézd meg, be van-e kapcsolva a kétlépcsős azonosítás!",
    },
    // The own password change, from the user menu (ADR 0006 §6), and the
    // forced one, which replaces every page (§4).
    change_password: {
      title: "Jelszó módosítása",
      intro:
        "A módosítás után a többi eszközön és böngészőben újra be kell jelentkezned, már az új jelszóval.",
      forced_intro:
        "A folytatáshoz új jelszót kell megadnod. Jelenlegi jelszóként azt írd be, amellyel most bejelentkeztél.",
      current: "Jelenlegi jelszó",
      new: "Új jelszó",
      new_hint:
        "%{min}–%{max} karakter; szóköz és ékezetes betű is lehet benne.",
      repeat: "Új jelszó még egyszer",
      mismatch: "A két új jelszó nem egyezik.",
      submit: "Jelszó módosítása",
      // The `401 invalid_credentials` at the current password. The session
      // holds, so `errors.invalid_credentials`, about a sign-in, is wrong
      // here.
      current_wrong: "A jelenlegi jelszó hibás.",
      changed: "A jelszavad megváltozott.",
      // No answer, or one without a readable envelope: the server may have
      // changed the password all the same.
      failed:
        "Nem tudjuk, sikerült-e a módosítás. Próbáld újra! Ha a jelenlegi jelszavadat már nem fogadjuk el, az új jelszó érvényes.",
    },
    // The page of a one-time reset link (ADR 0006 §5). Its inputs reuse
    // `auth.change_password.*`, and its link to the sign-in page
    // `auth.sign_in.submit`.
    reset_password: {
      title: "Jelszó visszaállítása",
      intro:
        "Adj meg új jelszót a fiókodhoz! Ezután minden eszközön újra be kell jelentkezned, már az új jelszóval.",
      submit: "Új jelszó beállítása",
      done: "Az új jelszavad érvényes. Most már bejelentkezhetsz vele.",
      // No answer, or one without a readable envelope: the server may have
      // set the password all the same, and the link works only once.
      failed:
        "Nem tudjuk, sikerült-e beállítani az új jelszót. Próbálj meg bejelentkezni vele! Ha nem megy, nyisd meg újra a linket.",
    },
  },
  // The development-only clipboard recorder (editor.md §13.1). Its route is
  // left out of the default build (src/recorder/recorder-flag.ts); these
  // strings stay, because this file is one module.
  recorder: {
    title: "Vágólap-rögzítő",
    dev_only:
      "Fejlesztői eszköz a beillesztési tesztekhez: az éles admin nem tartalmazza.",
    intro:
      "Másold ki a tartalmat (például Wordből vagy Excelből), kattints a beillesztési mezőbe, és illeszd be a Ctrl+V billentyűkkel. A rögzítő egy JSON-fájlba menti a vágólap típusait, a HTML- és a szöveges tartalmat, valamint a fájlok típusát és méretét, majd letölti a fájlt. RTF-et és fájltartalmat nem ment.",
    synthetic:
      "Csak erre a célra írt, kitalált tartalmú dokumentumot rögzíts, valódi iskolai dokumentumot vagy személyes adatot soha.",
    scrub_notice:
      "A felhasználói mappák nevét (például C:\\Users\\… vagy /Users/…) a rögzítő kitakarja, a dokumentumban szereplő neveket viszont nem: a fájlt nézd át, mielőtt a tesztek közé kerül.",
    paste_area: "Beillesztési mező",
    paste_hint:
      "Kattints a lenti mezőbe, és illeszd be a vágólap tartalmát (Ctrl+V).",
    no_clipboard:
      "A böngésző nem adta át a vágólap tartalmát. Illeszd be újra a Ctrl+V billentyűkkel.",
    saved:
      "Letöltve: %{file}. Típusok: %{types}. Kitakart mappanevek: %{scrubbed}.",
  },
  // The rich-text editor (ADR 0013, editor.md §4.3 rows 8-11): the image's
  // controls in the editor, the YouTube and Padlet insert dialogs, and the
  // paste extension's notices.
  editor: {
    image: {
      // editor.md §4.3 row 8 names the badge's text.
      alt_missing: "Alt szöveg hiányzik",
      // The image's number beside it, which the refusals name it by: the
      // server's `errors.image_alt_missing` and the editor's two below,
      // which start with the same words.
      number: "%{number}. kép",
      alt_required:
        "A(z) %{numbers} képnek nincs alternatív szövege. Írd meg az „Alt szöveg hiányzik” gombbal, és utána ments!",
      // For a body with more such images than the refusal names.
      alt_required_more:
        "A(z) %{numbers} és még %{count} képnek nincs alternatív szövege. Írd meg az „Alt szöveg hiányzik” gombbal, és utána ments!",
      alt_edit: "Alternatív szöveg",
      alt_title: "A kép alternatív szövege",
      alt_description:
        "Írd le röviden, mi látható a képen. A képernyőolvasók ezt olvassák fel, és ez jelenik meg, ha a kép nem töltődik be.",
      alt_label: "Alternatív szöveg",
      sizes: "Képméret",
      size_preset: "%{width} px",
      // The dialog of the toolbar's image button (editor.md §5.4) with its
      // two tabs, and the placeholder of an upload in the text.
      dialog_title: "Kép beszúrása",
      tab_upload: "Feltöltés",
      tab_library: "Médiatár",
      upload_hint:
        "JPEG, PNG, GIF vagy WebP kép. A médiatárba kerül, ahol később is megtalálod.",
      choose_file: "Kép kiválasztása",
      after_first_save: "Képfeltöltés az első mentés után lehetséges.",
      // Refuses a file dropped by an account that is not offered the image
      // button either.
      no_permission:
        "Képet csak „Médiatár kezelése” jogosultsággal lehet feltölteni.",
      uploading: "Feltöltés folyamatban…",
      upload_cancel: "Feltöltés megszakítása",
      upload_remove: "Eltávolítás",
      upload_failed: "A kép feltöltése nem sikerült.",
      upload_cancelled:
        "A kép feltöltése megszakadt. Ha mégis szükség van rá, töltsd fel újra!",
      // Refuses the save while a file is on its way.
      upload_running:
        "Egy kép feltöltése még tart. Várd meg, amíg befejeződik, vagy szakítsd meg, és utána ments!",
    },
    youtube: {
      title: "YouTube-videó beillesztése",
      description:
        "Másold be a videó vagy a lejátszási lista címét, vagy a YouTube „Beágyazás” kódját.",
      input_label: "YouTube-cím vagy beágyazási kód",
      title_label: "A videó címe",
      title_hint:
        "A képernyőolvasók ezt olvassák fel. Ha üresen hagyod, „Videó” lesz.",
      // ADR 0043 §4 (D134) gives this notice verbatim.
      options_dropped:
        "A YouTube-videó néhány beállítása (például a vezérlők elrejtése vagy az automatikus lejátszás) nem marad meg, a videó a szokásos lejátszóval jelenik meg.",
      not_youtube:
        "Ez nem egy YouTube-videó vagy lejátszási lista címe, és nem is YouTube-beágyazási kód.",
      video_id:
        "Ebben a YouTube-címben nincs érvényes videó- vagy listaazonosító. Másold ki újra a címet a YouTube-ról!",
      list_type:
        "Ezt a YouTube-listát nem lehet beágyazni: csak egy videó vagy egy lejátszási lista illeszthető be.",
      not_top_level:
        "Videót csak önálló bekezdésbe lehet beágyazni, listába, táblázatba, idézetbe vagy címsorba nem, ezért a YouTube-cím szövegként maradt.",
      insert: "Beillesztés",
    },
    // The paste filter: `fallback` (editor.md §5.5) is shown once when the
    // filter could not process a paste and only its text was pasted,
    // `pictures` (§5.3) once per paste that left pictures or files out, and
    // `media_below` (§5.3, §5.4) once per paste or drop whose images or embeds
    // were placed after the block they were pasted or dropped into.
    paste: {
      pictures:
        "A más programból vagy weboldalról beillesztett képek kimaradtak. Képet a Kép gombbal tölthetsz fel, vagy választhatsz a médiatárból.",
      fallback:
        "A beillesztett tartalom formázását nem sikerült feldolgozni, ezért csak a szövege került be.",
      media_below:
        "A kép vagy beágyazás (például videó) a táblázat, lista, idézet vagy címsor alá került, mert azon belül nem állhat.",
    },
    padlet: {
      title: "Padlet beillesztése",
      description:
        "Másold be a Padlet beágyazási címét, amely így kezdődik: https://padlet.com/embed/",
      input_label: "Padlet-cím",
      not_padlet:
        "Ez nem Padlet beágyazási cím. A címnek így kell kezdődnie: https://padlet.com/embed/",
      insert: "Beillesztés",
    },
    // The hint of an empty body editor (editor.md §4.3 row 14).
    placeholder: "Kezdd el írni a szöveget…",
    // The body editor's toolbar (editor.md §4.5, parity POS-C02): each
    // button's name, which its tooltip shows and a screen reader reads.
    toolbar: {
      label: "Szövegformázás",
      heading: "%{level}. szintű címsor",
      bold: "Félkövér",
      italic: "Dőlt",
      underline: "Aláhúzott",
      strike: "Áthúzott",
      subscript: "Alsó index",
      superscript: "Felső index",
      color: "Betűszín",
      highlight: "Kiemelés (háttérszín)",
      size: "Betűméret",
      align_left: "Balra igazítás",
      align_center: "Középre igazítás",
      align_right: "Jobbra igazítás",
      align_justify: "Sorkizárt",
      bullet_list: "Felsorolás",
      ordered_list: "Számozott lista",
      list_style: "A lista jelölése",
      list_start: "Kezdőszám",
      blockquote: "Idézet",
      rule: "Vízszintes vonal",
      link: "Hivatkozás",
      image: "Kép",
      video: "YouTube-videó",
      padlet: "Padlet",
      table: "Táblázat",
      clear: "Formázás törlése",
      // How the body is seen (editor.md §4.5, §11.3): the first makes room
      // for the surface by collapsing the sidebar, the second shows the body
      // as the website does on a phone.
      full_width: "Teljes szélesség",
      phone: "Telefonnézet",
    },
    // The two views of the body editor, „Szerkesztés” and „Előnézet”
    // (editor.md §12.1): the two sites that the preview can show, its two
    // window widths, what does not work in its frame, and the lines in the
    // place of a body that it cannot show.
    preview: {
      views: "A tartalom nézetei",
      edit: "Szerkesztés",
      preview: "Előnézet",
      sites: "Az előnézetben látható honlap",
      // The site that is being made, website_frontend2. Not „Új oldal”: an
      // „oldal” is a page here (`resources.pages.name`).
      frontend2: "Új honlap",
      // The site that readers see today (ADR 0140).
      angular: "Jelenlegi honlap",
      widths: "Az előnézet szélessége",
      desktop: "Asztali (%{width} px)",
      phone: "Telefon (%{width} px)",
      // The history's frames, where the phone is as narrow as its place.
      phone_fluid: "Telefon (legfeljebb %{width} px)",
      inert:
        "Az előnézetben a hivatkozások nem nyílnak meg, a videók és a Padletek pedig nem működnek: csak a helyük és a méretük látszik.",
      // `site` is the shown site's name, one of the two above.
      frame: "A tartalom előnézete: %{site}",
      reading: "A tárolt tartalom betöltése folyamatban…",
      // Also of a body that the server refused, which the warning above names.
      empty: "Nincs megjeleníthető tartalom.",
      failed:
        "Az előnézetet nem sikerült elkészíteni. A szerkesztett tartalom megmaradt, és menthető.",
    },
    // The palettes of the colour, highlight and cell fill menus (literal hex
    // values, editor.md §4.5) and the font sizes (15c): each entry's name.
    palette: {
      none_color: "Alapértelmezett szín",
      none_highlight: "Nincs kiemelés",
      none_fill: "Nincs kitöltés",
      black: "Fekete",
      dark_grey: "Sötétszürke",
      grey: "Szürke",
      light_grey: "Világosszürke",
      red: "Piros",
      orange: "Narancs",
      yellow: "Sárga",
      green: "Zöld",
      light_blue: "Világoskék",
      blue: "Kék",
      purple: "Lila",
      pale_yellow: "Halványsárga",
      pale_green: "Halványzöld",
      pale_blue: "Halványkék",
      pale_red: "Halványpiros",
    },
    size: {
      small: "Kicsi",
      normal: "Normál",
      large: "Nagy",
      larger: "Nagyobb",
      largest: "Legnagyobb",
    },
    // The markers of a list (`ol[type]`, `ul` `list-style-type`).
    list: {
      decimal: "1, 2, 3",
      lower_alpha: "a, b, c",
      upper_alpha: "A, B, C",
      lower_roman: "i, ii, iii",
      upper_roman: "I, II, III",
      disc: "Telt kör",
      circle: "Üres kör",
      square: "Négyzet",
    },
    link: {
      title: "Hivatkozás",
      url_label: "Cím",
      url_hint:
        "Webcím (https://…), e-mail-cím (mailto:…), telefonszám (tel:+36…) vagy a honlap egy oldala (/…).",
      // Opens the media library's dialog, whose file's address goes into the
      // form; the second refuses a file that no body may link (editor.md §3.6).
      browse: "Választás a médiatárból",
      file_refused:
        "Erre a fájlra nem lehet hivatkozni: a honlap biztonsági okból nem enged hivatkozást ilyen típusú (például SVG- vagy HTML-) fájlra. Válassz másik fájlt!",
      text_label: "Megjelenő szöveg (nem kötelező)",
      invalid:
        "Ez a cím nem menthető. Teljes webcímet (https://…), e-mail-címet (mailto:…), telefonszámot (tel:+…) vagy a honlap egy oldalát (/…) adj meg.",
      save: "Hivatkozás beállítása",
      remove: "Hivatkozás eltávolítása",
    },
    table: {
      insert: "Táblázat beszúrása",
      row_before: "Sor beszúrása fölé",
      row_after: "Sor beszúrása alá",
      row_delete: "Sor törlése",
      column_before: "Oszlop beszúrása balra",
      column_after: "Oszlop beszúrása jobbra",
      column_delete: "Oszlop törlése",
      merge: "Cellák egyesítése",
      split: "Cella felosztása",
      header: "Fejléccella be/ki",
      fill: "Cella kitöltése",
      borders_all: "Minden szegély",
      borders_outer: "Külső szegély",
      borders_none: "Nincs szegély",
      valign_top: "Függőlegesen felülre",
      valign_middle: "Függőlegesen középre",
      valign_bottom: "Függőlegesen alulra",
      wrap: "Sortörés a cellában be/ki",
      delete: "Táblázat törlése",
    },
    // The image dialog's media library tab (editor.md §5.4): a file that
    // the image rule refuses can go in as a link instead.
    media: {
      not_an_image:
        "Ezt a fájlt nem lehet képként beilleszteni, mert a honlap nem jeleníti meg ezt a képformátumot. Hivatkozásként beszúrhatod.",
      insert_link: "Beszúrás hivatkozásként",
      unreadable:
        "A kép méretét nem sikerült beolvasni, ezért a kép nem került be. Próbáld újra, vagy válassz másik képet.",
      // The body became read only while the dialog was open or the image was
      // measured.
      read_only:
        "Most nem lehet beszúrni, mert a tartalom éppen nem szerkeszthető. Próbáld újra, amikor a szerkesztő újra használható.",
      // A media node goes only into a block of its own (editor.md §4.2).
      not_here:
        "Ide nem lehet képet vagy beágyazást tenni (például táblázatba, listába, idézetbe vagy címsorba). Tedd a kurzort egy önálló bekezdésbe, és próbáld újra.",
    },
    // The notice of a save whose body the server changed (the drift canary,
    // editor.md §7.7): the record's name, at most four of the phrases, the
    // number of the other changes, and what to do, which holds for a text
    // that went as for a look that changed. Each phrase is a rule of the
    // server, in words for somebody who knows no HTML.
    changed: {
      title: "„%{name}”: a szerver a mentéskor módosította a tartalmat.",
      rules: {
        element_removed:
          "%{count} nem engedélyezett elem a tartalmával együtt kimaradt",
        image_src_rejected:
          "%{count} kép kimaradt, mert a címe nem engedélyezett",
        image_without_src_removed: "%{count} kép kimaradt, mert nem volt címe",
        embed_src_rejected:
          "%{count} beágyazás (például videó) kimaradt, mert a címe nem engedélyezett",
        iframe_without_src_removed:
          "%{count} beágyazás (például videó) kimaradt, mert nem volt címe",
        iframe_content_removed:
          "%{count} beágyazás belsejéből kimaradt a szöveg",
        link_href_rejected:
          "%{count} hivatkozás nem működik, mert a címe nem engedélyezett",
        nested_link_unwrapped:
          "%{count} hivatkozás megszűnt, mert egy másikban volt; a szövege megmaradt",
        comment_removed: "%{count} rejtett megjegyzés kimaradt",
        element_unwrapped:
          "%{count} nem engedélyezett elem megszűnt; a szövege megmaradt",
        attribute_not_allowed: "%{count} nem engedélyezett beállítás kimaradt",
        attribute_value_rejected:
          "%{count} beállítás kimaradt, mert az értéke nem engedélyezett",
        style_rejected: "%{count} elem formázása kimaradt",
        style_declaration_rejected:
          "%{count} elem formázásának egy része kimaradt",
        style_outside_alphabet:
          "%{count} elem formázása biztonsági okból kimaradt",
        nested_sub_sup_unwrapped:
          "%{count} alsó vagy felső index megszűnt, mert egy másikban volt",
        nested_font_size_removed:
          "%{count} betűméret kimaradt, mert egy másik méreten belül volt",
        default_value_omitted: "%{count} felesleges alapbeállítás kimaradt",
        // The rule counts another value (`_self` as `_blank`) as it counts
        // another spelling of the same one.
        value_canonicalised:
          "%{count} beállítás értéke megváltozott vagy egységes alakot kapott",
      } satisfies Record<RemovalRuleName, string>,
      others: "és még %{count} változás",
      // For changes of which this admin knows none by name.
      unnamed: "%{count} változás",
      check: "Nézd át a mentett tartalmat, és javítsd vagy pótold, amit kell!",
    },
    // The body that the server refused to serve (D97), which the editor
    // shows empty: the warning and the question before a save would store a
    // new body over it (ADR 0108 Q6; research: DECISIONS R69 (D325)). Each
    // reason is a code of `ContentRefusal`.
    refused: {
      title: "A tárolt tartalom nem jeleníthető meg",
      // Promises nothing that the admin cannot do: the history serves such
      // a body as `""` too (marked, with these reason words: research:
      // DECISIONS R70 (D327)), and only the site's operator can read it
      // back.
      body: "A szerver nem tudta biztonságosan beolvasni a tárolt tartalmat (%{reason}), ezért a szerkesztő üresen mutatja. A tárolt tartalom addig megmarad, amíg egy mentés felül nem írja; ha vissza szeretnéd kapni, kérd a honlap üzemeltetőjének segítségét. Ha most új tartalmat írsz és elmented, az felülírja a tárolt tartalmat.",
      confirm: "Tudom, hogy a mentés felülírja a tárolt tartalmat",
      confirm_required:
        "A tartalom mentése felülírná a tárolt tartalmat. Ha ezt szeretnéd, jelöld be a figyelmeztetés alatti négyzetet.",
      content_too_large: "túl nagy",
      content_too_deep: "túl mélyen egymásba ágyazott",
      content_not_normalisable: "nem alakítható egységes formára",
      invariant_violated: "a tartalomszűrő hibája",
    },
    // A version loaded with „Visszaállítás erre a változatra” whose body
    // the history sent as `""`, over a stored body that holds something: a
    // version whose body was empty (a page's version 1; editor.md §12.4,
    // "As built"). A version whose body the sanitiser refused is asked about
    // by the history before it loads (`history.revert.refused`), and comes
    // here only when the stored body was read again after that answer
    // (research: DECISIONS R70 (D327)), so the body names both cases. The
    // warning and the question before a save empties the body.
    empty_copy: {
      title: "A betöltött változat tartalma üres",
      body: "A szerver üresen küldte a betöltött változat tartalmát: vagy valóban üres volt, vagy a szerver nem tudta biztonságosan beolvasni. Ha így mented, a jelenlegi tartalom helyére üres tartalom kerül. A „Betöltés visszavonása” visszahozza a jelenlegi tartalmat.",
      confirm: "Tudom, hogy a mentés kiüríti a tartalmat",
      confirm_required:
        "A mentés kiürítené a tartalmat. Ha ezt szeretnéd, jelöld be a figyelmeztetés alatti négyzetet, vagy vond vissza a betöltést.",
    },
    // A save of a loaded version's body while the stored body is still
    // being read, or could not be read: the editor loads the version's copy
    // only once it knows the stored body (editor.md §12.4).
    unread: {
      blocked:
        "A tárolt tartalom még nem töltődött be, ezért a betöltött változat tartalma most nem menthető. Várd meg, amíg betöltődik (ha nem sikerült, az „Újra” gombbal töltsd be), vagy vond vissza a változat betöltését.",
    },
    // The load-time loss guard, `noLegacyLoss` (editor.md §4.5): what the
    // editor cannot keep of the loaded body, named by its HTML spelling
    // (`<span>`, `span[style]`, `font-family`): markup, not words to
    // translate, for the site's operator, whom the message sends the editor
    // to (editor.md §4.5, "As built").
    loss: {
      title: "A szerkesztő nem tudja megtartani a tartalom egy részét",
      body: "A betöltött tartalom olyan részeket is tartalmaz, amelyeket a szerkesztő nem tud megjeleníteni, így mentéskor elvesznének: %{facts}. Ezért a tartalom módosítása nem menthető. A többi adat menthető; a tartalomhoz kérd a honlap üzemeltetőjének segítségét.",
      blocked:
        "A tartalom nem menthető, mert a mentés elhagyná a betöltött tartalom egy részét (lásd a figyelmeztetést a szerkesztő fölött).",
    },
  },
  errors: {
    not_found: "A keresett elem nem található.",
    invalid_credentials: "Hibás e-mail-cím vagy jelszó.",
    // Only a script's sign-in gets it (ADR 0006 §3).
    password_change_required:
      "Előbb új jelszót kell megadnod. Jelentkezz be a szerkesztőfelületen!",
    invalid_body:
      "A kérés formátuma hibás. Frissítsd az oldalt, és próbáld újra!",
    body_too_large: "Az elküldött adat túl nagy.",
    // A refused rich-text body (editor.md §7.6). Each finding is a
    // `ContentError` ({code, index, detail}); the editor fills these with its
    // `index` (the image's or embed's position) and its `detail` values.
    // - The four image and embed messages need `index`. It is null only for
    //   a finding the server could not trace back to the body, which cannot
    //   happen by construction; the editor then shows the finding without a
    //   position instead of filling these with a null `index`.
    // - `content_too_large` gets `actual` and `limit` in bytes, which the
    //   admin fills in as sizes („2 MB”, ADR 0021 §5; `displayParams` of
    //   `src/api/error-envelope.ts`), so the message has no
    //   unit of its own. Both numbers measure the same thing (`measured`:
    //   the submitted body, or what the sanitiser wrote from it), so the
    //   message never sets a limit against a size it does not apply to.
    //   With `measured: "attributes"` both count the attributes of one tag,
    //   or of the body's `<html>` tags together (ADR 0093), and the editor
    //   fills them in as plain numbers.
    image_alt_missing: "A(z) %{index}. képnek nincs alternatív szövege.",
    image_src_rejected:
      "A(z) %{index}. kép forrása nem engedélyezett. Képet a Kép gombbal tölthetsz fel, vagy választhatsz a médiatárból.",
    embed_rejected:
      "A(z) %{index}. beágyazás nem engedélyezett: csak YouTube- és Padlet-beágyazás használható.",
    iframe_content: "A(z) %{index}. beágyazás nem tartalmazhat szöveget.",
    content_too_large:
      "A tartalom túl nagy (%{actual}): legfeljebb %{limit} lehet.",
    content_too_deep:
      "A tartalomban túl mélyen vannak egymásba ágyazva az elemek (%{line}. sor): legfeljebb %{limit} szint lehet.",
    content_not_normalisable:
      "A szerver nem tudta egységes formára hozni a tartalmat. Kérlek, jelezd ezt a hibát a honlap üzemeltetőjének!",
    // A request without a valid admin session (ADR 0006 §1), one message for
    // every reason: sign in again.
    unauthorized: "A munkamenet lejárt vagy érvénytelen. Jelentkezz be újra!",
    // A signed-in account that the route's requirement refuses (ADR 0007
    // §5): the session stays valid, so the message does not ask the user to
    // sign in again.
    forbidden: "Nincs jogosultságod ehhez a művelethez.",
    // A write with the session cookie that did not come from the admin's own
    // address (ADR 0006 §3, ADR 0044): a page on another site or host, or a
    // browser extension that drops the Origin header. Nothing was done and
    // the session stays valid, so the message asks the user to work from the
    // admin's usual address instead of signing in again.
    origin_mismatch:
      "A szerver elutasította a kérést, mert nem a szerkesztőfelület saját címéről érkezett. Nyisd meg a szerkesztőfelületet a megszokott címén, és próbáld újra!",
    // An account, or an address without one, that too many failed attempts
    // locked, or a client address with too many recent failures, whatever
    // account they named (ADR 0023 §3). A right password is refused too until
    // the lock ends, so the message asks the user to wait, not to type it
    // again.
    too_many_attempts: "Túl sok sikertelen próbálkozás. Próbáld újra később!",
    // The server is checking or hashing as many passwords as it can (the
    // sign-ins, the password changes, the issue of a temporary password), its
    // database is too slow for another sign-in, or it is sanitising as many
    // rich-text bodies as it may (a post or a page saved with its body, the
    // copy of a page whose body came in another way). It says nothing
    // about what was typed or written, nothing was saved, and a few seconds
    // later it works again.
    server_busy:
      "A szerver most túl van terhelve. Próbáld újra néhány másodperc múlva!",
    // Upload refusals (ADR 0015 §6 and §7, ADR 0033 §4): each says what
    // makes the file acceptable.
    image_not_allowed: "Csak JPEG, PNG, GIF vagy WebP kép tölthető fel.",
    image_type_mismatch:
      "A fájl kiterjesztése (.%{extension}) nem egyezik a tartalmával, amely %{format} kép. Mentsd el a képet a tartalmához illő kiterjesztéssel, majd töltsd fel újra!",
    image_corrupt:
      "A %{format} kép sérült, ezért nem tölthető fel. Nyisd meg egy képszerkesztőben, mentsd el újra, majd töltsd fel ismét!",
    image_too_many_pixels:
      "A kép felbontása túl nagy (%{width} × %{height} képpont). Legfeljebb %{max_megapixels} megapixeles képet tölthetsz fel: kicsinyítsd le, majd töltsd fel újra!",
    image_animation_too_large:
      "Az animáció túl hosszú vagy túl nagy: legfeljebb %{max_frames} képkockából és összesen %{max_megapixels} megapixelből állhat. Rövidítsd vagy kicsinyítsd le, majd töltsd fel újra!",
    image_too_many_scans:
      "A JPEG kép szokatlan módon, több mint %{max_scans} részletben tárolja a képet. Nyisd meg egy képszerkesztőben, mentsd el újra, majd töltsd fel ismét!",
    insufficient_storage:
      "A szerveren nincs elég szabad hely, ezért a feltöltés nem sikerült. Szólj a rendszergazdának!",
    // A list request the server's list contract refuses (`field` names the
    // query parameter). The screens send only valid values, so these show
    // up for a hand-edited or outdated address; each says what to do.
    invalid_page:
      "Az oldalszám érvénytelen. Lapozz vissza az első oldalra, és próbáld újra!",
    invalid_per_page:
      "Oldalanként csak 10, 25, 50 vagy 100 sor jeleníthető meg.",
    invalid_sort:
      "A lista nem rendezhető ezen oszlop szerint. Válassz egy másik oszlopot!",
    invalid_order:
      "A rendezés iránya érvénytelen. Kattints újra az oszlop fejlécére!",
    unknown_filter:
      "A lista nem szűrhető így. Töröld a szűrőket, és próbáld újra!",
    invalid_filter:
      "A szűrő értéke érvénytelen. Töröld a szűrőt, és próbáld újra!",
    // A search term that the server refuses (the search box of every list,
    // SHR-04). ADR 0020 §3 gives both texts.
    "search.term_too_long":
      "A keresett kifejezés legfeljebb 200 karakter lehet.",
    "search.invalid_term":
      "A keresett kifejezés érvénytelen karaktert tartalmaz.",
    // A field of a create or an update that the server cannot store (the
    // write contract, SHR-13). `field` names the input, so the form shows
    // these at it: they speak of „ez a mező” and never name the field.
    // `field_too_long` gets `max`, the limit in characters, and
    // `field_too_short` `min`, the least number of characters.
    field_required: "Ezt a mezőt ki kell tölteni.",
    field_too_long: "Legfeljebb %{max} karakter lehet.",
    field_too_short: "Legalább %{min} karakter legyen.",
    field_invalid_character:
      "A szöveg nem tárolható vezérlőkaraktert (U+0000) tartalmaz. Töröld, vagy írd be újra a szöveget!",
    field_invalid_color:
      "A színt #rrggbb formában kell megadni, például #1E88E5.",
    // A mistyped year, or one of the few days before 1984 without a midnight.
    field_invalid_day:
      "Ezt a napot nem lehet menteni. Adj meg egy 1984 és %{max_year} közötti napot!",
    // An event time that the clocks skip when summer time starts: 02:00 to
    // 02:59 on the last Sunday of March never happens in Hungary (ADR 0010
    // point 6), for an event's start or end and for a notice's end of the
    // visibility alike.
    field_invalid_time:
      "Ez az időpont nem létezik: a nyári időszámítás kezdetekor az órák 02:00-ról 03:00-ra ugranak. Adj meg egy másik időpontot!",
    field_invalid_email: "Ez nem érvényes e-mail-cím.",
    // An image address that is neither the record's own nor one of its
    // revisions', for example after another editor's save.
    field_unknown_image:
      "Ez a kép nem szerepel ennek az elemnek az előzményei között, ezért nem menthető. Válassz ki egy képet, vagy frissítsd az oldalt!",
    // A label or an author that went to the trash while the form was open, or
    // that a loaded revision brought back.
    field_unavailable_record:
      "Olyan elem is ki van választva, amely a lomtárban van, vagy már törölték. Vedd le, vagy válassz helyette másikat!",
    // A whole number outside its range, such as a partner banner's height
    // in pixels; `min` and `max` are the bounds, both allowed.
    field_out_of_range: "%{min} és %{max} közötti egész szám legyen.",
    // A link that is neither a path of the public site nor a web address,
    // such as a partner banner's or a notice's. The slash is a „perjel”, as
    // in the link help texts and `menu.internal_link_invalid` (ADR 0021 §6:
    // one term per concept).
    field_invalid_link:
      "A link a honlap egy címe legyen, perjellel (/) kezdve (például /pages/partnereink), vagy egy másik weboldal teljes címe http:// vagy https:// kezdettel.",
    // A file of the media library that a record names by its path, such as
    // a Diáktoll issue's PDF and cover or a partner banner's image
    // (`LibraryFileInput`). The first two come only from a stale form or a
    // script, since the picker offers nothing else; `folder` is the folder
    // whose files the field takes.
    field_invalid_library_image:
      "Ez nem a médiatár egyik képe. Válassz egy képet a médiatárból!",
    field_invalid_library_pdf:
      "Ez nem a médiatár egyik PDF-fájlja. Válassz egy PDF-fájlt a médiatárból!",
    field_outside_library_folder:
      "Ide csak a médiatár „%{folder}” mappájából vagy annak almappáiból választhatsz fájlt.",
    // The file was removed from the library, or renamed, since it was picked.
    field_missing_library_file:
      "Ez a fájl már nincs meg a médiatárban. Válassz egy másikat!",
    // A file whose name ends in .pdf but whose content is no PDF.
    field_not_pdf:
      "Ez a fájl nem PDF, csak a neve végződik .pdf-re. Tölts fel egy valódi PDF-fájlt a médiatárba, és azt válaszd!",
    // A save that was loaded from a revision which the record does not have.
    // It belongs to no input, so it is a notification; the button that it
    // names is in the notice above the form (`history.revert.undo`).
    invalid_revert_of:
      "A betöltött változat nem található ennek az elemnek az előzményei között, ezért a mentés nem sikerült. Kattints a „Betöltés visszavonása” gombra, és próbáld újra!",
    // A save, an image upload or a state step of a record that was saved
    // again since the editor read it (ADR 0064): another person, another
    // tab, or a step of the editor elsewhere. Nothing was saved. The form
    // keeps what was typed and says more beside its buttons
    // (`app.form.stale_save`); a state step's screen reads the record again.
    record_changed:
      "Ezt az elemet azóta, hogy megnyitottad, máshol is elmentették, ezért ez a mentés nem történt meg.",
    // A label name that a live label already has (ADR 0021 §4's 409 row).
    // The comparison ignores case, so the message says so; `name` is the
    // name as sent. A dotted code: polyglot reaches it as
    // `errors.label.name_taken`, and `lookupMessage` finds the dotted leaf.
    "label.name_taken":
      "Már van „%{name}” nevű címke. A kis- és nagybetűk nem számítanak, ezért válassz másik nevet!",
    // A restore from the trash while a live label has the name (ADR 0011
    // §3). It belongs to no field, so it is a notification; `name` is the
    // live label's name, whose case may differ from the trashed label's.
    "label.restore_name_taken":
      "A címke nem állítható vissza, mert már van „%{name}” nevű címke (a kis- és nagybetűk nem számítanak). Előbb azt nevezd át vagy töröld!",
    // An author that posts have (ADR 0011 §3, §6). `posts` is the titles of
    // the first few, in quotation marks, with „…” at the end when there are
    // more, so it ends the text; `count` is the number of all.
    "author.has_live_posts":
      "A szerző nem törölhető, mert %{count} bejegyzésnél szerepel. Előbb adj meg ott másik szerzőt! Bejegyzések: %{posts}",
    "author.has_posts":
      "A szerző nem törölhető véglegesen, mert %{count} bejegyzésnél szerepel, a lomtárban lévőket is számítva. Bejegyzések: %{posts}",
    // ADR 0018 §1.3 gives this text.
    "post.date_required": "A dátum megadása kötelező.",
    // The writer lock, for publishing a post and for every save of a published
    // one, its move to the trash and its restore included, and for a changed
    // „Kiemelt”. ADR 0018 §1.2 gives both texts.
    "post.published_locked":
      "Közzétett bejegyzést csak a »Bejegyzések közzététele« jogosultsággal lehet módosítani.",
    "post.featured_requires_publish":
      "Bejegyzés kiemeléséhez a »Bejegyzések közzététele« jogosultság szükséges.",
    // What a published post lacks. ADR 0018 §1.3 gives the text.
    "post.author_required": "Közzétételhez szerző megadása szükséges.",
    // Every post needs one, a draft too (POS-H13; ADR 0009, "Post index
    // image").
    "post.index_image_required": "Az indexkép megadása kötelező.",
    // A new preview link for a post that is published by now (POS-H06; ADR
    // 0018 §1.5).
    "post.not_draft":
      "Előnézeti linkje csak piszkozatnak van, ez a bejegyzés már közzé van téve.",
    // A restore from the trash while the post's author is in the trash (ADR
    // 0011 §3). It belongs to no field, so it is a notification; `author` is
    // the author's name.
    "post.restore_author_trashed":
      "A bejegyzés nem állítható vissza, mert a szerzője, „%{author}”, a lomtárban van. Előbb a szerzőt állítsd vissza!",
    // A slug with another character than a to z, the digits and the hyphen
    // (ADR 0018 §2.3): the server never changes a typed slug.
    "page.slug_invalid":
      "Az URL-névben csak kisbetű (a–z), számjegy és kötőjel lehet, ékezetes betű, nagybetű és szóköz nem.",
    // A slug that another live page has (ADR 0021 §4's 409 row); `slug` is
    // the slug as stored, typed or made from the title. It names no empty
    // field as a way out: an edit refuses one (ADR 0018 §2.3).
    "page.slug_taken": "Már van „%{slug}” URL-nevű oldal. Adj meg másikat!",
    // A copy whose made slug other saves took twice at the same moment
    // (ADR 0018 §2.4); `slug` is the one it made last. The copy has no slug
    // input, so the way out is to copy again, which takes the next number.
    "page.clone_slug_taken":
      "A másolat nem készült el, mert közben egy másik oldal kapta meg a „%{slug}” URL-nevet. Próbáld újra!",
    // A page that menu items link (ADR 0018 §2.5, ADR 0011 §6): the delete
    // counts the live items, the permanent delete every one, those in the
    // trash included. `items` is the names of the newest few, in quotation
    // marks, with „…” at the end when there are more, so it ends the text;
    // `count` is the number of all. An item gets another page on its own
    // form in the Információk menü.
    "page.has_live_menu_items":
      "Az oldal nem törölhető, mert %{count} menüpont mutat rá. Előbb az Információk menüben válassz ezekhez a menüpontokhoz másik oldalt! Menüpontok: %{items}",
    "page.has_menu_items":
      "Az oldal nem törölhető véglegesen, mert %{count} menüpont mutat rá, a lomtárban lévőket is számítva. Menüpontok: %{items}",
    // A restore from the trash while a live page has the trashed page's
    // slug (ADR 0011 §3, ADR 0018 §2.1). It belongs to no field, so it is a
    // notification; `slug` is the trashed page's, and `title` names the live
    // page that has it (its slug when that page changed meanwhile).
    "page.restore_slug_taken":
      "Az oldal nem állítható vissza, mert a „%{slug}” URL-nevet már egy másik oldal használja: „%{title}”. Előbb annak adj másik URL-nevet, vagy töröld!",
    // A page or a link that the item's kind does not use (ADR 0018 §3.2).
    // The admin sends only the one that the kind uses, so only another
    // client meets it.
    "menu.kind_mismatch":
      "Ennél a menüponttípusnál ez a mező nem használható, hagyd üresen!",
    // A link that is no path of the site, or no address elsewhere (ADR 0018
    // §3.2).
    "menu.internal_link_invalid":
      "A belső link perjellel (/) kezdődik, utána nem jöhet még egy perjel vagy fordított perjel, és nem lehet benne szóköz. Például: /misc/colleagues",
    "menu.external_link_invalid":
      "Adj meg egy teljes webcímet http:// vagy https:// kezdettel, például https://example.org/!",
    // ADR 0018 §3.2 gives both texts. A create meets `menu.max_depth`, and a
    // move to another parent both (on the move's `parentId`).
    "menu.cycle":
      "Egy menüpont nem kerülhet a saját maga vagy egy alárendelt menüpontja alá.",
    "menu.max_depth": "Az Információk menü legfeljebb két szintű lehet.",
    // The menu item trash (parity MENU-01; ADR 0011 §3, §6, ADR 0018 §3.3).
    // ADR 0018 §3.2 gives the first sentence of `menu.has_children`. `items`
    // is the names of the newest few items under the item, in quotation
    // marks, with „…” at the end when there are more, so it ends the text;
    // `count` is the number of all. The permanent delete counts those in the
    // trash too.
    "menu.has_children":
      "A menücsoport nem törölhető, amíg menüpontok vannak benne. Előbb helyezd át vagy töröld a benne lévő %{count} menüpontot! Menüpontok: %{items}",
    "menu.has_any_children":
      "A menüpont nem törölhető véglegesen, amíg %{count} menüpont tartozik alá, a lomtárban lévőket is számítva. Előbb ezeket töröld véglegesen! Menüpontok: %{items}",
    // A restore whose place is gone (ADR 0011 §3): its menücsoport, `parent`,
    // is in the trash, or has moved under another menücsoport meanwhile
    // (ADR 0090), or its page, `page`, is in the trash. A restore belongs
    // to no field, so each is a notification.
    "menu.restore_parent_trashed":
      "A menüpont nem állítható vissza, mert a menücsoportja, „%{parent}”, a lomtárban van. Előbb azt állítsd vissza!",
    "menu.restore_max_depth":
      "A menüpont nem állítható vissza, mert a menücsoportja, „%{parent}”, közben egy másik menücsoportba került, az Információk menü pedig legfeljebb két szintű lehet. Előbb ezt a menücsoportot helyezd vissza a felső szintre!",
    "menu.restore_page_trashed":
      "A menüpont nem állítható vissza, mert az oldal, amelyre mutat, „%{page}”, a lomtárban van. Előbb az oldalt állítsd vissza!",
    // An event's end before its start, compared as instants (parity
    // EVT-02).
    "event.ends_before_start": "Az esemény vége nem lehet a kezdete előtt.",
    // A canteen day's own rules (parity CAN-02; ADR 0018 §4.1 gives the
    // texts of the count and of the date): the dishes as a whole, a dish in a
    // later slot that an earlier one holds, and a day that another day has,
    // at the date.
    "canteen.dish_count":
      "Egy naphoz legalább két és legfeljebb három étel tartozhat.",
    "canteen.dish_repeated":
      "Ez az étel egy korábbi helyen már szerepel: egy étel egy napon egyszer lehet.",
    "canteen.date_taken": "Erre a napra már van étlap.",
    // The rows of a week save (parity NEW-11, ADR 0018 §4.4), each at the
    // row's date: a day outside the week's Monday to Friday, and a day that
    // another row of the save has. The grid sends neither; they guard the
    // server's contract.
    "canteen.date_outside_week":
      "Ez a nap nem a hét hétfője és péntekje közé esik.",
    "canteen.date_repeated": "Ez a nap a hét egy másik sorában is szerepel.",
    // A dish on the menus of canteen days (parity DSH-04, ADR 0018 §4.1,
    // ADR 0011 §3, §6): the delete counts the live days, the permanent
    // delete every one, those in the trash included. `days` is the dates of
    // the latest few, as ADR 0021 §5 writes a day, with „…” at the end when
    // there are more, so it ends the text; `count` is the number of all. A
    // day gets another dish on its own form among the canteen days.
    "dish.has_live_days":
      "Az étel nem törölhető, mert %{count} menzanap étlapján szerepel. Előbb válassz ezeken a napokon másik ételt! Napok: %{days}",
    "dish.has_days":
      "Az étel nem törölhető véglegesen, mert %{count} menzanap étlapján szerepel, a lomtárban lévőket is számítva. Napok: %{days}",
    // A restore of a canteen day from the trash (parity CAN-04; ADR 0011
    // §3, ADR 0018 §4.1). None belongs to a field, so each is a
    // notification. `date` is the day, as ADR 0021 §5 writes one, which a
    // live day has meanwhile; `dishes` is the names of the day's dishes in
    // the trash, in quotation marks, so it ends the text. The number of the
    // dishes refuses no restore (research: DECISIONS R66 (D305)).
    "canteen.restore_date_taken":
      "A menzanap nem állítható vissza, mert erre a napra (%{date}) már van étlap. Előbb annak a napnak adj másik dátumot, vagy töröld!",
    "canteen.restore_dish_trashed":
      "A menzanap nem állítható vissza, mert az étlapján lomtárban lévő étel szerepel. Előbb állítsd vissza az Ételek lomtárából! Ételek: %{dishes}",
    // The dish picker's inline create, „Új étel” (ADR 0018 §4.3), of a name
    // that a live dish of the course has: the comparison ignores case and
    // accents, so the message says so. `name` is that dish's stored name,
    // which the picker offers right under the message; the envelope's `id`
    // is for the picker, not for the text. The „Ételek” form keeps
    // duplicates (DSH-03), so only the picker shows this.
    "dish.name_taken":
      "Ebben a fogásban már van „%{name}” nevű étel (a kis- és nagybetűk és az ékezetek nem számítanak). Válaszd ki azt, vagy adj meg más nevet!",
    // The site settings' own rules (parity NEW-03), each at its input: the
    // list of phones, one phone's number, the OM identifier. One code
    // refuses a number of another character and one without a digit, such
    // as „-” (research: DECISIONS R59 (D267)), so its message states both.
    "site_settings.too_many_phones":
      "Legfeljebb %{max} telefonszám adható meg.",
    "site_settings.phone_invalid":
      "A telefonszámban legalább egy számjegynek kell lennie, és csak számjegy, szóköz és a + ( ) / - jelek lehetnek, például 56/514-953.",
    "site_settings.om_identifier_invalid":
      "Az OM-azonosító pontosan hat számjegy, a kezdő nullákkal együtt, például 035992.",
    // The media library's refusals (ADR 0015 §6). `media.name_too_long` gets
    // `max`, a limit in bytes: an accented letter counts as two.
    "media.invalid_path":
      "Ez nem a médiatár egyik mappája. Válassz egy mappát a listából!",
    "media.invalid_name":
      "A név nem kezdődhet ponttal, és nem lehet benne perjel (/), fordított perjel (\\) vagy vezérlőkarakter.",
    "media.name_too_long":
      "A név túl hosszú: legfeljebb %{max} bájt lehet, és egy ékezetes betű legalább két bájt.",
    "media.name_taken":
      "Ebben a mappában már van „%{name}” nevű elem. Válassz másik nevet!",
    // ADR 0015 §6 gives the first sentence. Also for a file whose content is
    // not what its extension says.
    "media.type_not_allowed":
      "A fájltípus nem engedélyezett. JPEG, PNG, GIF és WebP képet, valamint PDF-, Word-, Excel- és PowerPoint-fájlt tölthetsz fel, a tartalmához illő kiterjesztéssel.",
    // The upload dialog asks instead of showing this one.
    "media.file_exists": "Ebben a mappában már van „%{name}” nevű fájl.",
    // A rename, a move or a delete of `uploads` itself.
    "media.top_folder":
      "A médiatár legfelső mappája nem nevezhető át, nem helyezhető át és nem törölhető.",
    // A folder that backend3 names by its path, so far the Diáktoll issues'
    // PDF folder, uploads/diaktoll (`FIXED_FOLDERS` of media_paths.rs), or
    // a folder that holds it, which a delete would take with it.
    "media.fixed_folder":
      "Ezt a mappát a rendszer ezen a néven keresi (például a Diáktoll-számok PDF-jeit), ezért nem nevezhető át, nem helyezhető át és nem törölhető, és az a mappa sem törölhető, amelyben van.",
    "media.move_into_itself":
      "Egy mappa nem kerülhet önmagába vagy a saját almappájába. Válassz másik mappát!",
    // The rename dialog names the extension beside the input.
    "media.extension_changed":
      "Átnevezéskor a fájl kiterjesztése, a név utolsó pont utáni része nem változhat; a kis- és nagybetű mindegy.",
    // A restore from the media trash never replaces an entry and never
    // creates a folder (ADR 0111 §3). `path` is the item's former path,
    // `folder` the folder that held it.
    "media.restore_taken":
      "A(z) %{path} helyen most másik elem van. Nevezd át, helyezd át vagy töröld, és próbáld újra!",
    "media.restore_folder_missing":
      "Már nincs meg a mappa, amelyben volt: %{folder}. Állítsd vissza vagy hozd létre, és próbáld újra!",
    // A rename, a move, a delete or a permanent delete of a file that a
    // Diáktoll issue or a partner banner names (ADR 0015 §5, ADR 0111 §1,
    // §4). `count` is the number of the records, those in the trash
    // included; `records` names the first ones: an issue by its date and
    // title, a banner by its place and alternative text.
    "media.named_by_issues":
      "Ezt a fájlt vagy a mappa egyik fájlját %{count} Diáktoll-szám használja, a lomtárban lévőket is számítva, ezért nem nevezhető át, nem helyezhető át és nem törölhető. Előbb válassz ott másik fájlt, vagy töröld véglegesen a számot! Diáktoll-számok: %{records}",
    "media.named_by_banners":
      "Ezt a fájlt vagy a mappa egyik fájlját %{count} partnerbanner használja, a lomtárban lévőket is számítva, ezért nem nevezhető át, nem helyezhető át és nem törölhető. Előbb válassz ott másik képet, vagy töröld véglegesen a bannert! Partnerbannerek: %{records}",
    // An address that another account has, a deleted one included (ADR 0011
    // §3).
    "user.email_taken":
      "A(z) „%{email}” címmel már van másik fiók. Adj meg másik e-mail-címet!",
    // A save of the user editor that changes one's own address (ADR 0006 §7).
    "user.own_email":
      "A saját e-mail-címedet itt nem módosíthatod, csak a Fiókom oldalon, a jelenlegi jelszavaddal.",
    // The guards on an account's roles and extra permissions (ADR 0007 §6),
    // each shown at the refused checklist. The last one is also the refusal of
    // the last admin's deactivation and delete.
    "user.own_grants":
      "A saját szerepköreidet és egyéni jogosultságaidat nem módosíthatod. Kérj meg rá egy másik felhasználókezelőt!",
    "user.admin_role":
      "Az Adminisztrátor szerepkört csak adminisztrátor adhatja meg vagy veheti el, és adminisztrátor szerepköreit is csak adminisztrátor módosíthatja.",
    "user.grant_not_held":
      "Csak olyan jogosultságot adhatsz, amely neked is megvan, és csak olyan szerepkört, amelynek minden jogosultsága neked is megvan.",
    "user.last_admin":
      "Ő az utolsó aktív adminisztrátor, ezért az Adminisztrátor szerepkör nem vehető el tőle, és a fiókja nem deaktiválható és nem törölhető. Előbb adj másnak is ilyen szerepkört!",
    // An action on an account with the admin role by someone without it, such
    // as the issue of a reset link or a temporary password, a change of the
    // account's state, its delete, its restore or the reset of its two-factor
    // sign-in (ADR 0007 §6).
    "user.admin_account":
      "Egy adminisztrátor fiókjával ezt csak adminisztrátor teheti meg.",
    // A reset link or a temporary password for one's own account: one's own
    // password changes with the current one (ADR 0006 §6, ADR 0062 §1).
    "user.own_credential":
      "A saját fiókodhoz nem adhatsz ki jelszó-visszaállító linket vagy ideiglenes jelszót. A jelszavadat a Jelszó módosítása oldalon cserélheted le, a jelenlegi jelszavaddal.",
    // A reset link or a temporary password for an account with a permission
    // that one lacks, from a role or an extra permission (ADR 0062 §2), and
    // the reset of such an account's two-factor sign-in, which the same
    // comparison guards.
    "user.more_rights":
      "Ennek a fióknak olyan jogosultsága is van, amely neked nincs, ezért nem adhatsz ki hozzá jelszó-visszaállító linket vagy ideiglenes jelszót, és a kétlépcsős azonosítását sem állíthatod alaphelyzetbe. Kérj meg rá egy adminisztrátort vagy egy felhasználókezelőt, akinek a fiók minden jogosultsága megvan!",
    // Deactivating, activating or deleting one's own account (ADR 0007 §6).
    "user.own_state":
      "A saját fiókod állapotát nem módosíthatod, és a fiókodat nem törölheted. Kérj meg rá egy másik felhasználókezelőt!",
    // „Zárolás feloldása” of one's own account (`check_unlock`).
    "user.own_unlock":
      "A saját fiókod bejelentkezési zárolását nem oldhatod fel. Kérj meg rá egy másik felhasználókezelőt, vagy várd meg, amíg lejár!",
    // „Zárolás feloldása” of an admin's account by someone without the role
    // (ADR 0006 §5, ADR 0007 §6).
    "user.admin_unlock":
      "Adminisztrátor fiókjának bejelentkezési zárolását csak adminisztrátor oldhatja fel.",
    // „Zárolás feloldása” of an account with a permission that one lacks, from
    // a role or an extra permission (ADR 0071 §2).
    "user.more_rights_unlock":
      "Ennek a fióknak olyan jogosultsága is van, amely neked nincs, ezért a bejelentkezési zárolását nem oldhatod fel. Kérj meg rá egy adminisztrátort vagy egy felhasználókezelőt, akinek a fiók minden jogosultsága megvan!",
    // A reset of one's own two-factor sign-in: one turns it off on the own
    // account page, with the password and a code (ADR 0006 §6).
    "user.own_totp_reset":
      "A saját kétlépcsős azonosításodat itt nem állíthatod alaphelyzetbe. A Fiókom oldalon kapcsolhatod ki, a jelszavaddal és egy kóddal vagy helyreállító kóddal.",
    // The password rule (ADR 0006 §6).
    "password.too_short":
      "A jelszó túl rövid: legalább %{min} karakter legyen.",
    "password.too_long":
      "A jelszó túl hosszú: legfeljebb %{max} karakter lehet.",
    // A forced change that sends the current password again (ADR 0061 §1).
    "password.unchanged":
      "Az új jelszó nem lehet ugyanaz, mint a jelenlegi. Adj meg másik jelszót!",
    // Two-factor sign-in on the own account page (ADR 0006 §6). The first
    // three say that another tab or device changed the state meanwhile; the
    // page reads the state again by itself, so they ask for no reload. The
    // second is also the refusal of a reset on an account's page.
    "totp.already_enabled":
      "A kétlépcsős azonosítást közben bekapcsolták, például egy másik lapon.",
    "totp.not_enabled":
      "A kétlépcsős azonosítást közben kikapcsolták, például egy másik lapon.",
    "totp.not_started":
      "A beállítást újra kell kezdeni. Kattints a Bekapcsolás gombra!",
    "totp.code_malformed": "A kód hat számjegyből áll.",
    "totp.recovery_code_malformed":
      "A helyreállító kód tíz betűből és számjegyből áll.",
    // A wrong first code of a set-up; it is not counted as a failed sign-in.
    "totp.code_wrong":
      "A kód hibás. Írd be a hitelesítő alkalmazás által most mutatott kódot!",
    // Every reset link that sets no password, whatever the reason (ADR 0006
    // §5), and the reset page without a token.
    "reset.invalid_or_expired":
      "Ez a link érvénytelen vagy lejárt. Kérj új linket attól, akitől ezt kaptad!",
  } satisfies Record<ErrorCode, string>,
} as const satisfies MessageTree

/**
 * A nested message tree: every leaf is a polyglot phrase.
 *
 * Declared as an interface so it can refer to itself.
 */
export interface MessageTree {
  readonly [key: string]: string | MessageTree
}
