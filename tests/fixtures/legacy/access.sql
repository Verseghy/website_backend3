-- The legacy roles and permissions, for the databases of
-- tests/tasks/legacy_rows.rs, which load this file after schema.sql.
--
-- Why it exists: the import stops at a source without exactly these rows
-- (docs/design/data-migration.md §6.13, §6.15), so every test that runs it
-- to its end needs them, whatever legacy rows it is about. The compose
-- source's own `verseghy` stays empty.
--
-- What it is: the 4 roles, 9 permissions and 20 links of the specification.
-- They are the old admin's configuration and no one's data. The role ids are
-- the specification's; the permission ids are only counted up here. The
-- timestamps are NULL, so the rows put no lower bound on `snapshot_at`.
-- There is no account.

INSERT INTO `roles` (`id`, `name`, `guard_name`) VALUES
  (1, 'writer', 'web'),
  (2, 'secretary', 'web'),
  (3, 'supervisor', 'web'),
  (4, 'admin', 'web');

INSERT INTO `permissions` (`id`, `name`, `guard_name`) VALUES
  (1, 'edit posts', 'web'),
  (2, 'edit events', 'web'),
  (3, 'edit canteens', 'web'),
  (4, 'edit users', 'web'),
  (5, 'edit newsletter', 'web'),
  (6, 'edit colleagues', 'web'),
  (7, 'publish posts', 'web'),
  (8, 'edit labels', 'web'),
  (9, 'edit authors', 'web');

INSERT INTO `role_has_permissions` (`role_id`, `permission_id`) VALUES
  (1, 1), (1, 8), (1, 9),
  (2, 2), (2, 3), (2, 5), (2, 6),
  (3, 1), (3, 7), (3, 8), (3, 9),
  (4, 1), (4, 2), (4, 3), (4, 4), (4, 5), (4, 6), (4, 7), (4, 8), (4, 9);
