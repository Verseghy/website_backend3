//! The editors' sign-off sheet, `signoff.md` (data-migration.md §8.2,
//! §11.3), which every run writes into its report directory beside
//! `report.md` and `summary.json`.
//!
//! Staging is LAN-only and the run report stays private, so the editors
//! never see a report: the maintainer hands them this sheet, taken from a
//! staging dry-run report, and records in the private runbook who signed
//! and when (§8.2). Because a dry run lists every defect instance instead of
//! stopping at the first (ADR 0047), one sheet holds them all, but for the menu
//! items that the run refuses: D9's table leaves them out, because they get no
//! position, so D9 is signed from the sheet of a run that refused none of the
//! items without one (ADR 0139).
//!
//! The sheet lists, per defect whose detector ran, every instance with its
//! legacy row ids, the paths to open on the live site (`/posts/<id>`,
//! `/information/<slug>` and, for each label of a D8 group,
//! `/search/label/<id>`, ADR 0052) and the resolution the import proposes:
//! the entry's resolution where a valid entry covers the instance, otherwise
//! the defect's proposed default. It also lists the rows the editors fixed in
//! the source as their entry pins (D3), so they see what they signed. An
//! `N7-accept` entry that is no longer needed, because N7 now removes
//! nothing unplanned from the unchanged body it was signed for, is not an
//! instance and asks nothing of the editors: like a stale entry, it is the
//! maintainer's to remove, and only the report lists it (research:
//! DECISIONS R38 (D161)).
//!
//! The sheet is in Hungarian, because the editors who sign it are its only
//! readers outside staging: the maintainer chose "Hungarian sheet" on
//! 2026-11-15 (research: DECISIONS R38 (D163)). That covers every heading,
//! phrase and defect title ([`super::defects::DefectId::title`]), in the
//! terms of ADR 0021 §6, and the sheet's own wording for the fixed words and
//! for NULL ([`word_text`], [`null_text`]). Ids, paths, dates, digests and
//! the snapshot instant are written as in `report.md`, which stays in
//! English with `summary.json` and the resolution file, so a row of the
//! sheet is matched with its record there by the defect and the row ids. A
//! slice that adds text to the sheet writes it in Hungarian.
//!
//! Nothing else is on the sheet: no person's name, no content, no error
//! text and no path of the machine. Every cell comes from the types of
//! [`super::defects`], which cannot hold free text, or is a fixed phrase of
//! this module, and the tests check every line of every sheet a run can
//! write against that list.
//! A detector slice that needs another column adds it here, with its test.
//! D1, D5 and D7 add one ([`shows_current`]): beside the proposed
//! resolution, the date in the current database, a post's for D1 and D5,
//! which is what the entry's `expect_date` records and what the editors
//! compare with the live site, and a canteen day's for D7, by which the
//! editors find the day, since the live site shows a canteen week, never one
//! day. A draft has no page there (the live site shows it only through its
//! preview link, whose token never goes on the sheet), so its paths cell is
//! [`NOTHING`].
//!
//! The one place with content is D6's menus side by side
//! ([`DuplicateMenus`], data-migration.md §8.1, §8.2): below the D6 table,
//! each date's days in columns headed by their ids, with the names of their
//! dishes in the order of the slots that the import gives them, so the
//! editors see which day to keep. The dish names are what the public site
//! already shows and hold no person's name, and they go on this sheet only,
//! never into the Defects part, `report.md` or `summary.json` (ADR 0047 §3):
//! the canteen step hands them over beside the part, in
//! `report::ReportParts::duplicate_menus`. A name is written through
//! [`escape_cell`] like every other cell, so it cannot add a line or a cell
//! of its own, and the line check accepts exactly the menu lines of the
//! dates that the D6 table lists.
//!
//! D10's table has a paragraph above it ([`section_text`]): its rule reads the
//! menu and the website's own links, not those in the texts, so a post or
//! another page may still link a listed page, and the editors hear that before
//! they hide one. D9's has one too: its rows are the menu items of one
//! menücsoport, whose order is what the editors approve, so the paragraph says
//! how to compare it with the live site.
//!
//! D2's table says above its rows that the editors name the author of each post,
//! and that the proposed „Szerkesztőség” is for a post whose author nobody
//! knows; D3's says that the editors set the index image themselves, in the
//! current admin and before the final dump, because the import cannot choose
//! one. Neither table has a column of its own: §8.2 names none, and an author
//! is on the sheet as an id, never by name.
//!
//! After the defects come two lists that are no defects ([`BodyLists`], ADR
//! 0114, data-migration.md §7.1, §13 item 4), each with a table for the posts
//! and one for the pages (ADR 0138): the bodies that still name the host that
//! no longer exists, and the bodies with images that have no alternative
//! text. The import changes neither, so there is nothing to approve; the
//! editors choose which of them they fix in the current admin before the
//! final dump, and the rest is imported as it is (research: DECISIONS R9
//! (D61)). Each row holds the id of the post or the page, its path and, as its
//! only other cell, a number of occurrences or the images' places: never a
//! link, a file name or a word of the body. A place counts the images that
//! the import keeps, which is what the normaliser sees at its end, so the
//! list's text says that an image can stand further back in the current
//! admin. A run that stopped before it had read the bodies has no such list,
//! one that stopped between the posts' and the pages' has no table of the
//! pages, and the sheet of either says that it stopped.

use std::{collections::BTreeMap, fmt::Write as _, num::NonZeroU32};

use chrono::{DateTime, NaiveDate, Utc};

use super::{
    authors::GENERIC_AUTHOR_NAME,
    defects::{
        DefectId, DefectOutcome, DefectRecord, DefectsPart, PublicPath, Subject, Value, Word,
        id_list,
    },
    options::format_instant,
    report::escape_cell,
};

/// The sheet's first line.
pub const TITLE: &str = "# Adathibák jóváhagyó lapja";

/// The heading row of a defect's table (the row ids, what to open on the
/// live site, the proposed resolution), and its separator; D1 and D5 have
/// [`DATE_TABLE_HEAD`] instead ([`table_head`]).
pub const TABLE_HEAD: &str =
    "| Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás |\n|---|---|---|\n";

/// The heading row of the tables of D1, D5 and D7, with the date in the
/// current database (a post's, a canteen day's) before the proposed
/// resolution, and its separator.
pub const DATE_TABLE_HEAD: &str = "| Azonosítók | Megnyitás az élő honlapon | Dátum a jelenlegi \
                                   adatbázisban | Javasolt megoldás |\n|---|---|---|---|\n";

/// What a cell shows when the instance has nothing for it: no row ids, or
/// no page to open on the live site.
pub const NOTHING: &str = "-";

/// NULL outside D1 and D5, such as a published post without an author
/// (D2), which the report and the resolution file write `none`.
pub const NO_VALUE: &str = "nincs";

/// NULL as a post's date (D1 and D5), which the report and the resolution
/// file write `none`: D5's proposed resolution, under which the draft
/// gets no date.
pub const NO_DATE: &str = "dátum nélkül";

/// The proposed resolution of a defect that is imported unchanged (D4, D7).
pub const IMPORTED_UNCHANGED: &str = "változatlanul átvéve";

/// The proposed resolution of an instance that no valid entry resolves and
/// whose defect has no default.
pub const EDITORS_DECIDE: &str = "nincs alapértelmezett megoldás: a szerkesztők döntenek";

/// The proposed resolution of a row that the editors fixed in the source
/// as its entry pins (D3): the import keeps the source value.
pub const FIXED_IN_SOURCE: &str = "a jelenlegi adatbázisban már javítva, a jóváhagyott módon";

/// What a defect's section says when its detector found no instance.
pub const NO_INSTANCE: &str = "Az import nem talált ilyen esetet.";

/// What follows a D6 date in the heading of its menus side by side:
/// `### 2022-04-01: a menzanapok ételei egymás mellett` ("the canteen days'
/// dishes side by side"). The date comes first, because the right Hungarian
/// suffix after it depends on how it is read aloud. The phrase says „étel”
/// and „menzanap”, never „menü”, which the legacy admin used for a single
/// dish (ADR 0021 §6).
pub const MENUS_HEADING: &str = "a menzanapok ételei egymás mellett";

/// What a column of the D6 menus shows in a slot that its day has no dish
/// for, as other cells do: the day has fewer dishes than another day on its
/// date.
pub const NO_DISH: &str = NOTHING;

/// What a column of the D6 menus shows for a link to a dish that the legacy
/// `canteen_menus` does not have: the foreign key refuses the link, but the
/// editors still see that the day names one.
pub const MISSING_DISH: &str = "nem létező étel";

/// What a column of the D6 menus shows for a dish whose name is empty or
/// only white space, which refuses the dish's row: an empty cell would read
/// as no dish at all.
pub const BLANK_DISH: &str = "üres nevű étel";

/// What stands above the table of D10, whose rule reads the menu and the
/// website's own links (`super::pages::SITE_LINKED_SLUGS`): that a text may
/// still link a listed page, which the editors have to know before they ask
/// to hide it, and what becomes of each page (data-migration.md §8.1;
/// research: DECISIONS R88 (D398)).
pub const UNLINKED_PAGES_TEXT: &str = "Ezekre az oldalakra nem mutat sem menüpont, sem a honlap \
                                       fejlécének, láblécének vagy partnerbannereinek állandó \
                                       hivatkozása. Az import a szövegekben lévő hivatkozásokat \
                                       nem vizsgálja, ezért egy bejegyzés vagy egy másik oldal \
                                       szövegéből még vezethet hivatkozás egy ilyen oldalra. Az \
                                       oldalak a címükön jelenleg is megnyithatók, ezért az \
                                       import mindegyiket közzétéve veszi át, kivéve azokat, \
                                       amelyekről a szerkesztők azt kérik, hogy rejtettek \
                                       legyenek.";

/// What stands above the table of D2: that every post needs an author, who
/// the proposed one is, and that a number is an author's id, because the sheet
/// holds no person's name (data-migration.md §8.1, §8.2; confirmed as written:
/// research: DECISIONS R90 (D414)).
pub const MISSING_AUTHORS_TEXT: &str = "Ezeknek a közzétett bejegyzéseknek nincs szerzőjük, az új \
                                        honlapon viszont minden közzétett bejegyzésnek van. A \
                                        szerkesztők mindegyiknél megírják, ki a szerzője. Ha ezt \
                                        már senki sem tudja, a bejegyzés szerzője a \
                                        „Szerkesztőség” lesz: ha van pontosan ilyen nevű szerző, \
                                        akkor ő, ha nincs, az import felvesz egyet. Ha a javasolt \
                                        megoldás egy szám, az a megadott szerző azonosítója.";

/// What stands above the table of D3: that the editors choose the image and
/// set it themselves, and until when (data-migration.md §8.1; confirmed as
/// written: research: DECISIONS R90 (D415)).
pub const MISSING_INDEX_IMAGES_TEXT: &str = "Ezeknek a közzétett bejegyzéseknek hiányzik vagy \
                                             eredetileg hiányzott az indexképük. Az import nem tud \
                                             képet választani, és közzétett bejegyzést indexkép \
                                             nélkül nem vesz át. Ahol a kép még hiányzik, ott a \
                                             szerkesztők választanak egyet, és az átállás előtt \
                                             beállítják a jelenlegi adminisztrációs felületen.";

/// What stands above the table of D9, whose rows are the menu items without a
/// position of one menücsoport, or of the top level: that the proposed
/// resolution is their order, and how the editors compare it with the live
/// site (data-migration.md §8.1; confirmed as written: research: DECISIONS
/// R89 (D405)).
pub const UNPOSITIONED_ITEMS_TEXT: &str = "Ezeknek a menüpontoknak a jelenlegi adatbázisban nincs \
                                           rögzített helyük, ezért az élő honlap a menücsoportjuk \
                                           elején, a többi menüpont előtt mutatja őket. Minden sor \
                                           egy menücsoport vagy a felső szint ilyen \
                                           menüpontjait sorolja fel. A javasolt megoldás a \
                                           menüpontok sorrendje: az import ebben a sorrendben \
                                           teszi őket a menücsoport elejére. A szerkesztők az élő \
                                           honlapon ellenőrzik, hogy a menüpontok ott is ebben a \
                                           sorrendben állnak-e. A megnyitandó oldalak ugyanezt a \
                                           sorrendet követik; az a menüpont, amely nem \
                                           információs oldalra mutat, nem szerepel köztük.";

/// The line for a run that reached its end after one or more detectors.
pub const COMPLETE: &str =
    "Az import minden olyan adathibát ellenőrzött, amelyet a jelenlegi verziója felismer.";

/// The line for a run that stopped after one or more detectors.
pub const INCOMPLETE: &str = "Az import leállt, mielőtt minden adathibát ellenőrzött volna, ezért \
                              a lapról hiányozhatnak esetek; a leállás okát a futás jelentése \
                              írja le.";

/// The line for a run that reached its end in a build without detectors.
pub const NO_DETECTOR: &str = "Az import jelenlegi verziója még egyetlen adathibát sem ismer fel, \
                               ezért a lapon nincs eset.";

/// The line for a run that stopped before its first detector.
pub const STOPPED_FIRST: &str = "Az import leállt, mielőtt akár egyetlen adathibát is ellenőrzött \
                                 volna, ezért a lapon nincs eset; a leállás okát a futás \
                                 jelentése írja le.";

