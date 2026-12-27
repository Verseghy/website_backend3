//! Tests of `src/domain/` that need fixture files.
//!
//! The pure modules carry their unit tests and proptests in-module, but they
//! may not read files (ADR 0008, rule 1). Tests that run them over a corpus
//! of real files, such as sample images or the access case table that the
//! admin's tests share (`authz_cases`, `menu_move_cases`, the moves of a tree,
//! `embed_cases`, the embeds that the import and the editor write alike, and
//! `structure_cases`, the tables, blocks, marks and white space of both),
//! live here instead. So does `smoke_schema`, which holds the smoke suite's
//! schema check to the one of the request tests, over the document that the
//! controllers build, and `legacy_shape_table`, which holds the tables of the
//! legacy data shapes in public-api.md §17.2 to the tests that they name, and
//! `media_references`, which holds a rule to a second form of it that the
//! model's tests run in PostgreSQL.

mod authz_cases;
mod embed_cases;
mod image_optimise;
mod image_optimise_jpeg;
mod image_optimise_png;
mod image_optimise_webp_gif;
mod import_menu_order;
mod import_not_migrated;
mod import_resolutions;
mod import_run_values;
mod import_site_linked_slugs;
mod import_source_tables;
mod import_target_tables;
pub(crate) mod legacy_shape_table;
mod library_types;
mod list_contract;
mod media_references;
mod menu_move_cases;
mod sitemap;
mod smoke_schema;
mod structure_cases;