/// The heading of the first list of the bodies: the occurrences of the host
/// that no longer exists, which N6 leaves (data-migration.md §7.1).
pub const DEAD_HOST_HEADING: &str = "Hivatkozások a megszűnt backend.verseghy-gimnazium.net címre";

/// What the editors can do about the first list.
pub const DEAD_HOST_TEXT: &str = "Ezeknek a bejegyzéseknek és oldalaknak a törzsszövegében \
                                  szerepel a backend.verseghy-gimnazium.net cím, amely már nem \
                                  működik. Az import csak a feltöltött fájlokra mutató \
                                  hivatkozásokat javítja, az itt megszámolt előfordulásokat nem. A \
                                  szerkesztők döntik el, hogy ezek közül melyeket javítják az \
                                  átállás előtt a jelenlegi adminisztrációs felületen; a többi \
                                  változatlanul kerül át.";

/// The heading row of the first list's tables and its separator.
pub const DEAD_HOST_TABLE_HEAD: &str =
    "| Azonosító | Megnyitás az élő honlapon | Előfordulások száma |\n|---|---|---|\n";

/// The heading of the second list of the bodies: the images without
/// alternative text (data-migration.md §7.1).
pub const WITHOUT_ALT_HEADING: &str = "Képek alternatív szöveg nélkül";

/// What the editors can do about the second list, and which images its
/// places count ([`ImagesBody::positions`]). The new editor asks for the text
/// at the next save that changes the body of the post or the page, not at one
/// that changes only another field (ADR 0013 §2, as ADR 0129 amends it).
pub const WITHOUT_ALT_TEXT: &str = "Ezeknek a bejegyzéseknek és oldalaknak a törzsszövegében \
                                    olyan kép van, amelynek nincs alternatív szövege. A táblázatok \
                                    utolsó oszlopa azt mutatja, hányadik képről van szó azok \
                                    közül, amelyeket az import megtart. Az elhagyott képek \
                                    (például a más honlapról betöltöttek) nem számítanak bele, \
                                    ezért a jelenlegi adminisztrációs felületen a kép hátrébb is \
                                    állhat. A szerkesztők döntik el, hogy ezek közül melyeket \
                                    pótolják az átállás előtt a jelenlegi adminisztrációs \
                                    felületen; a többi kép alternatív szöveg nélkül kerül át, és \
                                    az új felület a bejegyzés vagy az oldal törzsszövegének \
                                    következő módosításakor kéri azt.";

/// The heading row of the second list's tables and its separator.
pub const WITHOUT_ALT_TABLE_HEAD: &str =
    "| Azonosító | Megnyitás az élő honlapon | Képek sorszáma |\n|---|---|---|\n";

/// The heading of the posts' table of a list of the bodies.
pub const POSTS_HEADING: &str = "Bejegyzések";

/// The heading of the pages' table of a list of the bodies (ADR 0138), in the
/// word that [`UNLINKED_PAGES_TEXT`] uses too.
pub const PAGES_HEADING: &str = "Oldalak";

/// What stands in the place of the posts' table when it has no row.
pub const NO_POST: &str = "Az import nem talált ilyen bejegyzést.";

/// What stands in the place of the pages' table when it has no row.
pub const NO_PAGE: &str = "Az import nem talált ilyen oldalt.";

/// The introduction before the snapshot instant. No Hungarian suffix may
/// follow the instant, since the right one depends on how it is read aloud,
/// so [`INTRO_END`] goes on with a word of its own.
const INTRO_START: &str = "Ez a lap azokat az adathibákat sorolja fel, amelyeket az import a \
                           honlap jelenlegi adatbázisának ";

/// The introduction after the snapshot instant: what the sheet lists and
/// does not hold, and what the editors and the maintainer do with it. It
/// names the things that not every table shows alike: the date column of
/// D1, D5 and D7 ([`shows_current`]), the [`NOTHING`] in a draft's paths
/// cell, which the live site shows only through its preview link, the
/// [`EDITORS_DECIDE`] of a published D5 post without an entry, whose date
/// only the editors can give (research: DECISIONS R53 (D233)), D6's
/// proposed resolution, the id of the day that is kept, and D6's menus side
/// by side ([`DuplicateMenus`]), the one content on the sheet.
const INTRO_END: &str = " időpontú pillanatképében talált. Minden esetnél szerepelnek az érintett \
                         sorok azonosítói, az élő honlapon megnyitandó oldalak és az import által \
                         javasolt megoldás (data-migration.md §8.1, §8.2). A D1 és a D5 \
                         táblázatában a bejegyzés, a D7 táblázatában a menzanap jelenlegi \
                         adatbázisban tárolt dátuma is szerepel. Egy piszkozat az élő honlapon \
                         csak az előnézeti linkjével nyitható meg, és ez a link nem kerül a \
                         lapra, ezért piszkozatnál a megnyitandó oldal helyén „-” áll. Közzétett \
                         bejegyzés nem maradhat dátum nélkül, ezért ha a D5 táblázatában \
                         közzétett bejegyzés szerepel (ennek van megnyitandó oldala), annak \
                         dátumát a szerkesztők adják meg. A D6 táblázatában a javasolt megoldás \
                         a megtartott menzanap azonosítója; az azonos dátumú többi menzanap nem \
                         kerül át. A D6 táblázata alatt minden dátum menzanapjainak ételei \
                         egymás mellett állnak: oszloponként egy menzanap az azonosítójával, \
                         soronként az ételek nevei. A lapon nincsenek személynevek, és a D6 \
                         menzanapjainak ételnevein kívül nincs rajta tartalom. A szerkesztők \
                         minden esetet jóváhagynak, vagy megírják, min kell változtatni. Ha az \
                         import már feldolgozta a bejegyzések törzsszövegét, az adathibák után \
                         két további lista áll; ezekről a szerkesztők döntik el, mit javítanak \
                         az átállás előtt. Azt, \
                         hogy ki és mikor hagyta jóvá a lapot, a honlap üzemeltetője csak a nem \
                         nyilvános üzemeltetési leírásban rögzíti.";

/// One canteen day's menu, as D6's menus side by side show it: its id and
/// the names of its dishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DayMenu {
    /// The legacy day's id, which heads its column.
    pub day: NonZeroU32,
    /// The names of its dishes, in the order of the slots that the import
    /// gives them (course, then dish id); `None` for a link to a dish that
    /// the legacy `canteen_menus` does not have ([`MISSING_DISH`]).
    pub dishes: Vec<Option<String>>,
}

/// The menus of the canteen days that share a date (D6), by date, each
/// date's days by id: what the sign-off sheet shows below the D6 table, and
/// nothing else does (ADR 0047 §3; the module documentation).
///
/// The canteen step builds it from the legacy rows before D6's detector
/// runs, for every date with more than one day, so that a run that stops at
/// D6 still shows them; the sheet shows the dates that its D6 table lists.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DuplicateMenus(BTreeMap<NaiveDate, Vec<DayMenu>>);

impl DuplicateMenus {
    /// The menus of `menus`, each date's days sorted by id; a date with no
    /// day is left out.
    ///
    /// - `menus`: the days of each date, in any order.
    #[must_use]
    pub fn new(menus: BTreeMap<NaiveDate, Vec<DayMenu>>) -> Self {
        Self(
            menus
                .into_iter()
                .filter(|(_, days)| !days.is_empty())
                .map(|(date, mut days)| {
                    days.sort_by_key(|menu| menu.day);
                    (date, days)
                })
                .collect(),
        )
    }

    /// The menus of the days on `date`, by id, or `None` when no menu of
    /// the date was handed over.
    ///
    /// - `date`: a D6 date.
    #[must_use]
    pub fn get(&self, date: NaiveDate) -> Option<&[DayMenu]> {
        self.0.get(&date).map(Vec::as_slice)
    }

    /// Whether no date has menus.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// A post or a page whose body still names the host that no longer exists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeadHostBody {
    /// The id of the post or the page.
    pub id: NonZeroU32,
    /// Where the live site shows it, or `None` where there is nothing to
    /// open: a draft, and a page whose slug is no address.
    pub path: Option<PublicPath>,
    /// How many times the body names the host, in links and in text.
    pub occurrences: usize,
}

/// A post or a page with images that have no usable alternative text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagesBody {
    /// The id of the post or the page.
    pub id: NonZeroU32,
    /// Where the live site shows it, as in [`DeadHostBody::path`].
    pub path: Option<PublicPath>,
    /// The images' places among the images of the body that the import
    /// keeps, from 1. One that it drops does not count, so an image can
    /// stand further back in the current admin; the sheet says so.
    pub positions: Vec<usize>,
}

/// The rows that the bodies of one table, the posts' or the pages', give the
/// two lists. Their types hold ids, public paths and numbers only, so no text
/// of a body can reach the sheet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ListedBodies {
    /// The bodies that name the dead host, by id.
    pub dead_host: Vec<DeadHostBody>,
    /// The bodies with images without alternative text, by id.
    pub without_alt: Vec<ImagesBody>,
}

/// The two lists of the bodies on the sheet (ADR 0114, ADR 0138; the module
/// documentation). The import takes the posts before the pages, so a run that
/// stops between them has the posts' rows alone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BodyLists {
    /// The posts' rows of both lists.
    pub posts: ListedBodies,
    /// The pages' rows of both lists, or `None` for a run that stopped before
    /// it had normalised the pages' bodies: the sheet then has no table of
    /// the pages, because one without a row would say that no page is listed.
    pub pages: Option<ListedBodies>,
}

/// Writes the sign-off sheet of a run.
///
/// - `snapshot_at`: the run's `snapshot_at`, the moment of the source the
///   instances were found in.
/// - `defects`: the run's Defects part.
/// - `menus`: the menus of the canteen days that share a date, which the
///   canteen step handed over beside the part; the sheet shows those of the
///   dates that its D6 table lists, and no other.
/// - `bodies`: the two lists of the bodies, or `None` for a run that stopped
///   before it had normalised the posts'.
///
/// The defects come in the order of data-migration.md §8.1, each with one
/// table row per instance and per row fixed in the source as signed, in
/// subject order (D1's, D5's and D7's with the date in the current
/// database, [`shows_current`]); a stale entry (its row is gone, no longer
/// has the defect, or holds another fix than the one signed) is the
/// maintainer's to fix, and an N7 entry that is no longer needed the
/// maintainer's to remove, so only the report lists them. The D6 table is
/// followed by the menus of each of its dates ([`menus_block`]), and the
/// tables of D2, D3, D9 and D10 come after a paragraph of their own
/// ([`section_text`]). The two lists of the bodies come last
/// ([`bodies_block`]).
#[must_use]
pub fn render(
    snapshot_at: DateTime<Utc>,
    defects: &DefectsPart,
    menus: &DuplicateMenus,
    bodies: Option<&BodyLists>,
) -> String {
    let mut sheet = format!(
        "{TITLE}\n\n{INTRO_START}{}{INTRO_END}\n\n",
        format_instant(snapshot_at)
    );
    let mut checked = defects.checked().to_vec();
    checked.sort_unstable();
    sheet.push_str(match (checked.is_empty(), defects.is_complete()) {
        (false, true) => COMPLETE,
        (false, false) => INCOMPLETE,
        (true, true) => NO_DETECTOR,
        (true, false) => STOPPED_FIRST,
    });
    sheet.push('\n');
    for defect in checked {
        // Writing into a `String` cannot fail.
        let _ = write!(sheet, "\n## {defect}: {}\n\n", defect.title());
        let instances: Vec<&DefectRecord> = defects
            .records()
            .iter()
            .filter(|record| record.defect == defect && on_sheet(record))
            .collect();
        if instances.is_empty() {
            sheet.push_str(NO_INSTANCE);
            sheet.push('\n');
            continue;
        }
        if let Some(text) = section_text(defect) {
            let _ = write!(sheet, "{text}\n\n");
        }
        sheet.push_str(table_head(defect));
        for record in &instances {
            let _ = write!(
                sheet,
                "| {} | {} | ",
                escape_cell(&rows_cell(record)),
                escape_cell(&paths_cell(record))
            );
            if shows_current(defect) {
                let _ = write!(sheet, "{} | ", escape_cell(&current_cell(record)));
            }
            let _ = writeln!(sheet, "{} |", escape_cell(&proposed_cell(record)));
        }
        if defect == DefectId::D6 {
            for record in instances {
                if let Subject::CanteenDate(date) = record.subject
                    && let Some(days) = menus.get(date)
                {
                    sheet.push_str(&menus_block(date, days));
                }
            }
        }
    }
    if let Some(lists) = bodies {
        sheet.push_str(&bodies_block(lists));
    }
    sheet
}

/// The two lists of the bodies, each with its heading, what the editors can
/// do about it if it has a row, and a table for the posts and one for the
/// pages ([`body_list`]).
///
/// - `lists`: the lists.
#[must_use]
pub fn bodies_block(lists: &BodyLists) -> String {
    let dead_host = |bodies: &ListedBodies| {
        bodies
            .dead_host
            .iter()
            .map(|row| body_row(row.id, row.path.as_ref(), &row.occurrences.to_string()))
            .collect()
    };
    let without_alt = |bodies: &ListedBodies| {
        bodies
            .without_alt
            .iter()
            .map(|row| {
                let places: Vec<String> = row.positions.iter().map(ToString::to_string).collect();
                body_row(row.id, row.path.as_ref(), &places.join(", "))
            })
            .collect()
    };
    [
        body_list(
            [DEAD_HOST_HEADING, DEAD_HOST_TEXT, DEAD_HOST_TABLE_HEAD],
            lists,
            dead_host,
        ),
        body_list(
            [
                WITHOUT_ALT_HEADING,
                WITHOUT_ALT_TEXT,
                WITHOUT_ALT_TABLE_HEAD,
            ],
            lists,
            without_alt,
        ),
    ]
    .concat()
}

/// One list of the bodies: its heading, its text if a table has a row, then
/// the posts' table and, for a run that got to them, the pages', each under
/// its own heading and with one row per body, or the sentence that there is
/// none ([`NO_POST`], [`NO_PAGE`]).
///
/// - `heading`, `text`, `head`: the list's heading, what the editors can do
///   about it, and the heading row of its tables.
/// - `lists`: the rows of both lists.
/// - `rows`: writes the rows that one table's bodies give this list.
fn body_list(
    [heading, text, head]: [&str; 3],
    lists: &BodyLists,
    rows: impl Fn(&ListedBodies) -> String,
) -> String {
    let tables: Vec<(&str, &str, String)> = [
        (POSTS_HEADING, NO_POST, Some(&lists.posts)),
        (PAGES_HEADING, NO_PAGE, lists.pages.as_ref()),
    ]
    .into_iter()
    .filter_map(|(name, none, bodies)| Some((name, none, rows(bodies?))))
    .collect();
    let mut list = format!("\n## {heading}\n");
    // Writing into a `String` cannot fail.
    if tables.iter().any(|(_, _, rows)| !rows.is_empty()) {
        let _ = write!(list, "\n{text}\n");
    }
    for (name, none, rows) in tables {
        let _ = if rows.is_empty() {
            write!(list, "\n### {name}\n\n{none}\n")
        } else {
            write!(list, "\n### {name}\n\n{head}{rows}")
        };
    }
    list
}

/// A row of a list of the bodies: the id of the post or the page, its path on
/// the live site, or [`NOTHING`] where that has nothing to open, and the
/// list's own cell.
fn body_row(id: NonZeroU32, path: Option<&PublicPath>, cell: &str) -> String {
    let path = path.map_or_else(|| NOTHING.to_owned(), ToString::to_string);
    format!(
        "| {id} | {} | {} |\n",
        escape_cell(&path),
        escape_cell(cell)
    )
}

/// The menus of the canteen days on one D6 date, side by side: a heading
/// with the date ([`MENUS_HEADING`]), a table whose columns are the days,
/// headed by their ids, and one row per slot with each day's dish there, or
/// [`NO_DISH`]; at least one row, also when no day has a dish. Every name
/// goes through [`escape_cell`], so it stays in its cell.
///
/// - `date`: the date the days share.
/// - `days`: their menus, in column order.
#[must_use]
pub fn menus_block(date: NaiveDate, days: &[DayMenu]) -> String {
    let mut block = format!("\n### {}: {MENUS_HEADING}\n\n", Value::Date(date));
    let ids: Vec<String> = days.iter().map(|menu| menu.day.to_string()).collect();
    block.push_str(&menu_row(&ids));
    block.push_str(&menu_row(&vec!["---".to_owned(); days.len()]));
    let slots = days
        .iter()
        .map(|menu| menu.dishes.len())
        .max()
        .unwrap_or(0)
        .max(1);
    for slot in 0..slots {
        let cells: Vec<String> = days
            .iter()
            .map(|menu| match menu.dishes.get(slot) {
                None => NO_DISH.to_owned(),
                Some(None) => MISSING_DISH.to_owned(),
                Some(Some(name)) => dish_cell(name),
            })
            .collect();
        block.push_str(&menu_row(&cells));
    }
    block
}

/// A row of the D6 menus, `| a | b |`, its cells written as they are.
fn menu_row(cells: &[String]) -> String {
    format!("| {} |\n", cells.join(" | "))
}

/// A dish name as a cell of the D6 menus: escaped ([`escape_cell`]), or
/// [`BLANK_DISH`] when nothing but white space is left of it.
fn dish_cell(name: &str) -> String {
    let cell = escape_cell(name);
    if cell.trim().is_empty() {
        BLANK_DISH.to_owned()
    } else {
        cell
    }
}

/// Whether the table of `defect` shows the source value beside the
/// proposed one: D1 and D5 show the post's date in the current database,
/// which is the precondition the editors sign, and D7 the canteen day's
/// date, by which the editors find a day that the live site shows only
/// within its week. The match names every defect, so a new detector says
/// whether its table needs the column.
///
/// - `defect`: the defect whose table is written.
#[must_use]
pub const fn shows_current(defect: DefectId) -> bool {
    match defect {
        DefectId::D1 | DefectId::D5 | DefectId::D7 => true,
        DefectId::D2
        | DefectId::D3
        | DefectId::D4
        | DefectId::D6
        | DefectId::D8
        | DefectId::D9
        | DefectId::D10
        | DefectId::N7 => false,
    }
}

/// The heading row and separator of the table of `defect`:
/// [`DATE_TABLE_HEAD`] where it [`shows_current`], [`TABLE_HEAD`]
/// otherwise.
///
/// - `defect`: the defect whose table is written.
#[must_use]
pub const fn table_head(defect: DefectId) -> &'static str {
    if shows_current(defect) {
        DATE_TABLE_HEAD
    } else {
        TABLE_HEAD
    }
}

/// What stands above the table of `defect` beside its heading, or `None`
/// where the introduction and the heading say all that the editors need. The
/// match names every defect, so a new detector says whether its rows need a
/// word of their own.
///
/// - `defect`: the defect whose table is written.
#[must_use]
pub const fn section_text(defect: DefectId) -> Option<&'static str> {
    match defect {
        DefectId::D2 => Some(MISSING_AUTHORS_TEXT),
        DefectId::D3 => Some(MISSING_INDEX_IMAGES_TEXT),
        DefectId::D9 => Some(UNPOSITIONED_ITEMS_TEXT),
        DefectId::D10 => Some(UNLINKED_PAGES_TEXT),
        DefectId::D1
        | DefectId::D4
        | DefectId::D5
        | DefectId::D6
        | DefectId::D7
        | DefectId::D8
        | DefectId::N7 => None,
    }
}

/// How the sheet words NULL in the table of `defect`: [`NO_DATE`] where the
/// value is a post's date (D1, D5), [`NO_VALUE`] otherwise. The match names
/// every defect, so a new detector says how its editors read a NULL.
///
/// - `defect`: the defect whose table is written.
#[must_use]
pub const fn null_text(defect: DefectId) -> &'static str {
    match defect {
        DefectId::D1 | DefectId::D5 => NO_DATE,
        DefectId::D2
        | DefectId::D3
        | DefectId::D4
        | DefectId::D6
        | DefectId::D7
        | DefectId::D8
        | DefectId::D9
        | DefectId::D10
        | DefectId::N7 => NO_VALUE,
    }
}

/// Whether `record` gets a row on the sheet: every instance, and every row
/// fixed in the source as signed; not a stale entry, nor an N7 entry that
/// is no longer needed, nor a menu level (D9) whose items without a position
/// are all left out of the run, because it has nothing to order (ADR 0139).
fn on_sheet(record: &DefectRecord) -> bool {
    let nothing_to_order = record.defect == DefectId::D9 && record.rows.is_empty();
    !nothing_to_order
        && !matches!(
            record.outcome,
            DefectOutcome::Stale | DefectOutcome::EntryUnused
        )
}

/// The row ids of an instance, `12, 13`, or [`NOTHING`].
fn rows_cell(record: &DefectRecord) -> String {
    if record.rows.is_empty() {
        NOTHING.to_owned()
    } else {
        id_list(&record.rows)
    }
}

/// The public paths of an instance, `/posts/12, /posts/13`, or
/// [`NOTHING`].
fn paths_cell(record: &DefectRecord) -> String {
    if record.paths.is_empty() {
        NOTHING.to_owned()
    } else {
        record
            .paths
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(", ")
    }
}

/// The source value of an instance ([`DefectRecord::found`]) as the sheet
/// words it ([`value_text`]), for a table that [`shows_current`]; a record
/// on the sheet always has one, else [`NOTHING`].
fn current_cell(record: &DefectRecord) -> String {
    record.found.as_ref().map_or_else(
        || NOTHING.to_owned(),
        |found| value_text(record.defect, found),
    )
}

/// The resolution the import proposes for an instance (the entry's
/// resolution or the defect's default, [`DefectRecord::proposed`]) as the
/// sheet words it ([`value_text`]), or a fixed phrase when it keeps the
/// source value.
fn proposed_cell(record: &DefectRecord) -> String {
    match (&record.proposed, record.outcome) {
        (_, DefectOutcome::Unchanged) => IMPORTED_UNCHANGED.to_owned(),
        (_, DefectOutcome::FixedInSource) => FIXED_IN_SOURCE.to_owned(),
        (Some(proposed), _) => value_text(record.defect, proposed),
        (None, _) => EDITORS_DECIDE.to_owned(),
    }
}

/// A value as the sheet shows it in the table of `defect`: NULL
/// ([`null_text`]) and the fixed words in Hungarian, everything else as the
/// report shows it. The match names every kind of value, so a new kind has
/// to say how the editors read it.
fn value_text(defect: DefectId, value: &Value) -> String {
    match value {
        Value::Null => null_text(defect).to_owned(),
        Value::Choice(word) => word_text(*word).to_owned(),
        // The column is the post's date. Whether the post is published, which
        // D5's precondition also compares, its paths cell shows: a published
        // post's page, none for a draft.
        Value::PostDate { date, .. } => date.map_or_else(
            || null_text(defect).to_owned(),
            |day| Value::Date(day).to_string(),
        ),
        // The order of the menu items, as the ids stand in the first column:
        // the two cells show one list.
        Value::ServedOrder(ids) => id_list(ids),
        Value::Id(_)
        | Value::Ids(_)
        | Value::Date(_)
        | Value::Instant(_)
        | Value::Sha256(_)
        | Value::IndexImage(_) => value.to_string(),
    }
}

/// A fixed word as the sheet shows it, in Hungarian; the report shows
/// [`Word::as_str`].
///
/// - `word`: the word of a proposed resolution.
#[must_use]
pub const fn word_text(word: Word) -> &'static str {
    match word {
        // The by-line that the post gets (data-migration.md §8.1, D2).
        Word::Generic => GENERIC_AUTHOR_NAME,
        // ADR 0021 §6's terms for a page's two states.
        Word::Published => "közzétéve",
        Word::Hidden => "rejtett",
        Word::Accepted => "elfogadva",
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use chrono::NaiveDate;
    use proptest::prelude::*;

    use super::*;
    use crate::domain::import_mysql::{
        canteen::{CountedDay, DuplicateDates, FewDishes},
        defects::{
            DefectDetector, DefectId, DefectRule, IndexImage, Instance, PageSlug, Proposal,
            PublicPath, Subject,
            testing::{N7Body, UnplannedRemovals, any_part},
        },
        menu_items::{Level, Unpositioned},
        options::Mode,
        pages::{PageFacts, Unlinked},
        post_dates::{EarlyDates, PostDay, SentinelDates},
        resolutions::{
            BodyRow, FileDigest, PostAuthor, PostIndexImage, ResolutionFile, is_index_image_path,
            parse,
        },
    };

    fn snapshot() -> DateTime<Utc> {
        DateTime::parse_from_rfc3339("2026-10-23T17:01:02Z")
            .expect("RFC 3339")
            .with_timezone(&Utc)
    }

    fn id(number: u32) -> NonZeroU32 {
        NonZeroU32::new(number).expect("a row id")
    }

    /// A legacy post as the D2 rule reads it, with the content and the
    /// names a real row holds: none of them may reach the sheet.
    struct Post {
        id: u32,
        title: &'static str,
        slug_of_a_page: &'static str,
        author: Option<&'static str>,
    }

    /// A D2 rule that reads posts with titles and author names.
    struct MissingAuthor;

    impl DefectRule for MissingAuthor {
        type Row = Post;
        type Entry = PostAuthor;
        type Resolution = ();
        const DEFECT: DefectId = DefectId::D2;

        fn detect(&self, rows: &[Post]) -> Vec<Instance<()>> {
            rows.iter()
                .filter(|row| row.author.is_none())
                .map(|row| {
                    // The rule sees the title, but an instance has no place
                    // for it.
                    assert_ne!(row.title, "");
                    let mut paths = vec![PublicPath::Post(id(row.id))];
                    paths.extend(PageSlug::new(row.slug_of_a_page).map(PublicPath::Page));
                    Instance::new(Subject::Post(id(row.id)), Value::Null)
                        .with_paths(paths)
                        .with_proposed(Proposal {
                            resolution: (),
                            shown: Value::Choice(Word::Generic),
                        })
                })
                .collect()
        }

        fn found(&self, _rows: &[Post], _subject: &Subject) -> Option<Value> {
            None
        }

        fn resolution(&self, entry: &PostAuthor) -> Proposal<()> {
            let _ = entry;
            Proposal {
                resolution: (),
                shown: Value::Id(id(7)),
            }
        }
    }

    fn rows() -> Vec<Post> {
        vec![
            Post {
                id: 55,
                title: "Synthetic title of post 55",
                slug_of_a_page: "felveteli",
                author: None,
            },
            Post {
                id: 61,
                title: "Another synthetic title",
                slug_of_a_page: "Not A Slug",
                author: None,
            },
            Post {
                id: 62,
                title: "A post that has its author",
                slug_of_a_page: "rolunk",
                author: Some("Próba Szerző"),
            },
        ]
    }

    #[test]
    fn the_sheet_lists_each_instance_with_rows_paths_and_proposed_resolution() {
        let signed = parse(
            "version = 1\n[[post_author]]\npost_id = 55\nexpect_author_id = \"none\"\nset_author \
             = 7\n",
        )
        .expect("a valid synthetic file");
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &signed)
            .run(&MissingAuthor, &rows(), &mut part)
            .expect("a dry run goes on");
        let _ = part.conclude();
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert_eq!(
            sheet,
            "# Adathibák jóváhagyó lapja\n\nEz a lap azokat az adathibákat sorolja fel, amelyeket \
             az import a honlap jelenlegi adatbázisának 2026-10-23T17:01:02Z időpontú \
             pillanatképében talált. Minden esetnél szerepelnek az érintett sorok azonosítói, az \
             élő honlapon megnyitandó oldalak és az import által javasolt megoldás \
             (data-migration.md §8.1, §8.2). A D1 és a D5 táblázatában a bejegyzés, a D7 \
             táblázatában a menzanap jelenlegi adatbázisban tárolt dátuma is szerepel. Egy \
             piszkozat az élő honlapon csak az előnézeti linkjével nyitható meg, és ez a link \
             nem kerül a lapra, ezért piszkozatnál a megnyitandó oldal helyén „-” áll. Közzétett \
             bejegyzés nem maradhat dátum nélkül, ezért ha a D5 táblázatában közzétett bejegyzés \
             szerepel (ennek van megnyitandó oldala), annak dátumát a szerkesztők adják meg. A \
             D6 táblázatában a javasolt megoldás a megtartott menzanap azonosítója; az azonos \
             dátumú többi menzanap nem kerül át. A D6 táblázata alatt minden dátum \
             menzanapjainak ételei egymás mellett állnak: oszloponként egy menzanap az \
             azonosítójával, soronként az ételek nevei. A lapon nincsenek személynevek, és a D6 \
             menzanapjainak ételnevein kívül nincs rajta tartalom. A szerkesztők minden esetet \
             jóváhagynak, vagy megírják, min kell változtatni. Ha az import már feldolgozta a \
             bejegyzések törzsszövegét, az adathibák után két további lista áll; ezekről a \
             szerkesztők döntik el, mit javítanak az átállás előtt. Azt, hogy ki és mikor hagyta jóvá \
             a lapot, a honlap üzemeltetője csak a nem nyilvános üzemeltetési leírásban \
             rögzíti.\n\nAz \
             import minden olyan adathibát ellenőrzött, amelyet a jelenlegi verziója \
             felismer.\n\n## D2: Közzétett bejegyzések \
             szerző nélkül\n\nEzeknek a közzétett bejegyzéseknek nincs szerzőjük, az új \
             honlapon viszont minden közzétett bejegyzésnek van. A szerkesztők mindegyiknél \
             megírják, ki a szerzője. Ha ezt már senki sem tudja, a bejegyzés szerzője a \
             „Szerkesztőség” lesz: ha van pontosan ilyen nevű szerző, akkor ő, ha nincs, az \
             import felvesz egyet. Ha a javasolt megoldás egy szám, az a megadott szerző \
             azonosítója.\n\n| Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás \
             |\n|---|---|---|\n| 55 | /posts/55, /information/felveteli | 7 |\n| 61 | /posts/61 | \
             Szerkesztőség |\n"
        );
        for row in rows() {
            assert!(!sheet.contains(row.title), "{sheet}");
        }
        assert!(!sheet.contains("Próba"), "{sheet}");
        assert!(!sheet.contains("Not A Slug"), "{sheet}");
    }

    #[test]
    fn the_unlinked_pages_come_after_what_their_rule_reads() {
        let facts = |number: u32, linked: bool| PageFacts {
            id: id(number),
            path: PageSlug::new(&format!("oldal-{number}")).map(PublicPath::Page),
            linked,
            updated_at: snapshot(),
        };
        let signed = parse(
            "version = 1\n[[page_hidden]]\npage_id = 7\nexpect_updated_at = \
             2026-10-23T17:01:02Z\n",
        )
        .expect("a valid synthetic file");
        let sheet = |pages: &[PageFacts], file: &ResolutionFile| {
            let mut part = DefectsPart::default();
            DefectDetector::new(Mode::DryRun, file)
                .run(&Unlinked, pages, &mut part)
                .expect("a dry run goes on");
            part.conclude().expect("D10's entries are optional");
            render(snapshot(), &part, &DuplicateMenus::default(), None)
        };
        let listed = sheet(&[facts(3, true), facts(5, false), facts(7, false)], &signed);
        let section = "\n## D10: Oldalak, amelyekre sehonnan nem mutat hivatkozás\n\n";
        assert!(
            listed.ends_with(&format!(
                "{section}{UNLINKED_PAGES_TEXT}\n\n| Azonosítók | Megnyitás az élő honlapon | \
                 Javasolt megoldás |\n|---|---|---|\n| 5 | /information/oldal-5 | közzétéve |\n\
                 | 7 | /information/oldal-7 | rejtett |\n"
            )),
            "{listed}"
        );
        // Without such a page there is nothing to explain.
        let empty = sheet(&[facts(3, true)], &ResolutionFile::default());
        assert!(
            empty.ends_with(&format!("{section}{NO_INSTANCE}\n")),
            "{empty}"
        );
    }

    /// A level of the menu under `parent` with the items `unpositioned`, each
    /// linking the page `oldal-<id>` but for `own_link`.
    fn level(parent: Option<u32>, unpositioned: &[u32], own_link: Option<u32>) -> Level {
        Level {
            parent: parent.map(id),
            unpositioned: unpositioned.iter().copied().map(id).collect(),
            numbered: vec![id(99)],
            paths: unpositioned
                .iter()
                .filter(|item| Some(**item) != own_link)
                .filter_map(|item| PageSlug::new(&format!("oldal-{item}")))
                .map(PublicPath::Page)
                .collect(),
        }
    }

    #[test]
    fn the_items_without_a_position_stand_in_the_order_that_the_editors_approve() {
        let signed = parse(
            "version = 1\n[[menu_unpositioned]]\nparent_id = 41\nexpect_null_lft = [42, 43, \
             44]\nserved_order = [42, 44, 43]\n",
        )
        .expect("a valid synthetic file");
        let sheet = |levels: &[Level], left_out: &[u32]| {
            let rule = Unpositioned {
                left_out: left_out.iter().copied().map(id).collect(),
            };
            let mut part = DefectsPart::default();
            DefectDetector::new(Mode::DryRun, &signed)
                .run(&rule, levels, &mut part)
                .expect("a dry run goes on");
            let _ = part.conclude();
            render(snapshot(), &part, &DuplicateMenus::default(), None)
        };
        // The top level is not signed: its order is the source's.
        let levels = [
            level(None, &[51, 50], None),
            level(Some(41), &[42, 44, 43], Some(44)),
        ];
        let listed = sheet(&levels, &[]);
        let section = "\n## D9: Menüpontok sorrendi hely nélkül\n\n";
        assert!(
            listed.ends_with(&format!(
                "{section}{UNPOSITIONED_ITEMS_TEXT}\n\n| Azonosítók | Megnyitás az élő honlapon | \
                 Javasolt megoldás |\n|---|---|---|\n| 51, 50 | /information/oldal-51, \
                 /information/oldal-50 | 51, 50 |\n| 42, 44, 43 | /information/oldal-42, \
                 /information/oldal-43 | 42, 44, 43 |\n"
            )),
            "{listed}"
        );
        assert_eq!(first_refused(&listed, &DuplicateMenus::default()), None);

        // Nobody orders an item that is left out (ADR 0139). A level of which
        // nothing is left has no row, and without a row there is nothing to
        // explain.
        let listed = sheet(&levels, &[42, 50, 51]);
        assert!(
            listed.contains(&format!("{section}{UNPOSITIONED_ITEMS_TEXT}\n")),
            "{listed}"
        );
        assert!(listed.ends_with("| 44, 43 |\n"), "{listed}");
        assert!(!listed.contains("\n| 5"), "{listed}");
        let listed = sheet(&levels, &[42, 43, 44, 50, 51]);
        assert!(
            listed.ends_with(&format!("{section}{NO_INSTANCE}\n")),
            "{listed}"
        );
    }

    #[test]
    fn the_sheet_says_how_far_the_run_got() {
        let empty = ResolutionFile::default();
        let mut part = DefectsPart::default();
        assert!(
            render(snapshot(), &part, &DuplicateMenus::default(), None)
                .ends_with(&format!("\n\n{STOPPED_FIRST}\n"))
        );
        part.conclude().expect("no problem");
        assert!(
            render(snapshot(), &part, &DuplicateMenus::default(), None)
                .ends_with(&format!("\n\n{NO_DETECTOR}\n"))
        );

        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::Apply, &empty)
            .run(&MissingAuthor, &[], &mut part)
            .expect("no instance");
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.ends_with(&format!(
                "\n\n{INCOMPLETE}\n\n## D2: Közzétett bejegyzések szerző nélkül\n\n{NO_INSTANCE}\n"
            )),
            "{sheet}"
        );
        part.conclude().expect("no problem");
        assert!(
            render(snapshot(), &part, &DuplicateMenus::default(), None)
                .contains(&format!("\n\n{COMPLETE}\n\n## D2: "))
        );
    }

    #[test]
    fn an_instance_without_a_default_and_an_unchanged_one_say_so() {
        // The synthetic part of the shared strategy covers both; here they
        // are named.
        struct NoDefault;
        impl DefectRule for NoDefault {
            type Row = Post;
            type Entry = PostAuthor;
            type Resolution = ();
            const DEFECT: DefectId = DefectId::D2;
            fn detect(&self, rows: &[Post]) -> Vec<Instance<()>> {
                MissingAuthor
                    .detect(rows)
                    .into_iter()
                    .map(|instance| Instance {
                        proposed: None,
                        ..instance
                    })
                    .collect()
            }
            fn found(&self, _rows: &[Post], _subject: &Subject) -> Option<Value> {
                None
            }
            fn resolution(&self, entry: &PostAuthor) -> Proposal<()> {
                MissingAuthor.resolution(entry)
            }
        }
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
            .run(&NoDefault, &rows(), &mut part)
            .expect("a dry run goes on");
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.contains(&format!("| 61 | /posts/61 | {EDITORS_DECIDE} |\n")),
            "{sheet}"
        );
    }

    #[test]
    fn a_row_fixed_in_the_source_is_listed_and_a_stale_entry_is_not() {
        // D3: post 70 got its index image in the current admin, as its
        // entry pins; post 71's entry pins an image the post no longer has.
        struct MissingIndexImage;
        impl DefectRule for MissingIndexImage {
            type Row = (u32, Option<&'static str>);
            type Entry = PostIndexImage;
            type Resolution = ();
            const DEFECT: DefectId = DefectId::D3;
            fn detect(&self, _rows: &[Self::Row]) -> Vec<Instance<()>> {
                Vec::new()
            }
            fn found(&self, rows: &[Self::Row], subject: &Subject) -> Option<Value> {
                let Subject::Post(post) = subject else {
                    return None;
                };
                rows.iter()
                    .find(|(id, _)| *id == post.get())
                    .map(|(_, image)| {
                        image
                            .and_then(IndexImage::new)
                            .map_or(Value::Null, Value::IndexImage)
                    })
            }
            fn resolution(&self, _entry: &PostIndexImage) -> Proposal<()> {
                Proposal {
                    resolution: (),
                    shown: Value::Null,
                }
            }
        }
        let image = "index/0123456789abcdef0123456789abcdef.jpg";
        let signed = parse(&format!(
            "version = 1\n[[post_index_image]]\npost_id = 70\nexpect_index_image = \
             \"{image}\"\n[[post_index_image]]\npost_id = 71\nexpect_index_image = \"{image}\"\n"
        ))
        .expect("a valid synthetic file");
        let rows = [(70, Some(image)), (71, None)];
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &signed)
            .run(&MissingIndexImage, &rows, &mut part)
            .expect("a dry run goes on");
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.ends_with(&format!(
                "## D3: Közzétett bejegyzések indexkép nélkül\n\n{MISSING_INDEX_IMAGES_TEXT}\n\n\
                 {TABLE_HEAD}| 70 | /posts/70 | {FIXED_IN_SOURCE} |\n"
            )),
            "{sheet}"
        );
        assert!(!sheet.contains("| 71 |"), "{sheet}");
    }

    #[test]
    fn an_n7_entry_no_longer_needed_is_not_on_the_sheet() {
        // Post 91's body is the one its entry was signed for, but N7 no
        // longer removes anything unplanned from it: the entry is no longer
        // needed (research: DECISIONS R38 (D161)), which asks nothing of
        // the editors. Post 92's body still has an unplanned removal that
        // its entry accepts, so the editors see it.
        let rows = [
            N7Body {
                row: BodyRow::Post(id(91)),
                source: "<p>91</p>",
                unplanned: false,
            },
            N7Body {
                row: BodyRow::Post(id(92)),
                source: "<p>92</p>",
                unplanned: true,
            },
        ];
        let signed = parse(&format!(
            "version = 1\n[[N7-accept]]\npost_id = 91\nexpect_content_sha256 = \"{}\"\n\
             [[N7-accept]]\npost_id = 92\nexpect_content_sha256 = \"{}\"\n",
            FileDigest::of(rows[0].source.as_bytes()),
            FileDigest::of(rows[1].source.as_bytes())
        ))
        .expect("a valid synthetic file");
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::Apply, &signed)
            .run(&UnplannedRemovals, &rows, &mut part)
            .expect("neither entry is a problem");
        assert_eq!(
            part.records()
                .iter()
                .map(|record| record.outcome)
                .collect::<Vec<_>>(),
            [DefectOutcome::EntryUnused, DefectOutcome::Covered]
        );
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.ends_with(&format!(
                "## N7: Nem tervezett törlések a törzsszöveg \
                 HTML-tisztításakor\n\n{TABLE_HEAD}| 92 | /posts/92 | elfogadva |\n"
            )),
            "{sheet}"
        );
        assert!(!sheet.contains("| 91 |"), "{sheet}");
    }

    #[test]
    fn the_date_tables_show_the_current_date_beside_the_proposed_one() {
        let day = |text: &str| NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date");
        let post = |number, created_at: &str, date: &str, published| PostDay {
            id: id(number),
            created_at: created_at.parse().expect("RFC 3339"),
            date: Some(day(date)),
            published,
        };
        // public-api.md §17.2: a published D1 post, a D1 draft, a D5 draft,
        // and two published D5 posts (research: DECISIONS R53 (D233)), one
        // signed with the date it keeps and one without an entry, whose
        // date only the editors can give; post 23 has a D1 entry whose
        // precondition no longer holds.
        let rows = [
            post(21, "2021-10-01T10:00:00Z", "2021-09-30", true),
            post(22, "2019-03-01T08:00:00Z", "2019-03-02", false),
            post(23, "2020-06-01T08:00:00Z", "2020-06-02", true),
            post(65, "2023-05-01T08:00:00Z", "1970-01-01", false),
            post(80, "2023-08-01T08:00:00Z", "1970-01-01", true),
            post(81, "2023-09-01T08:00:00Z", "1970-01-01", true),
        ];
        let signed = parse(
            "version = 1\n[[post_date_shift]]\npost_id = 21\nexpect_date = 2021-09-30\n\
             [[post_date_shift]]\npost_id = 23\nexpect_date = 2020-06-01\n\
             [[post_sentinel_date]]\npost_id = 80\nexpect_date = 1970-01-01\n\
             set_date = 2023-08-01\n",
        )
        .expect("a valid synthetic file");
        let mut part = DefectsPart::default();
        let detector = DefectDetector::new(Mode::DryRun, &signed);
        detector
            .run(&EarlyDates, &rows, &mut part)
            .expect("a dry run goes on");
        detector
            .run(&SentinelDates, &rows, &mut part)
            .expect("a dry run goes on");
        let _ = part.conclude();
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.ends_with(&format!(
                "\n\n## D1: Bejegyzések egy nappal korábbi dátummal\n\n| Azonosítók | Megnyitás az \
                 élő honlapon | Dátum a jelenlegi adatbázisban | Javasolt megoldás \
                 |\n|---|---|---|---|\n| 21 | /posts/21 | 2021-09-30 | 2021-10-01 |\n| 22 | - | \
                 2019-03-02 | 2019-03-03 |\n| 23 | /posts/23 | 2020-06-02 | 2020-06-03 |\n\n## D5: \
                 Bejegyzések helykitöltő dátummal (1970-01-01)\n\n| Azonosítók | Megnyitás az élő \
                 honlapon | Dátum a jelenlegi adatbázisban | Javasolt megoldás \
                 |\n|---|---|---|---|\n| 65 | - | 1970-01-01 | dátum nélkül |\n| 80 | /posts/80 | \
                 1970-01-01 | 2023-08-01 |\n| 81 | /posts/81 | 1970-01-01 | {EDITORS_DECIDE} |\n"
            )),
            "{sheet}"
        );
        // The intro says „nincsenek”; no table row says „nincs” for a
        // value: a post without a date is „dátum nélkül” here, and only the
        // phrase of the post whose date the editors give starts so.
        for line in sheet.lines().filter(|line| line.starts_with("| ")) {
            assert!(
                !line.replace(EDITORS_DECIDE, "").contains(NO_VALUE),
                "{line}"
            );
        }
        assert_eq!(first_refused(&sheet, &DuplicateMenus::default()), None);
    }

    #[test]
    fn null_and_the_fixed_words_are_hungarian_and_every_other_value_is_as_in_the_report() {
        // Research: DECISIONS R38 (D163). A new word needs its Hungarian
        // text here too.
        assert_eq!(
            Word::ALL.map(word_text),
            [GENERIC_AUTHOR_NAME, "közzétéve", "rejtett", "elfogadva"]
        );
        for defect in DefectId::ALL {
            for word in Word::ALL {
                assert_eq!(value_text(defect, &Value::Choice(word)), word_text(word));
            }
        }
        // NULL is a post without a date where the value is a post's date.
        assert_eq!(
            DefectId::ALL.map(|defect| value_text(defect, &Value::Null)),
            [
                "dátum nélkül",
                "nincs",
                "nincs",
                "nincs",
                "dátum nélkül",
                "nincs",
                "nincs",
                "nincs",
                "nincs",
                "nincs",
                "nincs",
            ]
        );
        let day = NaiveDate::from_ymd_opt(2019, 5, 2).expect("a date");
        // D5's post date shows as the date column does, a draft or a
        // published post alike: the paths cell tells them apart.
        for published in [false, true] {
            assert_eq!(
                value_text(
                    DefectId::D5,
                    &Value::PostDate {
                        date: None,
                        published
                    }
                ),
                "dátum nélkül"
            );
            assert_eq!(
                value_text(
                    DefectId::D5,
                    &Value::PostDate {
                        date: Some(day),
                        published
                    }
                ),
                "2019-05-02"
            );
        }
        let image = IndexImage::new("index/0123456789abcdef0123456789abcdef.jpg").expect("a path");
        for value in [
            Value::Id(id(7)),
            Value::Ids(vec![id(393), id(398)]),
            Value::Date(day),
            Value::Instant(snapshot()),
            Value::Sha256([0xab; 32]),
            Value::IndexImage(image),
        ] {
            for defect in DefectId::ALL {
                assert_eq!(value_text(defect, &value), value.to_string());
            }
        }
        // An order of menu items, as the ids stand in the row's first cell.
        assert_eq!(
            value_text(DefectId::D9, &Value::ServedOrder(vec![id(30), id(26)])),
            "30, 26"
        );
    }

    #[test]
    fn only_the_date_defects_have_the_current_date_column() {
        assert_eq!(
            DefectId::ALL.map(table_head),
            [
                DATE_TABLE_HEAD,
                TABLE_HEAD,
                TABLE_HEAD,
                TABLE_HEAD,
                DATE_TABLE_HEAD,
                TABLE_HEAD,
                DATE_TABLE_HEAD,
                TABLE_HEAD,
                TABLE_HEAD,
                TABLE_HEAD,
                TABLE_HEAD,
            ]
        );
        for defect in DefectId::ALL {
            assert_eq!(
                shows_current(defect),
                matches!(defect, DefectId::D1 | DefectId::D5 | DefectId::D7)
            );
        }
    }

    #[test]
    fn every_defect_title_and_status_phrase_is_hungarian() {
        // Research: DECISIONS R38 (D163). The other tests compare these with
        // the constants themselves, so only literals keep them Hungarian.
        assert_eq!(
            DefectId::ALL.map(DefectId::title),
            [
                "Bejegyzések egy nappal korábbi dátummal",
                "Közzétett bejegyzések szerző nélkül",
                "Közzétett bejegyzések indexkép nélkül",
                "Bejegyzések törzsszöveg nélkül",
                "Bejegyzések helykitöltő dátummal (1970-01-01)",
                "Többször szereplő menzanapok",
                "A 2-3 ételes szabálytól eltérő menzanapok",
                "Többször szereplő címkenevek",
                "Menüpontok sorrendi hely nélkül",
                "Oldalak, amelyekre sehonnan nem mutat hivatkozás",
                "Nem tervezett törlések a törzsszöveg HTML-tisztításakor",
            ]
        );
        assert_eq!(
            EDITORS_DECIDE,
            "nincs alapértelmezett megoldás: a szerkesztők döntenek"
        );
        assert_eq!(NO_INSTANCE, "Az import nem talált ilyen esetet.");
        assert_eq!(
            DATE_TABLE_HEAD,
            "| Azonosítók | Megnyitás az élő honlapon | Dátum a jelenlegi adatbázisban | Javasolt \
             megoldás |\n|---|---|---|---|\n"
        );
        assert_eq!((NO_VALUE, NO_DATE), ("nincs", "dátum nélkül"));
        assert_eq!(
            INCOMPLETE,
            "Az import leállt, mielőtt minden adathibát ellenőrzött volna, ezért a lapról \
             hiányozhatnak esetek; a leállás okát a futás jelentése írja le."
        );
        assert_eq!(
            NO_DETECTOR,
            "Az import jelenlegi verziója még egyetlen adathibát sem ismer fel, ezért a lapon \
             nincs eset."
        );
        assert_eq!(
            STOPPED_FIRST,
            "Az import leállt, mielőtt akár egyetlen adathibát is ellenőrzött volna, ezért a \
             lapon nincs eset; a leállás okát a futás jelentése írja le."
        );
    }

    #[test]
    fn every_paragraph_above_a_table_is_hungarian() {
        // Literals, as in the test above, for the same reason.
        assert_eq!(
            DefectId::ALL
                .map(section_text)
                .into_iter()
                .flatten()
                .collect::<Vec<_>>(),
            [
                "Ezeknek a közzétett bejegyzéseknek nincs szerzőjük, az új honlapon viszont minden \
                 közzétett bejegyzésnek van. A szerkesztők mindegyiknél megírják, ki a szerzője. Ha \
                 ezt már senki sem tudja, a bejegyzés szerzője a „Szerkesztőség” lesz: ha van \
                 pontosan ilyen nevű szerző, akkor ő, ha nincs, az import felvesz egyet. Ha a \
                 javasolt megoldás egy szám, az a megadott szerző azonosítója.",
                "Ezeknek a közzétett bejegyzéseknek hiányzik vagy eredetileg hiányzott az \
                 indexképük. Az import nem tud képet választani, és közzétett bejegyzést indexkép \
                 nélkül nem vesz át. Ahol a kép még hiányzik, ott a szerkesztők választanak egyet, \
                 és az átállás előtt beállítják a jelenlegi adminisztrációs felületen.",
                "Ezeknek a menüpontoknak a jelenlegi adatbázisban nincs rögzített helyük, ezért az \
                 élő honlap a menücsoportjuk elején, a többi menüpont előtt mutatja őket. Minden \
                 sor egy menücsoport vagy a felső szint ilyen menüpontjait sorolja fel. A javasolt \
                 megoldás a menüpontok sorrendje: az import ebben a sorrendben teszi őket a \
                 menücsoport elejére. A szerkesztők az élő honlapon ellenőrzik, hogy a menüpontok \
                 ott is ebben a sorrendben állnak-e. A megnyitandó oldalak ugyanezt a sorrendet \
                 követik; az a menüpont, amely nem információs oldalra mutat, nem szerepel köztük.",
                "Ezekre az oldalakra nem mutat sem menüpont, sem a honlap fejlécének, láblécének \
                 vagy partnerbannereinek állandó hivatkozása. Az import a szövegekben lévő \
                 hivatkozásokat nem vizsgálja, ezért egy bejegyzés vagy egy másik oldal \
                 szövegéből még vezethet hivatkozás egy ilyen oldalra. Az oldalak a címükön \
                 jelenleg is megnyithatók, ezért az import mindegyiket közzétéve veszi át, kivéve \
                 azokat, amelyekről a szerkesztők azt kérik, hogy rejtettek legyenek.",
            ]
        );
    }

    fn date(text: &str) -> NaiveDate {
        NaiveDate::parse_from_str(text, "%Y-%m-%d").expect("a date")
    }

    /// A day as D6 and D7 read it.
    fn counted(number: u32, day: &str, dishes: usize) -> CountedDay {
        CountedDay {
            id: id(number),
            date: date(day),
            dishes,
        }
    }

    /// The menu of day `number`.
    fn menu(number: u32, dishes: &[Option<&str>]) -> DayMenu {
        DayMenu {
            day: id(number),
            dishes: dishes.iter().map(|name| name.map(str::to_owned)).collect(),
        }
    }

    /// public-api.md §17.2's three pairs: identical menus resolved by an
    /// entry, differing menus resolved by an entry, and a pair without one,
    /// which takes the default in a dry run.
    fn duplicate_days() -> (Vec<CountedDay>, DuplicateMenus) {
        let rows = vec![
            counted(307, "2021-11-24", 2),
            counted(310, "2021-11-24", 2),
            counted(393, "2022-04-01", 2),
            counted(398, "2022-04-01", 3),
            counted(544, "2023-01-24", 1),
            counted(549, "2023-01-24", 0),
            counted(600, "2023-02-01", 2),
        ];
        let menus = DuplicateMenus::new(BTreeMap::from([
            (
                date("2021-11-24"),
                vec![
                    menu(310, &[Some("Gulyásleves"), Some("Rántott hús")]),
                    menu(307, &[Some("Gulyásleves"), Some("Rántott hús")]),
                ],
            ),
            (
                date("2022-04-01"),
                vec![
                    menu(393, &[Some("Húsleves"), Some("Pörkölt | nokedli")]),
                    menu(398, &[Some("Húsleves"), Some("Rakott *krumpli*"), None]),
                ],
            ),
            (
                date("2023-01-24"),
                vec![menu(544, &[Some(" \n")]), menu(549, &[])],
            ),
        ]));
        (rows, menus)
    }

    #[test]
    fn the_d6_table_lists_each_date_with_its_menus_side_by_side() {
        let (rows, menus) = duplicate_days();
        let signed = parse(
            "version = 1\n[[canteen_duplicate]]\ndate = 2021-11-24\nexpect_ids = [307, 310]\nkeep \
             = 307\n[[canteen_duplicate]]\ndate = 2022-04-01\nexpect_ids = [398, 393]\nkeep = \
             398\n",
        )
        .expect("a valid synthetic file");
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &signed)
            .run(&DuplicateDates, &rows, &mut part)
            .expect("a dry run goes on");
        assert!(part.conclude().is_err(), "2023-01-24 has no entry");
        let sheet = render(snapshot(), &part, &menus, None);
        assert!(
            sheet.ends_with(
                "\n\n## D6: Többször szereplő menzanapok\n\n| Azonosítók | Megnyitás az élő \
                 honlapon | Javasolt megoldás |\n|---|---|---|\n| 307, 310 | - | 307 |\n| 393, 398 \
                 | - | 398 |\n| 544, 549 | - | 544 |\n\n### 2021-11-24: a menzanapok ételei \
                 egymás mellett\n\n| 307 | 310 |\n| --- | --- |\n| Gulyásleves | Gulyásleves |\n| \
                 Rántott hús | Rántott hús |\n\n### 2022-04-01: a menzanapok ételei egymás \
                 mellett\n\n| 393 | 398 |\n| --- | --- |\n| Húsleves | Húsleves |\n| Pörkölt \\| \
                 nokedli | Rakott \\*krumpli\\* |\n| - | nem létező étel |\n\n### 2023-01-24: a \
                 menzanapok ételei egymás mellett\n\n| 544 | 549 |\n| --- | --- |\n| üres nevű \
                 étel | - |\n"
            ),
            "{sheet}"
        );
        assert_eq!(first_refused(&sheet, &menus), None);
        // The menus are content: without the D6 dates of the sheet, the line
        // check refuses them, and the Defects part never holds them.
        assert_eq!(
            first_refused(&sheet, &DuplicateMenus::default()),
            Some("### 2021-11-24: a menzanapok ételei egymás mellett")
        );
        assert!(!format!("{part:?}").contains("Gulyásleves"));
        // A date's menus show only below its D6 row: the menus of a date
        // that D6 does not list stay off the sheet.
        let mut alone = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &signed)
            .run(&DuplicateDates, &rows[..2], &mut alone)
            .expect("a dry run goes on");
        let sheet = render(snapshot(), &alone, &menus, None);
        assert!(sheet.contains("### 2021-11-24: "), "{sheet}");
        assert!(!sheet.contains("### 2022-04-01: "), "{sheet}");
        assert!(!sheet.contains("Húsleves"), "{sheet}");
        assert_eq!(first_refused(&sheet, &menus), None);
    }

    /// The words of `text`, lowercased, that start with „menü” and are
    /// not one of ADR 0021 §6's „menüpont” and „menücsoport” (the legacy
    /// admin called a dish „menü”, so the sheet never says it).
    fn menu_words(text: &str) -> Vec<String> {
        text.split(|c: char| !c.is_alphanumeric())
            .map(str::to_lowercase)
            .filter(|word| {
                word.starts_with("menü")
                    && !word.starts_with("menüpont")
                    && !word.starts_with("menücsoport")
            })
            .collect()
    }

    #[test]
    fn the_sheet_never_calls_a_dish_menu() {
        assert_eq!(
            menu_words("A menü, a menük és Menüje; a menüpontok és a menücsoport."),
            ["menü", "menük", "menüje"],
            "the check finds every form of the word but the two of ADR 0021 §6"
        );
        let mut phrases = vec![
            TITLE,
            TABLE_HEAD,
            DATE_TABLE_HEAD,
            NO_VALUE,
            NO_DATE,
            IMPORTED_UNCHANGED,
            EDITORS_DECIDE,
            FIXED_IN_SOURCE,
            NO_INSTANCE,
            MENUS_HEADING,
            NO_DISH,
            MISSING_DISH,
            BLANK_DISH,
            COMPLETE,
            INCOMPLETE,
            NO_DETECTOR,
            STOPPED_FIRST,
            INTRO_START,
            INTRO_END,
            DEAD_HOST_HEADING,
            DEAD_HOST_TEXT,
            DEAD_HOST_TABLE_HEAD,
            WITHOUT_ALT_HEADING,
            WITHOUT_ALT_TEXT,
            WITHOUT_ALT_TABLE_HEAD,
            POSTS_HEADING,
            PAGES_HEADING,
            NO_POST,
            NO_PAGE,
        ];
        phrases.extend(DefectId::ALL.map(section_text).into_iter().flatten());
        phrases.extend(DefectId::ALL.map(DefectId::title));
        phrases.extend(DefectId::ALL.map(table_head));
        phrases.extend(DefectId::ALL.map(null_text));
        phrases.extend(Word::ALL.map(word_text));
        for phrase in phrases {
            assert_eq!(menu_words(phrase), Vec::<String>::new(), "{phrase}");
        }
        // The D6 section as the sheet writes it, its headings included.
        let (rows, menus) = duplicate_days();
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::DryRun, &ResolutionFile::default())
            .run(&DuplicateDates, &rows, &mut part)
            .expect("a dry run goes on");
        let sheet = render(snapshot(), &part, &menus, None);
        assert!(sheet.contains("### 2021-11-24: "), "{sheet}");
        assert_eq!(menu_words(&sheet), Vec::<String>::new(), "{sheet}");
    }

    /// The path of the page at `slug`.
    fn page_path(slug: &str) -> Option<PublicPath> {
        PageSlug::new(slug).map(PublicPath::Page)
    }

    /// The rows of one table: each body's id, its path and, for the first
    /// list, its occurrences, for the second its places.
    fn listed(
        dead_host: &[(u32, Option<PublicPath>, usize)],
        without_alt: &[(u32, Option<PublicPath>, &[usize])],
    ) -> ListedBodies {
        ListedBodies {
            dead_host: dead_host
                .iter()
                .map(|(number, path, occurrences)| DeadHostBody {
                    id: id(*number),
                    path: path.clone(),
                    occurrences: *occurrences,
                })
                .collect(),
            without_alt: without_alt
                .iter()
                .map(|(number, path, positions)| ImagesBody {
                    id: id(*number),
                    path: path.clone(),
                    positions: positions.to_vec(),
                })
                .collect(),
        }
    }

    /// Two posts in each list, a published one and a draft, and two pages,
    /// one of them without an address, the other on both lists.
    fn body_lists() -> BodyLists {
        let post = Some(PublicPath::Post(id(12)));
        BodyLists {
            posts: listed(
                &[(12, post.clone(), 3), (14, None, 1)],
                &[(12, post, &[1, 3]), (20, None, &[2])],
            ),
            pages: Some(listed(
                &[(12, page_path("felveteli"), 2)],
                &[(12, page_path("felveteli"), &[4]), (30, None, &[1])],
            )),
        }
    }

    #[test]
    fn the_two_lists_of_the_bodies_come_last_with_ids_paths_and_numbers_only() {
        let part = DefectsPart::default();
        let menus = DuplicateMenus::default();
        let before = render(snapshot(), &part, &menus, None);
        assert!(
            !before.contains("\n## "),
            "no list before the bodies are read"
        );
        let sheet = render(snapshot(), &part, &menus, Some(&body_lists()));
        // The literals keep the lists Hungarian (research: DECISIONS R38
        // (D163)).
        assert_eq!(
            sheet.strip_prefix(&before),
            Some(
                "\n## Hivatkozások a megszűnt backend.verseghy-gimnazium.net címre\n\nEzeknek a \
                 bejegyzéseknek és oldalaknak a törzsszövegében szerepel a \
                 backend.verseghy-gimnazium.net cím, amely már nem működik. Az import csak a \
                 feltöltött fájlokra mutató hivatkozásokat javítja, az itt megszámolt \
                 előfordulásokat nem. A szerkesztők döntik el, hogy ezek közül melyeket javítják \
                 az átállás előtt a jelenlegi adminisztrációs felületen; a többi változatlanul \
                 kerül át.\n\n### Bejegyzések\n\n| Azonosító | Megnyitás az élő honlapon | \
                 Előfordulások száma |\n|---|---|---|\n| 12 | /posts/12 | 3 |\n| 14 | - | 1 \
                 |\n\n### Oldalak\n\n| Azonosító | Megnyitás az élő honlapon | Előfordulások \
                 száma |\n|---|---|---|\n| 12 | /information/felveteli | 2 |\n\n## Képek \
                 alternatív szöveg nélkül\n\nEzeknek a bejegyzéseknek és oldalaknak a \
                 törzsszövegében olyan kép van, amelynek nincs alternatív szövege. A táblázatok \
                 utolsó oszlopa azt mutatja, hányadik képről van szó azok közül, amelyeket az \
                 import megtart. Az elhagyott képek (például a más honlapról betöltöttek) nem \
                 számítanak bele, ezért a jelenlegi adminisztrációs felületen a kép hátrébb is \
                 állhat. A szerkesztők döntik el, hogy ezek közül melyeket pótolják az átállás \
                 előtt a jelenlegi adminisztrációs felületen; a többi kép alternatív szöveg \
                 nélkül kerül át, és az új felület a bejegyzés vagy az oldal törzsszövegének \
                 következő módosításakor kéri azt.\n\n### Bejegyzések\n\n| Azonosító | Megnyitás \
                 az élő honlapon | Képek sorszáma |\n|---|---|---|\n| 12 | /posts/12 | 1, 3 |\n| \
                 20 | - | 2 |\n\n### Oldalak\n\n| Azonosító | Megnyitás az élő honlapon | Képek \
                 sorszáma |\n|---|---|---|\n| 12 | /information/felveteli | 4 |\n| 30 | - | 1 \
                 |\n"
            )
        );
    }

    #[test]
    fn an_empty_table_says_so_and_the_pages_are_not_named_before_their_bodies_are_read() {
        // The run read the bodies of both and found nothing to list.
        let empty = |pages| BodyLists {
            pages,
            ..BodyLists::default()
        };
        assert_eq!(
            bodies_block(&empty(Some(ListedBodies::default()))),
            "\n## Hivatkozások a megszűnt backend.verseghy-gimnazium.net címre\n\n### \
             Bejegyzések\n\nAz import nem talált ilyen bejegyzést.\n\n### Oldalak\n\nAz import \
             nem talált ilyen oldalt.\n\n## Képek alternatív szöveg nélkül\n\n### \
             Bejegyzések\n\nAz import nem talált ilyen bejegyzést.\n\n### Oldalak\n\nAz import \
             nem talált ilyen oldalt.\n"
        );
        // It stopped before the pages' bodies: whether a page belongs on a
        // list is not known, so the sheet says nothing of the pages.
        assert_eq!(
            bodies_block(&empty(None)),
            "\n## Hivatkozások a megszűnt backend.verseghy-gimnazium.net címre\n\n### \
             Bejegyzések\n\nAz import nem talált ilyen bejegyzést.\n\n## Képek alternatív szöveg \
             nélkül\n\n### Bejegyzések\n\nAz import nem talált ilyen bejegyzést.\n"
        );
        let stopped = bodies_block(&BodyLists {
            pages: None,
            ..body_lists()
        });
        assert!(stopped.contains("| 12 | /posts/12 | 3 |\n"), "{stopped}");
        for of_the_pages in [PAGES_HEADING, NO_PAGE] {
            assert!(!stopped.contains(of_the_pages), "{stopped}");
        }
        // One page is enough for the text above the tables, which says what
        // the editors can do.
        let page_only = bodies_block(&empty(Some(listed(&[(5, page_path("menza"), 1)], &[]))));
        assert!(
            page_only.starts_with(&format!(
                "\n## {DEAD_HOST_HEADING}\n\n{DEAD_HOST_TEXT}\n\n### Bejegyzések\n\n{NO_POST}\n\n\
                 ### Oldalak\n\n{DEAD_HOST_TABLE_HEAD}| 5 | /information/menza | 1 |\n\n## "
            )),
            "{page_only}"
        );
        assert!(!page_only.contains(WITHOUT_ALT_TEXT), "{page_only}");
    }

    #[test]
    fn a_menus_block_holds_at_least_one_row_and_its_ids_head_the_columns() {
        let block = menus_block(date("2019-09-02"), &[menu(10, &[]), menu(11, &[])]);
        assert_eq!(
            block,
            "\n### 2019-09-02: a menzanapok ételei egymás mellett\n\n| 10 | 11 |\n| --- | --- \
             |\n| - | - |\n"
        );
        // Three days, the longest menu sets the rows; every name escaped.
        let block = menus_block(
            date("2019-09-03"),
            &[
                menu(1, &[Some("a\\b"), Some("`x`")]),
                menu(2, &[Some("[link](https://example.org)")]),
                menu(3, &[None, Some("<b>&amp;</b>"), Some("~~$1~~ _y_")]),
            ],
        );
        assert_eq!(
            block,
            "\n### 2019-09-03: a menzanapok ételei egymás mellett\n\n| 1 | 2 | 3 |\n| --- | --- \
             | --- |\n| a\\\\b | \\[link\\](https://example.org) | nem létező étel |\n| \\`x\\` \
             | - | \\<b>\\&amp;\\</b> |\n| - | - | \\~\\~\\$1\\~\\~ \\_y\\_ |\n"
        );
        assert_eq!(
            [NO_DISH, MISSING_DISH, BLANK_DISH, MENUS_HEADING],
            [
                "-",
                "nem létező étel",
                "üres nevű étel",
                "a menzanapok ételei egymás mellett"
            ]
        );
    }

    #[test]
    fn duplicate_menus_sort_each_date_s_days_and_leave_out_empty_dates() {
        let menus = DuplicateMenus::new(BTreeMap::from([
            (date("2021-11-24"), vec![menu(310, &[]), menu(307, &[])]),
            (date("2021-11-25"), Vec::new()),
        ]));
        assert_eq!(
            menus.get(date("2021-11-24")),
            Some([menu(307, &[]), menu(310, &[])].as_slice())
        );
        assert_eq!(menus.get(date("2021-11-25")), None);
        assert!(!menus.is_empty());
        assert!(DuplicateMenus::default().is_empty());
        assert!(DuplicateMenus::new(BTreeMap::from([(date("2021-11-25"), Vec::new())])).is_empty());
    }

    #[test]
    fn the_d7_table_shows_each_day_s_date() {
        let rows = [
            counted(15, "2019-09-02", 1),
            counted(16, "2019-09-03", 0),
            counted(17, "2019-09-04", 2),
        ];
        let mut part = DefectsPart::default();
        DefectDetector::new(Mode::Apply, &ResolutionFile::default())
            .run(&FewDishes, &rows, &mut part)
            .expect("D7 has no entries");
        part.conclude().expect("no problem");
        let sheet = render(snapshot(), &part, &DuplicateMenus::default(), None);
        assert!(
            sheet.ends_with(&format!(
                "\n\n## D7: A 2-3 ételes szabálytól eltérő menzanapok\n\n{DATE_TABLE_HEAD}| 15 | - \
                 | 2019-09-02 | {IMPORTED_UNCHANGED} |\n| 16 | - | 2019-09-03 | \
                 {IMPORTED_UNCHANGED} |\n"
            )),
            "{sheet}"
        );
        assert_eq!(first_refused(&sheet, &DuplicateMenus::default()), None);
    }

    /// Whether `cell` is a list of legacy ids, `12` or `12, 13`.
    fn is_id_list(cell: &str) -> bool {
        cell.split(", ").all(|id| {
            !id.is_empty()
                && id.bytes().all(|byte| byte.is_ascii_digit())
                && id.parse::<u32>().is_ok_and(|n| n > 0)
        })
    }

    /// Whether `cell` is a list of public paths.
    fn is_path_list(cell: &str) -> bool {
        cell.split(", ").all(|path| {
            path.strip_prefix("/posts/").is_some_and(is_id_list)
                || path
                    .strip_prefix("/information/")
                    .is_some_and(|slug| PageSlug::new(slug).is_some())
                || path.strip_prefix("/search/label/").is_some_and(is_id_list)
        })
    }

    /// Whether `cell` is a calendar day as the report writes it.
    fn is_day(cell: &str) -> bool {
        cell.len() == 10 && NaiveDate::parse_from_str(cell, "%Y-%m-%d").is_ok()
    }

    /// Whether `cell`, unescaped, is a value as [`value_text`] shows it in
    /// the table of `defect`.
    fn is_shown_value(defect: DefectId, cell: &str) -> bool {
        let text = cell.replace("\\[", "[").replace("\\]", "]");
        let hex = text.len() == 64
            && text
                .bytes()
                .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
        text == null_text(defect)
            || is_id_list(&text) && (defect == DefectId::D9 || !text.contains(','))
            || text
                .strip_prefix('[')
                .and_then(|rest| rest.strip_suffix(']'))
                .is_some_and(|ids| ids.is_empty() || is_id_list(ids))
            || is_day(&text)
            || (text.ends_with('Z') && DateTime::parse_from_rfc3339(&text).is_ok())
            || hex
            || is_index_image_path(&text)
            || Word::ALL.iter().any(|word| word_text(*word) == text)
    }

    /// The defect whose section `line` opens, if it is a section heading.
    fn heading(line: &str) -> Option<DefectId> {
        DefectId::ALL
            .into_iter()
            .find(|defect| line == format!("## {defect}: {}", defect.title()))
    }

    /// Whether `line` of a sheet is one of the lines the sheet may hold in
    /// the section of `defect`, `None` before the first section.
    fn allowed(defect: Option<DefectId>, line: &str) -> bool {
        let fixed = [TITLE, "", COMPLETE, INCOMPLETE, NO_DETECTOR, STOPPED_FIRST];
        if fixed.contains(&line) || heading(line).is_some() {
            return true;
        }
        if let Some(instant) = line
            .strip_prefix(INTRO_START)
            .and_then(|rest| rest.strip_suffix(INTRO_END))
        {
            return instant.ends_with('Z') && DateTime::parse_from_rfc3339(instant).is_ok();
        }
        // Everything else belongs to a defect's section, whose table has
        // the shape of its own head.
        let Some(defect) = defect else {
            return false;
        };
        if line == NO_INSTANCE
            || section_text(defect) == Some(line)
            || table_head(defect).lines().any(|head| head == line)
        {
            return true;
        }
        let Some(cells) = line
            .strip_prefix("| ")
            .and_then(|rest| rest.strip_suffix(" |"))
        else {
            return false;
        };
        let cells: Vec<&str> = cells.split(" | ").collect();
        let (rows, paths, current, proposed) = match (shows_current(defect), cells.as_slice()) {
            (false, [rows, paths, proposed]) => (rows, paths, None, proposed),
            (true, [rows, paths, current, proposed]) => (rows, paths, Some(current), proposed),
            _ => return false,
        };
        (*rows == NOTHING || is_id_list(rows))
            && (*paths == NOTHING || is_path_list(paths))
            // A post's date in the current database, or none.
            && current.is_none_or(|current| *current == NO_DATE || is_day(current))
            && ([IMPORTED_UNCHANGED, EDITORS_DECIDE, FIXED_IN_SOURCE].contains(proposed)
                || is_shown_value(defect, proposed))
    }

    /// The heading of the D6 menus of `date`, as the sheet writes it.
    fn menus_heading(date: NaiveDate) -> String {
        format!("### {}: {MENUS_HEADING}", date.format("%Y-%m-%d"))
    }

    /// The table lines that the D6 menus of `days` may hold, written out
    /// here apart from [`menus_block`]: the days' ids, the separator, then
    /// one line per slot, each day's dish there as the sheet shows it.
    fn menu_lines(days: &[DayMenu]) -> Vec<String> {
        let row = |cells: Vec<String>| format!("| {} |", cells.join(" | "));
        let slots = days
            .iter()
            .map(|menu| menu.dishes.len())
            .max()
            .unwrap_or(0)
            .max(1);
        let mut lines = vec![
            row(days.iter().map(|menu| menu.day.get().to_string()).collect()),
            row(days.iter().map(|_| "---".to_owned()).collect()),
        ];
        lines.extend((0..slots).map(|slot| {
            row(days
                .iter()
                .map(|menu| match menu.dishes.get(slot) {
                    None => "-".to_owned(),
                    Some(None) => "nem létező étel".to_owned(),
                    Some(Some(name)) if escape_cell(name).trim().is_empty() => {
                        "üres nevű étel".to_owned()
                    }
                    Some(Some(name)) => escape_cell(name),
                })
                .collect())
        }));
        lines
    }

    /// The first line of `sheet` that [`allowed`] refuses in the section it
    /// stands in, or `None` when every line is allowed. Below the D6 table,
    /// the heading of a date's menus is allowed for a date of `menus`, and
    /// after it only the lines of that date's menus ([`menu_lines`]) and
    /// empty lines, until the next heading.
    fn first_refused<'a>(sheet: &'a str, menus: &DuplicateMenus) -> Option<&'a str> {
        let mut section = None;
        let mut menu: Option<Vec<String>> = None;
        for line in sheet.lines() {
            if let Some(defect) = heading(line) {
                section = Some(defect);
                menu = None;
                continue;
            }
            let date_menus = (section == Some(DefectId::D6))
                .then(|| {
                    menus
                        .0
                        .iter()
                        .find(|(date, _)| line == menus_heading(**date))
                })
                .flatten();
            if let Some((_, days)) = date_menus {
                menu = Some(menu_lines(days));
                continue;
            }
            let allowed = match &menu {
                Some(lines) => line.is_empty() || lines.iter().any(|allowed| allowed == line),
                None => allowed(section, line),
            };
            if !allowed {
                return Some(line);
            }
        }
        None
    }

    /// The first line of `block`, the two lists of the bodies as the sheet
    /// shows them, that is neither one of their fixed lines nor a row of the
    /// table that it stands in, or `None`. A row holds the id of a body of
    /// `lists` in that table, that body's own path in the form of its table,
    /// `/posts/<id>` or `/information/<slug>`, or `-` where it has none, and
    /// numbers.
    fn first_refused_of_lists<'a>(block: &'a str, lists: &BodyLists) -> Option<&'a str> {
        let heads = [DEAD_HOST_TABLE_HEAD, WITHOUT_ALT_TABLE_HEAD].concat();
        // The table that the line stands in: its bodies, whether it is the
        // pages', and what it says when it is empty.
        let mut table = None;
        block.lines().find(|line| {
            if let Some(heading) = line.strip_prefix("## ") {
                table = None;
                return ![DEAD_HOST_HEADING, WITHOUT_ALT_HEADING].contains(&heading);
            }
            if let Some(heading) = line.strip_prefix("### ") {
                table = match (heading, &lists.pages) {
                    (POSTS_HEADING, _) => Some((&lists.posts, false, NO_POST)),
                    (PAGES_HEADING, Some(pages)) => Some((pages, true, NO_PAGE)),
                    _ => return true,
                };
                return false;
            }
            let Some((bodies, pages, none)) = table else {
                return !["", DEAD_HOST_TEXT, WITHOUT_ALT_TEXT].contains(line);
            };
            let fixed = line.is_empty() || *line == none || heads.lines().any(|head| head == *line);
            !fixed && !is_row_of(bodies, pages, line)
        })
    }

    /// Whether `line` is a row of the table of `bodies`, the pages' if
    /// `pages`, as [`first_refused_of_lists`] says.
    fn is_row_of(bodies: &ListedBodies, pages: bool, line: &str) -> bool {
        let Some(cells) = line
            .strip_prefix("| ")
            .and_then(|rest| rest.strip_suffix(" |"))
        else {
            return false;
        };
        let cells: Vec<&str> = cells.split(" | ").collect();
        let [number, path, numbers] = cells.as_slice() else {
            return false;
        };
        let shaped = *path == NOTHING
            || if pages {
                path.strip_prefix("/information/")
                    .is_some_and(|slug| PageSlug::new(slug).is_some())
            } else {
                *path == format!("/posts/{number}")
            };
        let dead_host = bodies.dead_host.iter().map(|row| (row.id, &row.path));
        let without_alt = bodies.without_alt.iter().map(|row| (row.id, &row.path));
        let own = dead_host.chain(without_alt).any(|(row, own)| {
            *number == row.to_string()
                && own
                    .as_ref()
                    .map_or(*path == NOTHING, |own| *path == own.to_string())
        });
        shaped && own && is_id_list(numbers)
    }

    #[test]
    fn the_line_check_of_the_lists_refuses_content_and_another_row_s_path() {
        let lists = body_lists();
        let refused = |table: &str, line: &str| {
            let block = format!("\n## {DEAD_HOST_HEADING}\n\n### {table}\n\n{line}\n");
            first_refused_of_lists(&block, &lists) == Some(line)
        };
        for (table, line) in [
            (POSTS_HEADING, "| 12 | /posts/12 | 3 |"),
            (POSTS_HEADING, "| 14 | - | 1 |"),
            (POSTS_HEADING, NO_POST),
            (PAGES_HEADING, "| 12 | /information/felveteli | 1, 2 |"),
            (PAGES_HEADING, "| 30 | - | 1 |"),
            (PAGES_HEADING, NO_PAGE),
        ] {
            assert!(!refused(table, line), "{table}: {line}");
        }
        for (table, line) in [
            // Another row's path, or that of the other table.
            (POSTS_HEADING, "| 12 | /posts/14 | 3 |"),
            (POSTS_HEADING, "| 12 | /information/felveteli | 3 |"),
            (PAGES_HEADING, "| 12 | /posts/12 | 2 |"),
            (PAGES_HEADING, "| 12 | /information/menza | 2 |"),
            (PAGES_HEADING, "| 30 | /information/felveteli | 1 |"),
            // A missing path, and a row that is on no list.
            (PAGES_HEADING, "| 12 | - | 2 |"),
            (PAGES_HEADING, "| 13 | - | 2 |"),
            // An address, a title, a text or a file name.
            (PAGES_HEADING, "| 12 | https://example.org/x | 2 |"),
            (PAGES_HEADING, "| Felvételi | /information/felveteli | 2 |"),
            (PAGES_HEADING, "| 12 | /information/felveteli | a.jpg |"),
            (PAGES_HEADING, "| 12 | /information/felveteli | 2 | Kép |"),
            (PAGES_HEADING, "Some other sentence."),
            // The other table's sentence.
            (PAGES_HEADING, NO_POST),
            (POSTS_HEADING, NO_PAGE),
        ] {
            assert!(refused(table, line), "{table}: {line}");
        }
        // Nothing of the pages in a run that stopped before their bodies.
        let stopped = BodyLists {
            pages: None,
            ..body_lists()
        };
        assert_eq!(
            first_refused_of_lists(&bodies_block(&lists), &stopped),
            Some("### Oldalak")
        );
        assert_eq!(first_refused_of_lists(&bodies_block(&lists), &lists), None);
    }

    /// The table rows of `sheet` outside the D6 menus: one per instance.
    fn table_rows(sheet: &str) -> usize {
        let mut in_menus = false;
        sheet
            .lines()
            .filter(|line| {
                if line.starts_with("## ") {
                    in_menus = false;
                } else if line.starts_with("### ") {
                    in_menus = true;
                }
                !in_menus
                    && line.starts_with("| ")
                    && !TABLE_HEAD.starts_with(line)
                    && !DATE_TABLE_HEAD.starts_with(line)
            })
            .count()
    }

    #[test]
    fn the_line_check_refuses_content_and_the_reports_english_words() {
        let d2 = Some(DefectId::D2);
        for line in [
            "| 55 | /posts/55 | Synthetic title |",
            "| Próba Szerző | /posts/55 | 7 |",
            "| 55 | /information/Not A Slug | 7 |",
            "| 55 | https://example.org/x | 7 |",
            "| 4 | /search/label/Sport | 4 |",
            "| 4 | /search/term/4 | 4 |",
            "| 55 | /posts/55 | 7 | extra |",
            "Some other sentence.",
            "## D2: Something else",
            "| 55 | /posts/55 | generic |",
            "| 5 | - | published |",
            "| 65 | /posts/65 | none |",
            // D1's and D5's wording and column stay in their tables.
            "| 55 | /posts/55 | dátum nélkül |",
            "| 21 | /posts/21 | 2021-09-30 | 2021-10-01 |",
            "| Azonosítók | Megnyitás az élő honlapon | Dátum a jelenlegi adatbázisban | Javasolt \
             megoldás |",
            "|---|---|---|---|",
        ] {
            assert!(!allowed(d2, line), "{line}");
        }
        assert!(allowed(d2, "| 393, 398 | - | 398 |"));
        assert!(allowed(
            d2,
            "| 4, 9 | /search/label/4, /search/label/9 | 9 |"
        ));
        assert!(allowed(d2, "| - | - | \\[26, 29\\] |"));
        assert!(allowed(d2, "| 55 | /posts/55 | nincs |"));

        for (defect, line) in [
            (DefectId::D1, "| 21 | /posts/21 | 2021-10-01 |"),
            (
                DefectId::D1,
                "| 21 | /posts/21 | Synthetic title | 2021-10-01 |",
            ),
            (DefectId::D1, "| 21 | /posts/21 | 21 | 2021-10-01 |"),
            (DefectId::D5, "| 65 | - | 1970-01-01 | nincs |"),
            (DefectId::D5, "| 65 | - | 1970-01-01 | none |"),
            (DefectId::D5, "| 65 | - | none | dátum nélkül |"),
            (
                DefectId::D5,
                "| Azonosítók | Megnyitás az élő honlapon | Javasolt megoldás |",
            ),
            (DefectId::D5, "|---|---|---|"),
        ] {
            assert!(!allowed(Some(defect), line), "{defect}: {line}");
        }
        for (defect, line) in [
            (DefectId::D1, "| 21 | /posts/21 | 2021-09-30 | 2021-10-01 |"),
            (DefectId::D1, "| 22 | - | 2019-03-02 | 2019-03-03 |"),
            (DefectId::D5, "| 65 | - | 1970-01-01 | dátum nélkül |"),
            (DefectId::D5, "| 65 | - | dátum nélkül | dátum nélkül |"),
        ] {
            assert!(allowed(Some(defect), line), "{defect}: {line}");
        }
        // D10's text stays in its section.
        assert!(allowed(Some(DefectId::D10), UNLINKED_PAGES_TEXT));
        assert!(!allowed(d2, UNLINKED_PAGES_TEXT));
        assert!(allowed(Some(DefectId::D9), UNPOSITIONED_ITEMS_TEXT));
        assert!(!allowed(d2, UNPOSITIONED_ITEMS_TEXT));
        // D9's resolution is an order of items; no other defect's is.
        let order = "| 42, 44 | - | 42, 44 |";
        assert!(allowed(Some(DefectId::D9), order));
        assert!(!allowed(d2, order));
        assert!(allowed(
            Some(DefectId::D10),
            "| 5 | /information/oldal-5 | rejtett |"
        ));
        // A table row before the first section is not one of the sheet's.
        assert!(!allowed(None, "| 393, 398 | - | 398 |"));
        assert!(!allowed(None, NO_INSTANCE));
    }

    /// Any dish name, with the characters that Markdown, a table or a line
    /// would read: pipes, backslashes, emphasis, brackets, line breaks,
    /// headings and white space.
    fn any_dish_name() -> impl Strategy<Value = String> {
        "[a-zA-Z0-9 áéőű|\\\\*_`~<>&$#\\[\\]\n\r\t\u{1b}-]{0,16}"
    }

    /// Any menus of the dates that the shared strategy's D6 instances use
    /// (2015-01-01 and the 19 days after it) and of some it does not: each
    /// date with one to three days, each day with up to four dishes, some
    /// of them missing from the legacy dishes.
    fn any_menus() -> impl Strategy<Value = DuplicateMenus> {
        proptest::collection::btree_map(
            0_i64..25,
            proptest::collection::btree_map(
                1_u32..2_000,
                proptest::collection::vec(proptest::option::of(any_dish_name()), 0..5),
                1..4,
            ),
            0..6,
        )
        .prop_map(|dates| {
            let first = NaiveDate::from_ymd_opt(2015, 1, 1).expect("a date");
            DuplicateMenus::new(
                dates
                    .into_iter()
                    .map(|(days, menus)| {
                        (
                            first + chrono::TimeDelta::days(days),
                            menus
                                .into_iter()
                                .map(|(day, dishes)| DayMenu {
                                    day: id(day),
                                    dishes,
                                })
                                .collect(),
                        )
                    })
                    .collect(),
            )
        })
    }

    /// The rows that up to five bodies of one table give the two lists, each
    /// body on one, on both or on none, with its own path or without one.
    ///
    /// - `pages`: whether the table is the pages'.
    fn any_listed(pages: bool) -> impl Strategy<Value = ListedBodies> {
        proptest::collection::btree_map(
            1_u32..10_000,
            (
                proptest::option::of("[a-z0-9-]{1,191}"),
                proptest::option::of(1_usize..99),
                proptest::collection::vec(1_usize..99, 0..5),
            ),
            0..6,
        )
        .prop_map(move |bodies| {
            let mut listed = ListedBodies::default();
            for (number, (slug, occurrences, positions)) in bodies {
                let path = slug.and_then(|slug| {
                    if pages {
                        page_path(&slug)
                    } else {
                        Some(PublicPath::Post(id(number)))
                    }
                });
                if let Some(occurrences) = occurrences {
                    listed.dead_host.push(DeadHostBody {
                        id: id(number),
                        path: path.clone(),
                        occurrences,
                    });
                }
                if !positions.is_empty() {
                    listed.without_alt.push(ImagesBody {
                        id: id(number),
                        path,
                        positions,
                    });
                }
            }
            listed
        })
    }

    proptest! {
        #[test]
        fn a_sheet_holds_only_the_allowed_fields(
            part in any_part(),
            menus in any_menus(),
            seconds in 0_i64..4_000_000_000,
        ) {
            let snapshot_at = DateTime::from_timestamp(seconds, 0).expect("in range");
            let sheet = render(snapshot_at, &part, &menus, None);
            prop_assert!(sheet.ends_with('\n'));
            prop_assert!(!sheet.contains('\r'));
            let refused = first_refused(&sheet, &menus);
            prop_assert!(refused.is_none(), "{:?} in\n{}", refused, sheet);
            // One table row per instance and per row fixed in the source,
            // none for a stale entry or an N7 entry no longer needed.
            let on: Vec<&DefectRecord> = part
                .records()
                .iter()
                .filter(|record| on_sheet(record))
                .collect();
            prop_assert_eq!(table_rows(&sheet), on.len());
            prop_assert_eq!(
                sheet.lines().filter(|line| line.starts_with("## ")).count(),
                part.checked().len()
            );
            // The menus of exactly the D6 dates on the sheet that have them,
            // each once, with all of their lines.
            let mut shown: Vec<NaiveDate> = on
                .iter()
                .filter(|record| record.defect == DefectId::D6)
                .filter_map(|record| match record.subject {
                    Subject::CanteenDate(date) => menus.get(date).map(|_| date),
                    _ => None,
                })
                .collect();
            shown.dedup();
            prop_assert_eq!(
                sheet.lines().filter(|line| line.starts_with("### ")).count(),
                shown.len()
            );
            for date in shown {
                let days = menus.get(date).expect("shown");
                let block = format!(
                    "\n{}\n\n{}\n",
                    menus_heading(date),
                    menu_lines(days).join("\n")
                );
                prop_assert!(sheet.contains(&block), "{} in\n{}", block, sheet);
            }
        }

        /// The lists of the bodies follow the defects without changing them,
        /// with one row per post and per page of each list, whose cells are
        /// its id, its own path or `-` and numbers, and otherwise only the
        /// fixed text; a run that stopped before the pages' bodies has no
        /// table of the pages.
        #[test]
        fn the_lists_of_the_bodies_hold_ids_and_numbers_only(
            part in any_part(),
            posts in any_listed(false),
            pages in proptest::option::of(any_listed(true)),
        ) {
            let lists = BodyLists { posts, pages };
            let menus = DuplicateMenus::default();
            let before = render(snapshot(), &part, &menus, None);
            let sheet = render(snapshot(), &part, &menus, Some(&lists));
            let block = sheet.strip_prefix(before.as_str()).expect("the lists come last");
            let refused = first_refused_of_lists(block, &lists);
            prop_assert!(refused.is_none(), "{:?} in\n{}", refused, block);
            let lines = |start: &str| block.lines().filter(|line| line.starts_with(start)).count();
            let tables: Vec<&ListedBodies> = [&lists.posts].into_iter().chain(&lists.pages).collect();
            let (mut rows, mut filled) = (0, 0);
            for table in &tables {
                rows += table.dead_host.len() + table.without_alt.len();
                filled += usize::from(!table.dead_host.is_empty());
                filled += usize::from(!table.without_alt.is_empty());
            }
            // Beside the rows, a head per table that has any.
            prop_assert_eq!(lines("| "), rows + filled);
            prop_assert_eq!(lines("### "), 2 * tables.len());
        }

        /// A dish name stays in its own cell of the D6 menus, whatever it
        /// holds: every menu row has one cell per day, and a cell gives
        /// back the name, its control characters as [`escape_cell`] shows
        /// them, once unescaped.
        #[test]
        fn a_dish_name_stays_in_its_cell(
            days in proptest::collection::btree_map(
                1_u32..2_000,
                proptest::collection::vec(proptest::option::of(any_dish_name()), 0..5),
                1..4,
            ),
        ) {
            let days: Vec<DayMenu> = days
                .into_iter()
                .map(|(day, dishes)| DayMenu { day: id(day), dishes })
                .collect();
            let date = NaiveDate::from_ymd_opt(2022, 4, 1).expect("a date");
            let block = menus_block(date, &days);
            let lines: Vec<&str> = block.lines().collect();
            prop_assert_eq!(
                lines[..3].to_vec(),
                ["", "### 2022-04-01: a menzanapok ételei egymás mellett", ""]
            );
            let slots = days.iter().map(|menu| menu.dishes.len()).max().unwrap_or(0).max(1);
            prop_assert_eq!(lines.len(), 5 + slots);
            for (slot, line) in lines[5..].iter().enumerate() {
                let cells: Vec<&str> = line
                    .strip_prefix("| ")
                    .and_then(|rest| rest.strip_suffix(" |"))
                    .expect("a table row")
                    .split(" | ")
                    .collect();
                prop_assert_eq!(cells.len(), days.len(), "{}", line);
                for (cell, menu) in cells.iter().zip(&days) {
                    let expected = match menu.dishes.get(slot) {
                        None => NO_DISH.to_owned(),
                        Some(None) => MISSING_DISH.to_owned(),
                        Some(Some(name)) if name.trim().is_empty() => BLANK_DISH.to_owned(),
                        Some(Some(name)) => name
                            .replace(['\r', '\n', '\t'], " ")
                            .replace('\u{1b}', "\\u{1b}"),
                    };
                    prop_assert_eq!(unescape(cell), expected);
                }
            }
        }
    }

    /// `cell` without the backslashes that [`escape_cell`] puts before a
    /// character.
    fn unescape(cell: &str) -> String {
        let mut text = String::with_capacity(cell.len());
        let mut characters = cell.chars();
        while let Some(character) = characters.next() {
            if character == '\\' {
                text.extend(characters.next());
            } else {
                text.push(character);
            }
        }
        text
    }
}
