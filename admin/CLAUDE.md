@AGENTS.md

# backend3 admin: project overrides

`AGENTS.md` above is shadcn-admin-kit's agent file exactly as the kit's
registry installs it; it is never edited, so a kit reinstall overwrites it
cleanly. **Where it and this file disagree, this file wins** (ADR 0024 §2).
The root `CLAUDE.md` and `AGENTS.md` apply here too. The design is in
`../docs/design/`; read ADR 0004 (this directory), ADR 0021 (Hungarian UI) and
ADR 0005 (bindings) before changing anything here.

## Overrides of the kit's AGENTS.md

- **Data provider.** The only data provider is backend3's own, in
  `src/data-provider/data-provider.ts`; it talks to backend3's admin API at
  `/api/admin` (ADR 0004 §1). Never install or use `ra-data-json-server`,
  `ra-data-simple-rest` or JSONPlaceholder, and never use the kit's
  `example-admin` block. A slice adds a resource by registering
  `ResourceHandlers` for it, typed against `src/bindings/`, in
  `src/resources/handlers.ts`, and its `<Resource>` in `src/App.tsx`. A
  handler sends every request with its context's `request(path, init)`,
  never with `fetch` itself: that is what holds a `401 unauthorized` for
  the in-place sign-in (Authentication, below). Its body must be one that
  can be sent twice (a string, `Blob` or `FormData`, never a stream), and
  a query handler passes ra-core's `params.signal` on: the provider
  declares `supportAbortSignal`, so the signal is there, and it ends the
  request and its wait when the screen unmounts
  (`src/data-provider/abort-signal.test.tsx`). A resource's reads are
  `createListHandlers` of `src/data-provider/list-handlers.ts` over the
  shared admin list contract (`getList`, `getOne`, `getMany`), which
  follow both rules, with a reader of one row of its binding; recipe 11
  of the project skill (the list contract) has the steps. A fixed list,
  whose few rows the server's code defines (the roles, the permissions),
  is `createFixedListHandlers`: `getList` only, sent without a query, and
  a screen with `pagination={false}` and `disableSort` on every column.
  The media library reads one folder whole, and posts a new one or an
  uploaded file (a `FormData`), with handlers of its own over `getPage` and
  `requestJson` of the same module (`src/resources/media/media-handlers.ts`).
  A form that needs a file of the library opens
  `src/resources/media/MediaLibraryPicker.tsx` with the kinds it takes, and
  stores the picked entry's `src`, never its `public_url` (ADR 0015 §3). Its
  `refuse` shows why a file of those kinds cannot be used. A record field
  that names a file of the library (a Diáktoll issue's PDF and cover, a
  partner banner's image) is a `LibraryFileInput`
  (`src/resources/LibraryFileInput.tsx`) instead, which
  stores the entry's `id`, its path below `uploads/`, as the server's
  `domain::library_refs` takes it, and shows it, an image or a link that
  opens the file, through `libraryFileSrc` of
  `src/resources/library-files.ts`. It offers the picker only to an account
  that may list the library (`manage media`, ADR 0019 §5); without it, the
  field shows the stored file and keeps it, and an empty one, as on a create
  page, can say that such an account cannot add the record
  (`noPickerEmptyHelperText`).
  Beside ra-core's methods the provider has backend3's own (ADR 0011 §8),
  so far a record's history, `getRevisions`, `getRevisionFields` and
  `getActivity` (`src/data-provider/history-methods.ts`), registered with
  `createHistoryHandlers`, the trash's `restore` and `purge`
  (`src/data-provider/trash-methods.ts`), registered with ra-core's `delete`
  by `createTrashHandlers`, the trash steps of several records, which
  answer what became of each: `trashMany` and `restoreMany` of a resource,
  from the same call, and `restoreMany` and `purgeMany` of the global trash,
  the activity log's `getActors`, the accounts its filter offers,
  `getDefaults`, what only the server can fill into a form or a screen, by
  resource: the post form's today and the week that „Heti étlap” opens on
  (`src/data-provider/defaults-methods.ts`), `getCanteenWeek`, one ISO week
  of canteen days with the weeks before and after it, each day as the
  single-day form reads it, and `saveCanteenWeek`, the week editor's save of
  its five rows, each with the day and the version that the page loaded,
  which answers the saved week (`src/data-provider/canteen-week-methods.ts`),
  `issueResetLink` and
  `issueTemporaryPassword`, whose answers hold a credential and are never
  cached (`src/data-provider/credential-methods.ts`), `activate`,
  `deactivate` and `deactivateMany` of the accounts
  (`src/data-provider/account-state-methods.ts`), `resetTwoFactor`, the reset
  of another account's two-factor sign-in
  (`src/data-provider/two-factor-reset-methods.ts`), `getPostLink` and
  `regeneratePreviewToken`, a post's address on the public website and a
  draft's new preview link, which the post form keeps only while it is open,
  because whoever has a draft's link reads the draft
  (`src/data-provider/post-link-methods.ts`), `getContent`, a post's or a
  page's body as the body editor loads it (`serve_content`, with the reason
  of a body that the server refused), which the post form and the page form
  read on their „Tartalom” tab (`src/resources/RecordBody.tsx`) when they
  open and for each newer version of the record that they show, but not for
  the version of a save that the open form made itself when it knows the
  body that the save stored (`src/data-provider/saved-bodies.ts` says when it
  does not), and never caches beyond the open form
  (`src/data-provider/content-methods.ts`), registered with the `update`
  that notes the saved body, and reports what the server changed in it to the
  layout's notice (`src/resources/BodyChangesNotice.tsx`, editor.md §7.7), by
  `createContentHandlers`
  (`src/data-provider/content-handlers.ts`), and `uploadEditorImage`, the
  image that the body editor uploads into the record's folder of the media
  library, which changes no record and answers the address and the size, from
  the same two files, `clone`, the copy of a page,
  which answers the new record (`src/data-provider/clone-methods.ts`),
  `getLabelUsage` and `getLabelUsageOfMany`, how many live posts use a
  label, or at least one of several, which the question of a delete reads
  when it opens (`src/data-provider/label-usage-methods.ts`),
  `getDishPicker` and `createDishInPicker`, what the dish picker of a canteen
  day's slots offers for a term in a course, and its inline create, „Új
  étel”, which a live dish of the course with the name after case and accent
  folding refuses with `409 dish.name_taken`, whose params name that dish
  (`src/data-provider/dish-picker-methods.ts`, ADR 0018 §4.3),
  `getPageMenuItems`, the live menu items that link a page and those under
  them, which the page form reads when „Közzétéve” of a published page is
  switched off, so that its warning names every item that leaves the menu
  (`src/data-provider/page-menu-items-methods.ts`),
  `getSignInLock` and `unlock`, an account's sign-in lock, which no answer of
  its record holds, and „Zárolás feloldása”
  (`src/data-provider/sign-in-lock-methods.ts`), and `getTree`, a
  resource's whole tree, and `moveInTree`, the move of a record among its
  siblings or to another parent, which answers the whole tree
  (`src/data-provider/tree-methods.ts`), registered with
  `createTreeHandlers`, and `moveInList`, the move of a record to an index of
  a flat list whose order the editors set by hand, which answers the moved
  record (`src/data-provider/list-order-methods.ts`), registered with
  `createListOrderHandlers`, and `getMediaReferences`, the records that
  name a file of the media library, or a file of a folder, which the dialogs
  of „Átnevezés”, „Áthelyezés” and „Törlés” read when they open: a Diáktoll
  issue or a partner banner's image (`blocks`) keeps the button off, and
  what only links to the file, a post, a menu item, a notice, a partner
  banner's own link or an event for example, warns, and
  `getManyMediaReferences`, the same for the ticked entries of a delete in
  one request, one outcome per path, its records or its refusal, and
  `renameMedia` and `moveMedia`, which answer the entry under its new path,
  and `deleteMedia`, which moves entries into the media trash and answers
  each one's trash id or refusal (`src/data-provider/media-methods.ts`),
  registered with the media library's handlers, which also give the
  `media` resource the trash's `restore`, `purge` and `restoreMany` of its
  items by trash id, and list the media trash as its `getList` with the
  `trash` filter (ADR 0111, ADR 0110), and `getDashboard`, the
  dashboard's sections that the account may see
  (`src/data-provider/dashboard-methods.ts`), whose handler
  `handlers.ts` lists under the name `dashboard`, which is no resource. They
  are called through
  `useDataProvider<AdminDataProvider>()`, the trash's only by `useTrashStep`
  and `useBulkTrashStep` of `src/resources/trash/`.
  `src/resources/resource-coverage.test.tsx` (ADR 0021 §7, "Resource
  coverage") fails on a `<Resource>` without its handlers or without
  `resources.<name>.name` in both forms in `hu.ts`.
  `src/resources/safety-net.test.tsx` (parity NEW-05, NEW-06) opens the
  trash and the „Előzmények” panel of every type that the server's access
  table gives them to, with an admin's account and without the `admin` role,
  and fails on a type or an edit page without them.
- **List screens.** A resource's list is `ResourceList` of
  `src/resources/ResourceList.tsx`, never the kit's `List`: the kit's
  defaults ask for 10 rows, offer 5, 10, 25 and 50, and add an export of
  1,000 rows, none of which the list contract serves (25 rows to a page,
  10, 25, 50 or 100, no "all": parity SHR-02).
  `src/resources/ResourceList.test.tsx` fails on a screen under
  `src/resources/` that imports the kit's `List`. A search box is the
  kit's `SearchInput` in `filters`, with `source={SEARCH_PARAM}` and
  `alwaysOn` (parity SHR-04); the server does the matching, so a screen
  never filters or folds accents itself. The kit's `FilterForm` renders
  `src/resources/ListFilterForm.tsx` around ra-core's `FilterLiveForm`, which
  on its own can send a removed filter again, lead back to a list that was
  just left, or undo a sort clicked just before it sends and be undone by one
  clicked just after; never use `FilterLiveForm` directly. Its module
  documentation says what remains.
  A text column shows its value through `TruncatedTextField`
  (`<DataTable.Col source="name" field={TruncatedTextField} />`), which
  cuts it to 40 characters; the edit page shows it whole (parity SHR-05).
  `src/resources/list-cells.test.tsx` opens every registered list with long
  texts: a new resource gets its record in `src/test/sample-records.ts`, a
  table that is no resource's list page, such as the menu's trash, its page in
  `OTHER_LISTS`, and a cell that must show a text whole its reason in
  `SHOWN_WHOLE`. A list in whose rows the test finds no long text fails.
  A hierarchy is shown as a tree instead (ADR 0018 §3.4): the generic,
  clean-room screen `TreeWithDetails` of `src/components/tree/`, which reads
  the rows with `getTree`, nests them in its `Tree`, shows the create and
  edit forms in a details pane beside it, offers the new top-level and
  new child buttons behind the `create` access gate, and „Fel”, „Le”,
  „Beljebb” and „Kijjebb” on the selected node behind the `edit` gate
  (`MoveButtons.tsx`), on a line of their own below its name, since the
  column has no room for them beside it, each disabled where the depth cap or
  a cycle rules its move out: the move shows at once, the server's tree
  replaces it, a refused one is put back with its message, and the focus
  stays on the node's buttons, also when the node is mounted anew under
  another parent. An open edit form names its record's parent as the tree has
  it (`useTreeParent` of `tree-queries.ts`), never from the open record, which
  a move does not read again: a new reading would reset the form and the
  stale-save check with it.
  Behind the same gate every node has a handle to drag it by
  (`TreeDragParts.tsx`, `use-tree-drag.ts`), and a drop is the same move,
  through the same `useTreeMove`: `tree-drop.ts` turns the pointer's height
  into a parent and an index and asks `planTreeMove`, so it holds no rule of
  its own. The tree marks the place, a refused one as not allowed; a closed
  node opens when the pointer rests in it. The handle is for a mouse alone:
  it takes no focus, a screen reader does not meet it, and it is not shown
  where the main pointer is a finger, so whatever a drag can do the buttons
  must do too. Drags inside a page go through
  `@atlaskit/pragmatic-drag-and-drop` (its `adapter/element-adapter` and
  `utils/combine` entries; the older `element/adapter` and `combine` are
  deprecated); add no second library for them.
  A create form picks the parent with `TreeParentInput.tsx`, the whole
  tree as radio buttons with the nodes at the cap disabled. Its pure rules
  (`tree-moves.ts`) are the server's `domain::tree` (`plan_move`,
  `plan_tree_move`, `check_new_parent`), held together by
  `../tests/fixtures/menu_move_cases.json`, which both test suites run.
  The resource's screen passes only its texts, the depth cap, its forms and
  what a node shows beside its name: so far the menu items'
  `src/resources/menu-items/MenuTree.tsx`. Its `<Resource>` has only `list`,
  with `hasCreate` and `hasEdit`: the screen routes `create/*` and `:id/*`
  to its pane itself, and ra-core's own routes for them would hide the tree.
  A tree has no list to filter, so a resource with a trash also passes
  `trash` (`TreeTrash`): „Lomtár” in the header, for an account that may
  restore, opens `<list>/trash`, where the resource's own list of the trash
  (`MenuTrashList.tsx`, a `ListBase` with `trashed: true` around a
  `TrashDataTable`) stands in the tree's place, with a link back; the global
  trash would not do, since it needs `view logs`. A trash step reads the
  tree again (`getTree` in `trash-cache.ts`).
  A flat list whose order the editors set by hand (the partner banners,
  ADR 0082) shows each record's place in a column of
  `ListOrderButtons` (`src/resources/ListOrderButtons.tsx`), with „Fel” and
  „Le” behind the `edit` gate, only in the list's own order (by the place,
  ascending, with no search, trash or other filter: `inOwnOrder`), where the
  rows on screen are neighbours; a record of the trash shows no place, since
  the one it kept may be a live record's by now. A press sends `moveInList`
  with the index one above or below, holds every row's buttons until the
  answer, and then reads the resource's lists and the record's history
  again; a refused move shows its message.
- **Trash.** A resource with a trash gets its screens from
  `src/resources/trash/` (parity NEW-05, SHR-12; ADR 0011 §8): `TrashFilter`,
  the „Lomtár” button of the list's `filters`; `TrashDataTable` instead of the
  kit's `DataTable`, with the buttons of a live or a trashed row, and tick
  boxes on live rows with „Törlés” for the selected ones (ADR 0056), after the
  resource's own buttons for them (`bulkButtons`); and `MoveToTrashButton`,
  „Törlés”, which `ResourceEdit` shows by default. „Törlés” and „Végleges
  törlés” ask first, each with its own question, which a resource whose delete
  does more extends (`DeleteConsequence`: an account's sessions end; for
  labels, how many live posts use the label, or at least one of the selected
  ones, which its `Details` and `DetailsMany` read when the question opens,
  parity LBL-04), and the notice of a delete offers
  „Visszavonás”. A step refused with a `409` says
  what is in the way, in a notice at the top that stays until it is closed
  (`refusal-notice.tsx`). Never delete with the kit's button: it asks
  nothing. `TrashFilter` shows only to an account that may restore, as
  the server lists the trash only to it. Recipe 13 of the project skill has
  the steps. The „Lomtár” screen lists the trash of every type
  (`GlobalTrashList`). Its rows are not the resources' records, so its buttons
  ask `canAccess` about the row's resource, without a record. The media
  library has a trash of its own (ADR 0111): the „Törlés” of a row and of
  the ticked rows (`src/resources/media/DeleteMediaButtons.tsx`, ADR 0110)
  shows the records that name an entry, says which entries stay because a
  Diáktoll issue or a partner banner names them, and shows the bulk
  delete's notice (`showBulkDeleteOutcome`), and its „Lomtár” view
  (`src/resources/media/MediaTrash.tsx`, the route `media/trash`) restores
  through the library's own route and purges through the global trash's.
- **Activity log.** „Tevékenységnapló” (`src/resources/activity/`, parity
  NEW-07) lists what was done to the records of every type, and where a menu
  item's move to another parent took it, as the item's „Előzmények” does
  (`src/resources/history/ParentChangeText.tsx`, ADR 0098). Its links lead to
  the record, its trash entry or the entry of its permanent delete, and, with
  `?revision=<number>` on the edit page's address
  (`src/resources/history/linked-revision.ts`), to what a revision changed. A
  link to a list with filters set is made with `filterSearch` of
  `src/resources/list-link.ts`, which also keeps their fields in view when
  they are emptied. The log and the „Lomtár” screen pass
  `storeKey={false}`, so that the filters of a link are gone on the next visit.
- **Bulk actions.** A table with them passes its own `bulkActionButtons` (the
  kit's default has an export and a „select all” of the whole list), and acts
  on the rows that `usePageSelection` of `src/resources/use-page-selection.ts`
  returns: only rows of the page on screen, none after another page, order or
  filter. Its selection stays out of the browser's store, which all tabs
  share: the table stands in a `LocalSelection` (`TrashDataTable` does), or
  the list passes `storeKey={false}`, which also makes it forget its page and
  search. Every other table passes `bulkActionButtons={false}`. A bulk request
  answers `200` with one result per record, so a record refused with a code
  that its own route answers as a `403` (`forbidden`, a guard of an account
  such as `user.admin_account`, or the writer lock on a published post,
  `post.published_locked`: `FORBIDDING_CODES`) reaches
  `checkError`, which reads `/auth/me` again, only if the caller passes it on
  (`useBulkTrashStep`, which also deactivates the selected accounts).
  The toolbar of the selected rows, the kit's `BulkActionsToolbar`, and the
  notices share the bottom centre of the screen, so the notices stand above
  the toolbar while it is shown (`src/components/notification-clearance/`):
  the toolbar passes `useClearedBar()` as its `ref`, which measures it, and
  the kit's `Notification` raises the bottom offset of sonner's `Toaster` by
  that much (`useNoticeOffsets`, under the `NotificationClearanceProvider`
  of `src/layout/AppLayout.tsx`). A list needs nothing for it, and a notice
  at the top (`LASTING_NOTICE`) does not move. Another bar fixed to the
  bottom of the screen passes the same `ref`. A form's toolbar, which
  sticks to the bottom of the screen while the form is longer than the window,
  is such a bar too: the kit's `FormToolbar` passes `useClearedStickyBar()`,
  which also measures it as the page scrolls or the form around it grows (the
  messages of a refused save push it down) and counts it only while its
  bottom edge is near the notices, so a save's notice never covers „Mentés és
  új”, „Mentés és szerkesztés” or „Mentés és vissza”.
- **A button that sends a request.** A button outside a form whose request
  must not go out twice takes its presses through `usePressOnce`
  (`src/resources/use-press-once.ts`), not through react-query's `isPending`:
  that closes the button only a moment after the press, and gives it back at
  the answer, while the router still renders the next page or the list is still
  read again. A second press then made a second copy of a page, or showed the
  refusal of a step that was done. End the press in the call-time `onSettled`
  of `mutate`, after what navigates, and pass the promise of the read that
  shows the outcome, if there is one (`readListsAgain`). ra-core answers a call
  that ended in a sign-out with `{ data: {} }`, as if it had been done: look at
  the answer before you tell anything. So such a button does not create with
  ra-core's `useCreate`, which rejects that answer with an English message for
  developers (`media/NewFolderButton.tsx`).
  The button of a dialog sends nothing once the dialog is closed, because it
  fades out with it: its handler returns early then, or its form is taken out
  of the closed dialog. react-query's `reset()` of a mutation that is under
  way drops that `onSettled`, and the button would stay closed for good, so a
  dialog that forgets its answer keeps it in a state of its own
  (`users/CredentialButtons.tsx`).
  A dialog may be closed while its request is under way, and its end is still
  told, in a notice: from the options of `useMutation`, since react-query drops
  the callbacks of a `mutate` with the dialog (`media/use-refusal.ts`). One
  whose answer would be lost with it, such as a new password, stays open.
  A request that states where a record goes needs none of this
  (`ListOrderButtons.tsx`, `src/components/tree/MoveButtons.tsx`). A new
  button of this kind gets its row in `src/resources/second-press.test.tsx`.
  The mutation's `gcTime` is `MUTATION_GC_TIME`
  (`src/resources/mutation-gc-time.ts`), never 0, with which react-query looks
  after a request without an answer again and again without a pause once its
  screen is gone; the row for that is in `unanswered-mutations.test.tsx`, and
  the `local/mutation-gc-time` lint rule fails a `useMutation` without it. An
  answer that is a secret goes straight to what shows it, not into the
  mutation's result, and nowhere once that is gone: `replaceCached` (below)
  makes the query of a closed form anew and keeps it for minutes, so ask first
  whether a page shows it (`posts/PostLink.tsx`).
- **An answer from before a write.** When a write says that a query is to be
  read again, an answer to a question that was asked before the write ended is
  never kept as fresh. The admin's one query client sees to it
  (`createAdminQueryClient` of `src/data-provider/admin-query-client.ts`,
  which `src/main.tsx` makes), so a write needs no thought about what is being
  read meanwhile: it says what it changed with `invalidateQueries`, or with
  `readListsAgain` or `useRefreshHistory`, which call it, and a read of that
  which is on its way is given up and sent again. TanStack Query alone does
  that only for a query that has data: it joins the first read of a list
  instead, whose older answer then counts as new, and a record brought back at
  once stayed missing from the list until a reload. The client also asks again
  for what a save or a create of ra-core's hooks overtook, which ra-core does
  not. The page that waits goes on loading: it shows no error and no notice for
  the read that was given up, and no request is sent where no read was on its
  way. A write whose answer is itself the new state of what a page shows puts
  it into the cache with `replaceCached` of the same module, which gives up the
  older read too, and never with `setQueryData`. ESLint's
  `no-restricted-syntax` fails a `setQueryData` or a `new QueryClient`
  anywhere else under `src/`, tests excepted. Never cancel a read, wait for one
  or read twice by hand for this.
  The client cannot help in two cases:
  - A query function that shares a request which is on its way hands the older
    answer out once more when it is called again. The auth provider's methods
    share one read of `/auth/me`, because the opening of a page asks it several
    times. So a page that reads the own account after a write takes `readAgain`
    of `useOwnIdentity` (`src/auth/use-own-identity.ts`) and not the `refetch`
    of ra-core's `useGetIdentity`, which the same lint rule fails. Do not let
    another query function share a request.
  - No write asks for a query whose key names another resource than the records
    that it shows. The week of „Heti étlap”, which is made of canteen days,
    says so with `madeOf` of the same module, and its first read is repeated
    after a write of a day. Once the week is shown it stays as it is, because
    its form holds what was typed.

  A test of a write opens a page that the write overtakes with `overtakenRead`
  (`src/test/overtaken-read.ts`), over `createAdminQueryClient()`: over a plain
  client it would test TanStack Query's rule and not the admin's.
- **Dialogs and popovers in a low window.** `DialogContent` of
  `src/components/ui/dialog.tsx` is never higher than the window, and its
  content scrolls as a whole, the title and the buttons with it
  (`src/components/dialog-scroll/`, which says why they do not stay at the
  edges). So a dialog needs nothing for it: no height, no scroll area and no
  fixed footer of its own. A long list may have a height of its own, in which
  it scrolls while the dialog fits. Give it `in-data-scrolls:max-h-none` beside
  its `max-h-*`: once the dialog itself scrolls, the list takes its whole
  length, so that no list scrolls inside a dialog that scrolls. An error in a
  dialog has `role="alert"`, which also brings it into view. `PopoverContent`
  ends inside the window too, by the same rules. A list in it that scrolls
  below an input gets lower first, so that the input stays: both stand in a
  `flex min-h-0 flex-col in-data-scrolls:shrink-0`, the input has `shrink-0`
  and the list a `min-h-*` beside the two classes above, as in
  `src/resources/RecordPicker.tsx`. No scroll area of a dialog or a popover
  has `overscroll-contain`: under a phone's keyboard, or zoomed in, a finger
  on it could then no longer move the visible part of the page.
- **Forms.** A resource's create and edit pages are `ResourceCreate` and
  `ResourceEdit` of `src/resources/ResourceForms.tsx` around a
  `ResourceForm`, never the kit's `Create`, `Edit` and `SimpleForm`: the
  two pages save in the `pessimistic` mode (One sign-out, below), while
  ra-core's default for an edit reports success and leaves the form before
  the server has answered. `ResourceEdit` shows „Törlés” (Trash, above) to an
  account that may delete the record, unless the screen passes its own
  `actions`.
  What the editor typed stays when the record is read again, and no save
  calls back an editor who has left the page.
  Every save of an existing record is based on the version of the record
  that the form was filled with (ADR 0064): `ResourceEdit` puts its
  `StaleSaveScope` (`src/resources/stale-save/`) around the form, which
  passes that version to the save in its data (`withSaveBasis`, never its
  `meta`, which ra-core keys the saved record's cache by), and
  `createWriteHandlers` sends it. A new reading of the record moves it only
  while the form holds no typed value, which `dirtyFields` tell
  (`typed-values.ts`: such a reading sets `isDirty` to `false`). A save
  that the server refuses because someone saved the record meanwhile
  (`409 record_changed`) keeps every typed value, and
  `ResourceForm` shows the notice with „Újabb változat betöltése”, which
  puts the stored version into the form, and „Mentés így is”, which repeats
  the save with `overwrite`. A save that is several requests (uploads, then
  the texts) and the page's own state steps note each version that they
  stored (`noteOwnSave` of `src/data-provider/stale-save.ts`), so that the
  page's next request is never refused for what the page saved itself; the
  notes are the page's, in memory, and a sign-in on the sign-in page forgets
  them (`forgetOwnSaves`, One sign-out, below). A request that the write
  handlers do not send states the version itself (`ownVersion`) and notes its
  answer, unless it moves no version, as „Zárolás feloldása”
  (`src/resources/users/SignInLock.tsx`). „Fiókom” shows the same notice
  (`StaleSaveAlert`). Under the form `ResourceEdit`
  shows the „Előzmények” panel (`src/resources/history/HistoryPanel.tsx`)
  to an account that is offered the resource's `history`; recipe 14 of the
  project skill has the steps. It shows a rich-text body below the table of
  the other fields (`RichTextComparison.tsx`, editor.md §12.3): the two
  versions in frames of their own, or compared as text (**The preview of a
  body**, below). Its „Visszaállítás erre a változatra” only
  fills the form, and asks first when the server refused the revision's
  rich-text body, which the panel marks (`refusal`; research: DECISIONS R70
  (D327)): `ResourceEdit` keeps the editor's answer
  (`ConfirmedRefusalProvider` in `src/resources/history/LoadedRevision.tsx`),
  so the body editor does not ask again about that empty body before the
  save; the loaded revision's number is a value of the form
  (`src/data-provider/loaded-revision.ts`), which `createWriteHandlers` sends
  as `revert_of` with the next save. It fills every field of the revision
  but those that the form lists in `keepOnRevert` of `ResourceForm`, each
  with its input's `label` when that is not the field's own: the post form
  keeps `published` and `featured`, which say who sees the post, so that a
  restore never takes a post off the website (ADR 0063; research: DECISIONS
  R49 (D209)), the page form keeps `published` (ADR 0073; research:
  DECISIONS R51 (D223)), the partner banner form keeps `visible` and the
  Diáktoll issue form `published`, which decide whether the public site shows
  the record (ADR 0092; research: DECISIONS R59 (D270)), and the notice form
  keeps `visible_until` under its input's label „Látható eddig”, the end
  that decides until when the home page shows the notice (ADR 0097;
  research: DECISIONS R62 (D280)). Such a field keeps
  what the form holds, „Betöltés visszavonása” leaves it alone, and the
  notice above the form names those whose value differs from the revision's.
  `ResourceForm` brings the `SaveToolbar` („Mentés és vissza”, „Mentés és
  szerkesztés”, „Mentés és új”, parity SHR-06), whose buttons sit behind the
  access gates. A save that leads to another page is made once, on a create
  page and on an edit page (`src/resources/SaveOnce.tsx`; research: DECISIONS
  R89 (D406)): from the press until the next page is there, or until the
  server refuses the save, no way to save the form does anything and its
  inputs, the body editor among them, take nothing. Without that, a second
  press stored the record twice and what was typed meanwhile went away with
  the form, because the router leaves the saved form on screen and at work
  until the next page has been rendered. So a test that goes on in the next
  page waits for what it shows, never for the address or the server's answer
  alone (`expectEditPage` of `e2e/fixtures.ts`). A form whose record is stored
  never opens again: an editor who goes back before the next page is there
  finds a new form, an empty one on a create page and one of the stored record
  on an edit page. A save that stays on its page, „Mentés és szerkesztés” of
  an edit form, the „Mentés” of a form edited in place and that of „Fiókom”
  (Authentication below), closes no input and keeps what is typed during it:
  `showSavedValues` (`src/resources/saved-values.ts`) puts the stored values
  into the form, except in the fields that changed since the press, which stay
  unsaved for the next save. A refusal of such a save follows one rule
  (`src/resources/refused-values.ts`), also on „Fiókom”, in its two-factor
  forms, on the pages that set a password and in the week editor below: an
  input that still holds what was refused shows it, at its row's new place if
  the rows of its list were moved, and a refusal of a value that was corrected
  meanwhile is told in a notice that names the input, never at it. A field that
  the server judges together with another one, such as an event's end with its
  start, stands in `JUDGED_WITH` there: a change of either counts as a
  correction. The notice takes the input's name from
  `resources.<resource>.fields`; a form whose input has a label of its own names
  it in `ResourceForm`'s `ownLabels`. A form without a „Mentés” button has a
  notice that speaks of sending (`requestRefusedBeforeChange`): the two-factor
  forms and the password pages (`src/auth/refused-input.ts`), the code of a
  sign-in, which is emptied after a refusal only if it is still the refused one
  (`codeErrorMessage` of `src/auth/SignInPage.tsx`), and the media library's
  dialogs for a name or a folder (`src/resources/media/use-refusal.ts`). The
  button of a save says which it is, with
  `staysOnPage` in the save's callbacks (`src/resources/save-callbacks.ts`); a
  save that says nothing leads away, as Enter in an input does. The week editor
  „Heti étlap”, which is no `ResourceForm`, stays on its page too: its save
  puts the answer into the form itself, except in the rows that changed
  meanwhile (`weekValuesAfterSave` of
  `src/resources/canteen-weeks/canteen-week-handlers.ts`). An input that
  acts without an event of its own element, as the body editor does when it
  reads its text back, asks `useIsFormClosed`. The saves of both pages have
  `networkMode: "always"`, so one without a network fails at once and opens
  the form again. A single
  record that cannot be created or deleted, the site settings
  (`src/resources/site-settings/`), is edited in place: its
  `<Resource>` has only `list`, with `hasEdit`, and the list's page is a
  `ResourceEdit` of record 1 around a `ResourceForm inPlace`, whose toolbar is
  one „Mentés” that stays on the page; ra-core's list route also matches the
  edit address that the activity log links. The record has no field that
  names it, so its `recordRepresentation` is a function that answers the
  resource's name: with it the activity log's type filter offers the
  resource, as it offers every resource with a representation (recipe 14
  step 3 of the project skill). Its routes have no id, so its
  handlers give `createWriteHandlers` a `recordPath`. A refusal of one item's
  field in a list input names it by its dotted path (`phones.1.number`), and
  `createWriteHandlers` shows it at that input when the save sent that item.
  The rows of a list input are `ListRows` (`src/resources/ListRows.tsx`),
  never the kit's `SimpleFormIterator` alone, whose rows are built anew at
  every reset of the form: the answer to a save would take the cursor out of
  the row that the editor types in.
  A colour is a `ColorInput`. A field that names other records
  by id is a `RecordPicker` (`src/resources/RecordPicker.tsx`), not the kit's
  autocomplete inputs, which hide an id whose record is in the trash. A
  value that holds several such fields, each refused at its own path, renders
  one `RecordPickerControl` of the same module per item under one input of
  the whole value: react-hook-form clears a refusal only when it checks an
  input that the refusal's path is under. The canteen day's three slots
  (`src/resources/canteen-days/DishSlotsInput.tsx`), and each row of the
  week editor „Heti étlap” (`src/resources/canteen-weeks/CanteenWeekEditor.tsx`,
  one input at `days.<row>.dish_ids`), do the same with the dish picker's
  `DishPickerControl` (`src/resources/dishes/DishPicker.tsx`, ADR 0018
  §4.3), which groups the dishes by course with the slot's first, shows how
  many live days use each, and the last of them beside a repeated name, and
  creates a dish of the slot's course inline unless a dish of that course
  has the typed name, which the server marks (`exact`; research:
  DECISIONS R66 (D306)); it reads the server's order and marks and never
  sorts, filters or folds a name itself. In the week editor Tab moves
  through the slots row by row and Enter picks the highlighted dish
  (ADR 0018 §4.2), so its slots ask the picker for `keyboardEntry`, which
  makes a slot's button its one Tab stop, and for `showCourse`, which shows
  the slot's course under its label. Another control in a row goes after its
  slots, never between them. The slot's other keys (typing opens the search,
  Delete or Backspace take the dish off, whose „×” is no Tab stop there) are
  confirmed as built (ADR 0018 §4.2's editorial note; research: DECISIONS
  R80 (D364)); their pure rules are in `src/resources/dishes/slot-keys.ts`.
  A popup that a choice closes (the record picker, the dish picker, the
  calendar of the date inputs) gives the focus back to its button itself when
  something is chosen or Escape closes it, and it and its button ignore the
  repeats of a held Enter, with `returnFocus` and `repeatsEnter` of
  `src/components/popup-focus/popup-focus.ts`: Base UI gives the focus back
  only once the popup has faded out, so a Tab pressed before that is lost, and
  a held Enter then opens the popup again and chooses something else. A
  browser test of it must not wait between the two keys. The media library
  over the body editor's link form behaves the same; it is modal, so the form
  focuses its button without `returnFocus`. An
  account's roles and extra permissions are the checklists of
  `src/resources/users/GrantInputs.tsx`, which lock what the signed-in
  account may not give or take away (ADR 0007 §6). A long
  form puts its inputs into the tabs of `src/resources/FormTabs.tsx`, whose
  closed panels stay mounted, so every save sends all of them, and a refused
  save opens the tab of the refused input. A tab marked `wide` widens the form
  while it is open, as „Tartalom” does for the body editor's 960 px surface.
  A help text is the `helperText` of
  an input, a `resources.<resource>.help.*` key. A record's own image is an
  `ImageInput` (`src/resources/ImageInput.tsx`), never the kit's: it shows,
  replaces and clears the image, and refuses a wrong type or size at once.
  The form holds the chosen `File` until the save, when `createWriteHandlers`
  (`imageField`) uploads it and then sends the rest. The upload needs the
  record's id, so a create page's save creates the record first and then
  uploads (research: DECISIONS R47 (D205)). When only the upload fails, the
  create rejects with `SavedWithoutImageError`, and `ResourceCreate` says so
  and goes on to the new record's edit page; nothing may send that create
  again, because the record exists, so its form stays closed. An image that the
  create requires (POS-H13, a post's) has `validate={required()}`, which takes
  the removal away, and `createsWithImage` in the handlers, which sends the
  record and the file in one request. A list of images (POS-F02, a post's
  gallery) is a
  `GalleryInput` (`src/resources/GalleryInput.tsx`) with `galleryField` in the
  handlers: every new file is a request of its own, in the list's order, and a
  refused one is shown at its place in the list. Each upload is a save of its
  own on the server, so a file that a later refusal leaves in the form is in
  the record already: `src/data-provider/stored-files.ts` notes it, the next
  save sends its address, and both inputs say that it is saved, which
  „Mégse” does not undo. Every field the server
  requires has `required()`, which shows the marker (SHR-07), and
  `aria-required`; outside ra-core's forms, in a dialog, its label is a
  `RequiredLabel` (`src/resources/RequiredLabel.tsx`). The kit's
  `RadioButtonGroupInput` shows no label, and so no marker, unless it gets its
  `label`, and names its group for screen readers only with an `aria-label`.
  Which fields those are is in `tests/fixtures/form_fields.json`, which the
  server's test proves: `src/resources/form-fields.test.tsx` and
  `e2e/form-conventions.spec.ts` compare every form with it, in both
  directions, and a create or edit page without a line there fails. The button
  of an `ImageInput` or a `RecordPicker` takes no `aria-required`, so its help
  text says that it is required. The other rules are the server's, whose refusal
  appears at its input in Hungarian through `createWriteHandlers` of
  `src/data-provider/write-handlers.ts`, or as a notification when the form has
  no input for it. Recipe 12 of the project skill (the write contract) has the
  steps; `src/resources/resource-forms-usage.test.ts` fails on a screen that
  imports the kit's `Create` or `Edit`.
- **Dates.** Today is the server's Budapest day (ADR 0018 §1.3, ADR 0010
  point 7), which `getDefaults` reads each time a post form opens, also the
  new one that „Mentés és új” opens on the create page, which mounts its form
  again (`src/resources/new-form.tsx`), so a form opened after midnight gets
  the new day; and so is
  the week after it, which the week view „Heti étlap” opens on, never the
  browser's clock: a PC may have a wrong one, or another zone. The ISO week
  arithmetic is the server's too (`domain::canteen::week`): a week comes with
  its days, its ISO year and number and the weeks before and after it, and
  the screen counts no day itself.
  A date input is `DateInput` of `src/resources/DateInput.tsx`,
  never the kit's `DateInput` or `DateTimeInput`: those are the browser's own
  inputs, which show a day in the browser's language, not as
  `2026. 10. 24.` (ADR 0021 §5). `src/resources/DateInput.test.tsx` fails on
  a screen under `src/resources/` that imports one. The form holds
  `YYYY-MM-DD` or nothing, never a text that names no day. In a list's
  `filters` it takes the `filter` prop, so that such a text does not hold
  back the other filters. Its calendar button opens the admin's own calendar
  (`src/components/day-calendar/`), never the browser's, whose language and
  first weekday follow the browser: a month in Hungarian, its weeks from
  Monday to Sunday (§5), the words of `app.form.calendar`, and the keyboard of
  the WAI-ARIA date picker (the arrows, Home and End within the week, Page Up
  and Page Down by month, with Shift by year, Enter or Space to pick, Escape to
  close). It opens on the field's day, or over an empty field on today's
  Budapest day by the browser's clock, which `main.tsx` passes through the
  layout's `CalendarClockProvider`: the month it shows is only where it
  opens, never a value that a form fills in, which the server's day is.
  A day or an instant that a screen shows goes through
  `formatDay` or `formatInstant` of `src/i18n/dates.ts`, and an event's
  start or end or a notice's end of the visibility, which the server sends
  as a Budapest wall time (`EventWallTime`, ADR 0010, as ADR 0097 §3
  amends its "Wire formats" for a notice's end; research: DECISIONS
  R62 (D279)), through `formatWallTime`, which converts
  nothing: never read a wall time as a `Date`, which would put it in the
  browser's time zone. A form edits one with `WallTimeInput` of
  `src/resources/WallTimeInput.tsx`, never the kit's `DateTimeInput`, whose
  browser input shows the browser's language and clock (`10/24/2026, 2:05 PM`)
  and turns the value into an instant in the browser's zone: it shows and
  reads `2026. 10. 24. 14:05` on the 24-hour clock, with the seconds only
  when they are not zero (`formatWallTimeInput`, so a legacy second survives
  a save), holds `YYYY-MM-DD HH:MM:SS` or nothing, and gives a day picked in
  the calendar the time that the field holds, or its `pickedTime` (00:00 for
  a start, 23:59 for an end: a whole-day event, parity EVT-03); that calendar
  is the same as `DateInput`'s, and picks a day, never a time. Whether
  Budapest's clocks show a time is the server's question
  (`field_invalid_time`).
- **TypeScript config.** Keep `verbatimModuleSyntax: true`; the kit's advice
  to set it to `false` does not apply (the copied files use `import type`, and
  `npm run typecheck` passes with it on).
- **No guessers.** Do not ship `ListGuesser`, `EditGuesser` or `ShowGuesser`
  screens. Every screen is an explicit component whose labels come from
  `src/i18n/hu.ts`.
- **Mounting `<Admin>`.** `src/App.tsx` mounts the kit's `<Admin>` with
  `basename="/admin"` inside the react-router 7 browser router of
  `src/router.tsx`, never on its own (ra-core would fall back to a hash
  router, ADR 0004 §3), and always with `disableTelemetry` (the kit otherwise
  loads a tracking image from marmelab's server, which the admin CSP forbids).
- **react-router stays on major 7.** ra-core 5.15.5 accepts `^6.28.1 || ^7.1.1`
  only; npm's `latest` tag is 8.
- **ra-core's query-string stays on 7.** ra-core 5.15.6 parses list and
  create URLs with `@marmelab/query-string` 7.1.4, marmelab's CommonJS fork
  of query-string 7.1.3, which `require()`s `@marmelab/decode-uri-component`
  0.2.3, a fork of decode-uri-component 0.2.2 with the CVE-2026-45822 fix
  backported. That is the upstream fix the maintainer chose to wait for, and
  the chain stays as ra-core ships it until a ra-core release leaves the
  query-string 7 line. An npm `overrides` entry or a Vite alias for
  `@marmelab/query-string` or `@marmelab/decode-uri-component` never points
  at a vendored or patched copy of either: the maintainer's rule is to never
  vendor a fix and to always wait for the upstream release (research:
  DECISIONS R22, D113). `src/ra-core-query-string.test.ts` stays, and must
  stay green. Two published release lines break ra-core, so never override
  or alias the `@marmelab` names to them either:
  - query-string 8 and later, which export only a default: ra-core's named
    imports fail to link, which `npm run build` and every test that imports
    ra-core report;
  - decode-uri-component 0.4 and later, which are ESM-only: the `require()`
    gets a namespace object and every non-empty query throws.
    `npm run build` stays green. That test fails, in Node and in a
    production bundle, and so do the tests that sort, page, search or open a
    list by its URL, such as `LabelList.test.tsx`. The unit tests of the
    screens do not see a Vite alias; that test's bundle does.

  The app's own query-string (10, for the kit's `filter-form.tsx`) is a
  separate package. Drop this note, and that test's override reasoning, when
  a ra-core release leaves the query-string 7 line.

## Rules for this directory

- **Hungarian only (ADR 0021).** Every user-visible string comes from
  `src/i18n/hu.ts`. backend3's own components translate with `useT()` from
  `src/i18n/keys.ts`, which only accepts keys that exist; copied kit files use
  ra-core's `useTranslate` or `<Translate i18nKey>`. No literals in JSX text or
  in `label`, `placeholder`, `title`, `aria-label` or `tooltip` props: the
  `local/no-ui-literals` lint rule fails them. Use ADR 0021 §6's terms
  („bejegyzés”, „lomtár”, „étel”, never „menü” alone). A slice adds its
  resources, enums, error codes and screen namespaces to `hu.ts` in the same PR.
- **Namespaces (ADR 0021 §2, amended by ADR 0030).** `ra.*` is exactly
  `ra-language-english` plus the three kit-only keys; a fourth needs an
  amending ADR, so until one exists a kit update that calls one is edited to
  use `kit.*`. In a copied kit file, reuse an `ra.*` key when ra-core has the
  string, and otherwise add `kit.<component>.<name>` and list the edit in
  `LOCAL_CHANGES.md`. In backend3's own code, a new key goes in its resource,
  editor, screen, enum or error namespace; `app.*` is only the shell that no
  screen owns (title, footer, about page, update prompt, data-provider
  notice) and, under `app.form`, the controls that every resource form shares
  (the save buttons, the colour picker's label, the date inputs with their
  calendar, `app.form.calendar`, and the record picker); ADR 0030 §3 and
  ADR 0048 have the details. A new top-level namespace needs an
  amending ADR and an entry in `NAMESPACES` of `src/i18n/key-usage.test.ts`,
  which a test there checks (ADR 0030 §4).
- **Authentication (ADR 0006).** The auth provider in
  `src/auth/auth-provider.ts` is the only code that talks to
  `/api/admin/auth`. The session is an `HttpOnly` cookie, so the admin never
  reads or stores a token: `checkAuth` and `getIdentity` ask `/auth/me`.
  Never call `/auth/token`: it is the scripts' sign-in, and it answers the
  token in the body, where page scripts could read it (ADR 0006 §3); its
  bindings (`TokenRequest`, `TokenResponse`) exist only because every admin
  API type has one (ADR 0005), and `src/auth/scripts-sign-in.test.ts` fails
  on a source that names the path or imports them.
  `checkError` signs out on `401` only, never on `403`. Every page needs a
  session (`requireAuth` in `src/App.tsx`), except two, which both carry the
  source link: the Hungarian sign-in screen `src/auth/SignInPage.tsx`, which
  replaces the kit's login page, and the page of a one-time reset link,
  `src/auth/ResetPasswordPage.tsx` (below). With two-factor sign-in on, the
  right password is answered with the `totp` step: the provider's `login`
  rejects with `TotpStepRequired`, because ra-core's `useLogin` navigates
  whenever `login` resolves, and the screen then asks for the code, which
  `login({ code })` posts to `/auth/totp` (ADR 0006 §4), or one of the
  account's recovery codes in its place (`login({ recovery_code })`, §6,
  „Helyreállító kódot használok”). A code step whose
  time ran out, or whose account changed since the password, goes back to
  the password with the address kept (`SignInError.restart`). A refused
  request's message comes from its error envelope through
  `src/api/error-envelope.ts` (`errors.<code>`, or the server's text for
  an unknown code, ADR 0021 §4).
  A data-provider handler rejects a refused answer with `refusalError`
  from there, an ra-core `HttpError` whose message ra-core's notification
  shows in Hungarian: a list the account may not see shows
  `errors.forbidden`, never an empty list, and the user stays signed in
  (ADR 0007 §5; `src/data-provider/refusal.test.tsx`).
  Signing out ends every session of the account on the server
  (`POST /auth/logout`, ADR 0006 §2): the header shows backend3's
  `src/layout/AppUserMenu.tsx` instead of the kit's `UserMenu`, and its
  „Kijelentkezés” calls `useSignOut` (`src/auth/use-sign-out.ts`), which
  passes `SIGN_OUT_PARAMS` to `logout`. Only that call posts: ra-core calls
  `logout({})` by itself whenever it finds no session, and then there is
  nothing to end. A sign-out that the server did not confirm (`204`, or
  `401` for a session that had ended already) keeps the user signed in and
  says so; it never looks done while the cookie still holds a session.
  „Jelszó módosítása” in the same menu opens `src/auth/ChangePasswordPage.tsx`
  (ADR 0006 §6), which sends the change with the auth provider's
  `changePassword`. The answer's new cookie keeps this browser signed in and
  every other session ends. Its length limits (`PASSWORD_LIMITS`) compile
  only with the numbers of the generated `PasswordLimits`.
  An account that must change its password first (ADR 0006 §4) signs in with
  the step `change_password`, to a session with the scope `password_change`
  that can do nothing else. The guard of `src/auth/ForcedPasswordChange.tsx`,
  around the layout, then shows the forced „Jelszó módosítása” at every
  address, as long as the auth provider's `passwordChangeDue` says so, and
  afterwards the page that was asked for. A page outside the layout
  (`CustomRoutes noLayout`) escapes it, so only the reset page is one.
  „Jelszó visszaállítása” (`/admin/jelszo-visszaallitas#token=...`, ADR 0006
  §5) sets a new password with a one-time link, without a session, through the
  auth provider's `resetPassword`. The token is the credential: the page reads
  it from the fragment, which browsers never send, and posts it in the body.
  Never put it into a query, a path, a notification or storage.
  „Fiókom” opens `src/auth/AccountPage.tsx` (ADR 0006 §7), which saves the own
  name and e-mail address with the auth provider's `updateAccount` and links
  to the password change. A new address needs the current password. The
  provider keeps the saved account, so the in-place sign-in below uses the new
  address, and the page then asks ra-core for the identity again, which the
  user menu shows too. What is typed during the save stays for the next one,
  as in the forms above, but no stored save leaves a password in the form; a
  refusal of an input that has been changed since the press stands above the
  form, not at the input. The form takes no reading of the account that ra-core
  gets during the save (react-query reads it whenever the tab comes back into
  view) before the save's own answer. Below it, „Kétlépcsős azonosítás”
  (`src/auth/TwoFactorSection.tsx`, ADR 0006 §6) turns two-factor sign-in on
  with the provider's `startTotp` and `confirmTotp`, and off with
  `disableTotp`; both of the last two take the password and a code
  (ADR 0069 for turning it on), the turn-off also a recovery code in place
  of the code, and a wrong password keeps the shown secret for another try.
  `confirmTotp` answers the first recovery codes, and
  `regenerateRecoveryCodes` a new set for the password and a code; the page
  shows each set once, until the user says it is saved, and keeps it in that
  component's state only, as the secret. The new secret is shown once, as
  text and as
  qrcode.react's `QRCodeSVG`, an inline `<svg>`: never draw it as an image
  with a `data:` address, which the admin CSP refuses.
  The secret stays in that component's state, never in ra-core's store or
  cache. The menu's avatar is the initials of the name
  (`src/layout/initials.ts`), never an image from another site (ADR 0023 §6).
  A form with
  a password input is never ra-core's `Form` or a `ResourceForm`: those
  fill their inputs from the location (`?source=`, `state.record`), and a
  link must not choose a password. Use react-hook-form's own `useForm`, as
  there and on the sign-in page, or plain React state, as in the
  session-expiry dialog.
  The signed-in pages keep the session alive (ADR 0006 §1): the layout
  mounts `src/auth/SessionKeepAlive.tsx`, whose tracker
  (`src/auth/activity-refresh.ts`) calls the auth provider's
  `refreshSession` (`POST /auth/refresh`) on typing or clicking, at most
  every 10 minutes; `main.tsx` passes it `window` and `Date.now`. A failed
  refresh never signs out: the next real request's `401` does. The tracker
  starts no call while one is open, so `refreshSession` gives up after
  `REFRESH_TIMEOUT_MS` (30 seconds): a stalled request must never stop the
  refresh for good (`src/test/hanging-fetch.ts` stands in for one).
  backend3 refuses a write that carries the session cookie unless its
  `Origin` header is exactly the admin origin (`403 origin_mismatch`,
  ADR 0044); a `403`, so the user stays signed in and sees
  `errors.origin_mismatch`. The admin's own writes always pass: its pages
  are served with a referrer policy under which same-origin writes carry
  their origin, and in development the Vite dev server's proxy gives the
  requests of its own pages backend3's origin (`scripts/dev-proxy.mjs`),
  passing every other origin through unchanged. Never make the proxy rewrite
  any other `Origin`, and never serve the admin with `no-referrer`: either
  would let a page on another origin write, or refuse the admin's own
  writes.
  A session that ends under an open page never drops the page (ADR 0006,
  "Follow-up work"): `main.tsx` creates one retry queue
  (`src/auth/session-expiry.ts`) and passes the same queue to both
  providers and to the app, whose layout mounts
  `src/auth/SessionExpiryDialog.tsx` beside the page. While it is mounted,
  a `401 unauthorized` of a data-provider request, of `checkAuth` or of the
  `/auth/me` refetch of a `403` (Access, below) waits there (react-query
  repeats the session check whenever the tab comes back into view, so the
  check must wait too, or ra-core would swap the layout for the sign-in
  page). Only that code waits: ADR 0021 §4 keeps `401` for
  a request without a valid session, and a `401` with any other code (an
  `invalid_credentials` for a wrong current password, say) is handed back
  at once as the request's own answer, never opening the dialog over a
  session that holds. The dialog asks for the password of the account
  whose session ended (`sessionAccount`; the address is shown, not typed),
  signs it in again with `resumeSession` (bounded by `RESUME_TIMEOUT_MS`),
  and every waiting request is sent again, unchanged, while the form keeps
  what was typed. What is open on the page behind the dialog, a popup, a
  menu, a select or another dialog, stays open as well, with what was typed
  into it; only a press on a notice, which lies above the dialog, closes a
  popup, a menu or a select, as it does without the dialog. Base UI does not
  do that alone: it closes a popup when the focus goes from the popup's
  button, or by a press from inside it, to an element elsewhere, and on a
  press outside it, one beside the dialog included. So the sign-in first
  drops the page's focus and takes it in the same task in which it opens, not
  in the next animation frame (`focusPassword`); its popup lies invisibly
  over the page (`COVERS_THE_PAGE`); and it hides from Base UI a press that
  meets no element, such as one in the empty strip that a long page keeps in
  the place of its scrollbar (`hidePressesOnNoElement`). Keep all three when
  you change the dialog. „Kilépés” is a sign-out that the server confirms
  (`useConfirmedSignOut` of `src/auth/use-sign-out.ts`, `POST
  /auth/logout`, whose `401` for the ended session counts as done); so is
  a `restart`, a sign-in after which `/auth/me` names another account or a
  scope other than `admin`; the waiting requests are not sent under it.
  After „Kilépés” the next sign-in starts at the dashboard, as after the
  user menu's sign-out ("Start at the dashboard, like the user menu", the
  maintainer's answer of 2026-12-08; research: DECISIONS R41 (D180)). So it
  does after a `restart`, which leaves through the same function.
  Only after the server's word does the dialog close and drop the waiting
  requests (One sign-out, below); like the user menu's, the dialog never
  shows the sign-in page while the cookie may still hold a session. These
  three rules are the maintainer's answer,
  since ADR 0006 does not say who may sign in there. Asked "Should the
  three rules stay as built? (a) Only the account whose session ended
  signs in. (b) After a sign-in that leaves another account, or a session
  that is not `admin`, in the cookie, nothing waiting is sent and that
  session is ended. (c) „Kilépés” is the confirmed sign-out. Or should the
  dialog continue the page as whichever account signs in? Or should it
  keep (a) but leave without a server sign-out, as the admin does when
  ra-core signs out on a 401?", the maintainer answered "Confirm all three
  as built" on 2026-11-15 (research: DECISIONS R37 (D158)). The answer
  ranks above the ADRs (ADR 0001 §5), so changing any of the three needs
  a new answer from the maintainer. Its accepted cost: with the dialog
  open in two tabs of one account, a sign-in in one and „Kilépés” in the
  other sign both out, with every other session of that account (ADR 0006
  §2). Every `logout` gives the in-place sign-in up.
  `getIdentity` and `canAccess` never wait; a `401` that waits keeps the
  provider's access answer, so `canAccess` goes on answering the open
  page's questions, and a resumed session replaces it with the answer that
  `resumeSession` read. A `change_password` step in the dialog is a
  `restart` (rule b). For an account with two-factor sign-in on (the
  `totp_enabled` of the kept `/auth/me` answer, `SessionAccount.totpEnabled`)
  the dialog also asks for the authenticator app's code, and
  `resumeSession` posts it to `/auth/totp` when `/auth/login` answers the
  `totp` step, before it reads `/auth/me`, all under the one
  `RESUME_TIMEOUT_MS` signal (ADR 0006 §4). Without a code that step is
  `TotpStepRequired`, and the dialog then shows the code input.
- **One sign-out.** A sign-out, the user's own or after a session that
  ended, is one navigation to the sign-in page, with no further `/auth/me`
  and no notification from the page being left, and nothing of the old
  account cached behind it (ADR 0006 §2). `src/auth/sign-out-flows.test.tsx`
  counts these for every such way out, those of the forced password change
  included; a slice that adds one adds its test there. Five rules keep it so:
  - The navigation to the sign-in page is rendered before ra-core clears its
    caches: the router provider of `src/auth/sign-in-navigation.ts` gives it
    react-router's `flushSync`. As the React transition that react-router
    makes of every navigation, it came after the clear, and the old page
    signed out again and again. It works only while `AdminApp` builds the
    provider in the data route's own element, the route of `src/router.tsx`
    has no loader, middleware or lazy part, and the sign-in page is not lazy.
    Never put `useTransitions={false}` on `<RouterProvider>` instead: it
    blanks the content area while a lazy page loads. Only `ListFilterForm`
    (List screens, above) uses `flushSync` as well, for an address of the
    list that is on screen.
  - A page that was left gets no more answers: a data-provider call or a
    session check that began before a sign-out, or before a sign-in on the
    sign-in page (below), never settles after it (`answerUnlessLeft` of
    `src/auth/session-expiry.ts`). Its `401` would sign out again, or sign
    out the next user, and its `200` would put the old account's record back
    into the cache. So nothing may wait for such a call to finish before a
    sign-out can go on. A `401` for a page that the forced password change
    has replaced gets no answer either (`checkError`).
  - Only a `401` ends a session. A session check that fails in any other way
    (a `503` while backend3 restarts, no network) keeps the open page and its
    form. Only a visit whose first check fails so goes to the sign-in page,
    because it has no page to keep; its cookie may still hold a session.
  - Every write is `pessimistic`, delete and bulk-delete buttons included;
    `ResourceCreate` and `ResourceEdit` set the mode for every form,
    `CanAccessDeleteButton` and `CanAccessBulkDeleteButton` for the kit's
    deletes, and `useTrashStep` and `useBulkTrashStep` wait for the server
    by themselves. ra-core's default for an edit or a delete is `undoable`,
    and an undoable write is sent only when its notification closes. After a
    sign-out that can be under the next user's session. The
    `local/no-undoable-writes` lint rule fails a write that is undoable by
    default and does not set `mutationMode="pessimistic"`, and any other
    `mutationMode`.
  - The open notices close with the signed-in pages: the layout calls
    sonner's `toast.dismiss()` when it unmounts (`src/layout/AppLayout.tsx`).
    sonner would show them again on the sign-in page and in the next
    account's admin, with the record they name and a button such as
    „Visszavonás”.

  The unsaved-changes guard (`warnWhenUnsavedChanges`) never blocks a
  sign-out's navigation: the session has ended by then, so nothing could be
  saved. A form that should ask before the user menu's sign-out asks before
  `/auth/logout` is posted. The guard does ask on the browser's Back button,
  also when the sign-in page is the step behind the form.

  Going Back to the sign-in page is not a sign-out: the session and the
  caches stay, and Forward returns to the page. So every sign-in on that page
  starts afresh (`src/auth/SignInPage.tsx`): once the server has accepted it,
  and before ra-core opens a page, the old page's calls get no more answers,
  ra-core's store and query cache are emptied, and the open notices close. A
  slice that keeps an account's data anywhere else (a module variable, its own
  localStorage key) empties that in the same place. The in-place sign-in of
  the session-expiry dialog, for the same account, empties nothing and keeps
  its page.

  Once a session was open, the next sign-in on that page starts at the
  dashboard, also after Back ("Start at the dashboard here too", the
  maintainer's answer of 2026-12-08; research: DECISIONS R43 (D193)). A
  link opened while signed out leads to its page, also after a reload of
  the sign-in page. ra-core keeps the asked page in the state of the sign-in
  page's history entry, which outlives a reload, so `SignInPage.tsx` takes it
  out of the entry: when a sign-in succeeds, and whenever the page is shown
  after `authProvider.hadSession()` became true in this page load. An
  accepted sign-in whose first `/auth/me` fails is no open session yet: the
  next one still opens the link's page.

  `hadSession()` knows only its own page load, which leaves two limits. A
  reload of any other page after the session ended counts as a link opened
  while signed out. And a sign-in page at which nobody signed in, left for
  another link in the same tab, still leads to its own page when somebody
  signs in at that link and then goes back to it. Do not close them by
  noting in `sessionStorage` that a session was open: a link opened in the
  same tab after a sign-out would lose its page.

  The sign-in page does not send a visitor with a live session away: that
  would ask `/auth/me` on every visit to it, and log its `401`.
- **Access (ADR 0007 §7).** `authProvider.canAccess` answers from the
  access map of the last `/auth/me` answer, which the provider keeps, and
  never asks the server per question: `decideAccess` in
  `src/auth/access.ts`, the map plus `RECORD_RULES`, the TypeScript mirror
  of the server's record-level rules. The kit's sidebar and ra-core's
  page components ask it, so the sidebar lists only the resources the
  account may list; never hide or show a screen from `permissions` or
  `is_admin` yourself. A resource page that the map refuses goes to
  `/admin/access-denied`, and one whose question could not be answered to
  `/admin/authentication-error`: ra-core's redirects, which render
  backend3's Hungarian pages of `src/auth/AccessPages.tsx` (`<Admin>`
  would otherwise render nothing there). A `403` makes `checkError` read
  `/auth/me` again, with a read sent after the refusal, and keep the user
  signed in (a `401 unauthorized` of that read waits for the in-place
  sign-in first, as `checkAuth`'s does); when the answer changed, the
  provider's `onAccessChange` (`invalidateAccessChecks` of
  `src/auth/access-checks.ts`, wired in `src/main.tsx` over the
  `queryClient` that `<Admin>` gets) makes ra-core re-ask its cached
  questions. A slice that adds a record-level rule adds it to
  `RECORD_RULES`, the same rule in Rust (`src/domain/authz.rs`), and
  cases with a record to `../tests/fixtures/authz_cases.json`, which
  `src/auth/authz-cases.test.ts` and the Rust test
  `tests/domain/authz_cases.rs` both run; a rule that reads a field that
  can change also invalidates the cached answers once the changed record is
  rendered, since ra-core keys them by the record's id only
  (`useAccessOfShownState` of the post form). ra-core's page components ask
  without a record, so a form that such a rule may lock asks `useCanAccess`
  with it. A save that such a rule refuses makes the page read the record
  again (`useReadAgainWhenLocked` of the post form), or the form would go on
  sending the old values; so does an action that such a rule refuses because
  the record changed (`useReadAgainWhenStale` of `CredentialButtons.tsx`,
  the unlock of `SignInLock.tsx` after `user.admin_unlock`,
  `user.more_rights_unlock` or `not_found`, and the reset of
  `TwoFactorReset.tsx`), or its button would stay offered. A switch that the
  account may not change gets
  `readOnly`, never `disabled`: react-hook-form leaves a disabled input out
  of the save. A question with more in its record than the stored fields
  (`toggled`, `credential`, `unlock` or `totp_reset` of a user) is a
  `useQuery` of its own under `CAN_ACCESS_QUERY_KEY`, as in `GrantInputs.tsx`,
  `CredentialButtons.tsx`, `AccountStateButtons.tsx`, `SignInLock.tsx` and
  `TwoFactorReset.tsx` of `src/resources/users/`. A question about a
  credential, an unlock or a two-factor reset carries the account's `roles`
  and `extra_permissions`: the three rules ask whether the signed-in account
  holds every permission of the account (`holdsEveryPermissionOf` of
  `src/auth/access.ts`, ADR 0062, ADR 0071, ADR 0078), with one comparison
  that they share, as the server's rules do.
  No kit button asks `canAccess`, so the create, edit and bulk-delete
  buttons are the wrappers of `src/auth/access-buttons.tsx`
  (`CanAccessCreateButton`, `CanAccessEditButton`,
  `CanAccessBulkDeleteButton`), and a restore or permanent-delete button
  goes inside `CanAccessRestoreButton` or `CanAccessPurgeButton`. A screen's
  delete button is `MoveToTrashButton`, and `DeleteSelectedButton` for
  selected rows (Trash, above), which have their gates inside;
  `CanAccessDeleteButton` and `CanAccessBulkDeleteButton`, which delete
  without asking, are only for the kit's own pages. Each renders only on a
  yes: not while the question is open, not when it failed. An action on a
  record asks about that record, so its record-level rule decides; a bulk
  delete asks about every selected record the list has loaded. The kit's own
  pages use them too (`src/components/admin/LOCAL_CHANGES.md`), and the
  `local/no-ungated-buttons` lint rule fails an import of the kit's four
  buttons anywhere but that module and tests.
- **Clean room (ADR 0011 §8, ADR 0018 §3.4).** Never install an
  `@react-admin/` package (react-admin's Enterprise Edition), and never read
  or copy Enterprise source, types, styles or examples. `npm run clean-room`
  (in the `Admin licenses` CI job) fails when `package.json` or the lockfile
  names one.
- **Links to fixed admin paths** go through the basename:
  `` to={`${useBasename()}/about`} ``, never `to="/about"`. ra-core's
  `LinkBase` is a plain router link; `useCreatePath` and `useRedirect` add the
  basename themselves. `src/router.test.ts` rejects a root-absolute `to`.
- **Bindings (ADR 0005).** `src/bindings/` is written by ts-rs from the Rust
  DTOs (`cargo test` at the repository root) and committed. Never edit it by
  hand; lint and Prettier ignore it, `npm run typecheck` checks it.
- **Vendored code (ADR 0012 §4).** `src/components/admin/`,
  `src/components/ui/`, `src/lib/utils.ts`, `src/lib/field.type.ts`,
  `src/lib/i18nProvider.ts` and `src/hooks/use-mobile.ts` are copied from
  shadcn-admin-kit and shadcn/ui under MIT. Keep their `LICENSE` files where
  they are: the licence-notices plugin finds them beside the bundled code
  (ADR 0038). Any
  change to them is listed in that directory's `LOCAL_CHANGES.md`, and adding or
  re-syncing vendored files updates `THIRD_PARTY.md` at the repository root in
  the same PR. They keep their upstream formatting (Prettier ignores them).
  backend3's own files that adapt kit code, such as `src/layout/AppUserMenu.tsx`
  (from the kit's `user-menu.tsx`), are not vendored: backend3 owns and
  formats them, but `THIRD_PARTY.md` lists each one with the kit's licence
  file and what changed.
- **Installing kit or shadcn components.** Run the shadcn CLI from `admin/`
  with `HOME` set to a throwaway directory, never against a real home
  directory: the template's post-init step runs `git init` and `git commit`,
  and the registry's `~/AGENTS.md` target resolves to the project directory
  (`admin/AGENTS.md`). Then review the diff, re-apply `LOCAL_CHANGES.md`, and
  remove any nested `.git` the CLI created.
- **Dependencies.** Install with `npm ci`; `package-lock.json` is committed.
  Never vendor a patched copy of a dependency to fix it; wait for the
  upstream release (research: DECISIONS R22, D113). Copying a package's code
  into `src/` to patch it is vendoring too. The kit code that ADR 0012 §4
  copies and owns is not covered: it changes as the vendored-code rule above
  says. A new production dependency must pass `npm run licenses`, and so must
  a package that comes into the program of the editor's check, which ships in
  an image too (jsdom and what it needs, though they are development
  dependencies; ADR 0145); a licence that is not in `license-policy.json` is
  added only in a PR that states why it may be combined with AGPL-3.0-only
  (ADR 0022 §4). `allow` holds only licences of ADR 0022 §4's allow-list
  (deny.toml's `allow`); any other licence, including 0BSD and
  BlueOak-1.0.0, is an `exceptions` entry that names the package, one entry
  per package (ADR 0027).
  The `license-checker-rseidelsohn` block of `overrides` pins tar 8.2.3,
  glob 15.0.20 and minimatch 11.0.31 beneath that development-only checker
  (`npm run licenses`): its `@npmcli/arborist` chain asks for tar 7, glob 13
  and minimatch 10, and `npm audit` reports every release of those majors. The
  first later releases without a finding (2026-12-31) are tar 8.2.2, glob
  15.0.14 and minimatch 11.0.25, and no release of the checker or of arborist
  accepts all three yet. The checker's 6.0.0 (2026-12-29) keeps this chain and
  is announced as its last release, and its successor, `@lizenz/checker`
  1.0.0, would need the pins too: the chain of arborist 10 asks for tar 7,
  glob 14 and minimatch 10. The pins are published
  releases, never a patched copy (the rule above), and they stay scoped to
  the checker: tar 8 replaces tar 7's Node.js streams with web streams, and
  pacote, which arborist installs packages with, pipes each package into the
  Node.js stream that tar 7's `x()` returns. tar 8 is safe there only
  because the checker reads the installed tree and never installs, so the
  block never widens into a global tar override. glob 15 has no stream
  functions any more, and the chain calls only its `glob()`. Neither
  Dependabot's version updates nor its security updates edit `overrides`, so
  these pins move by hand when an advisory reaches the pinned version: change
  them in `package.json` first, then run `npm install --package-lock-only
  --ignore-scripts` and `npm ci`, and check that `npm ls tar glob minimatch`
  shows each one `overridden` and nothing invalid.
  `scripts/license-policy.test.mjs` fails when one of the three is pinned
  anywhere else in `overrides`, when a pin is not an exact version, and when
  the checker's tree in the lockfile loads another version than the pin.
  Remove the block, and those tests, once a release of the checker, or of the
  package that replaces it, brings an arborist chain that accepts those fixed
  versions.
- **Licence notices (ADR 0038).** Every build writes the licence notices of
  the bundled packages to `dist/licenses.txt`, which backend3 serves at
  `/admin/licenses.txt`: Vite's `build.license` lists the packages of the
  JavaScript chunks, and the `licenceNotices` plugin of
  `scripts/licence-notices.mjs` adds the packages that a stylesheet
  `@import`s or that an asset is copied from, then the licence files of the
  copied code of `src/`: every capitalised `LICENSE`, `LICENCE` or `COPYING`
  file in the directory of a bundled module or in a parent up to `src/`.
  Keep both in `vite.config.ts`, with the same file name.
  `scripts/licence-notices.build.test.mjs` builds the admin and fails when a
  bundled package is missing from the file or has no licence text, when a
  bundled path of `../THIRD_PARTY.md` lacks its licence file, or when a
  `NOTICE` file or a further licence file of a package is left out: the plugin
  adds those of the packages in the JavaScript chunks (ADR 0145), not those of
  a stylesheet's package or a `NOTICE` in `src/`. When it fails for a new
  dependency or newly copied code, fix the cause it names rather than the test.
- **Editor pins (editor.md §4.1).** Every `@tiptap/*` package is a direct
  dependency at one exact version, and prosemirror-view, prosemirror-model
  and prosemirror-tables are pinned exactly in `overrides`. Add or move them
  together, in `package.json` first and then with one `npm install`: with
  npm 11.19, adding an override to an already installed tree left a nested
  copy of prosemirror-view under each of its dependents, and `npm dedupe`
  removed them only together with unrelated version changes.
  For the `@tiptap/*` packages that one `npm install` fails with `ERESOLVE`,
  because their old entries in the lockfile ask for each other at exactly the
  old version: take the `node_modules/@tiptap/*` entries out of
  `package-lock.json` before it.
  `src/rich-text/pins.test.ts` fails on a range, a second version or a second
  copy.
- **domino** (a development dependency) is the parser of the live site's
  server, in the version that website_frontend locks, 2.1.6, for the test of
  the live sink chain (editor.md §13.6, P6). It moves only when that site
  does, so Dependabot leaves it alone, security updates included; its alerts
  still report an advisory.
- **Pinned majors.** `../.github/dependabot.yml` keeps Dependabot's version
  updates off the majors the ADRs pin: `@types/node` on the `.node-version`
  major, react-router 7, ra-core 5 and its peers, React 19, Vite 8,
  Tailwind 4 and tailwind-merge 3, the kit's `shadcn` and `@base-ui/react`,
  and TipTap 3 with its ProseMirror pins. It also keeps TypeScript on 6,
  because typescript-eslint does not support TypeScript 7 yet. A PR that moves
  one of them on purpose (a Node.js LTS move, a kit re-sync, the TypeScript 7
  move once typescript-eslint supports it) bumps the package itself and
  adjusts its rule there. Security updates are not filtered by these rules;
  close a security PR that leaves a pinned major and fix the advisory with a
  deliberate bump.
- **Configuration is explicit.** Only `src/main.tsx` reads `import.meta.env`,
  `window` or the constants `vite.config.ts` defines
  (`__CLIPBOARD_RECORDER__`); everything else gets its configuration as
  arguments or props.
- **The look of a body (editor.md §11).** `src/rich-text/vfg-content.css`
  styles stored content as website_frontend2 does, below `.vfg-content` only.
  It is unlayered, so inside that element it beats every Tailwind utility: a
  node view styles its content inline, and marks its chrome (buttons, badges)
  with `data-vfg-ui`, where the utilities work. A style that only the editor
  needs goes into `src/components/site-rich-text/editing-surface.css`.
  `vfg-content.css` declares Roboto in 400 and 700; declare no other Roboto
  face in the admin's page, least of all an italic one, which would replace
  the slant that the site shows. (`preview/angular/site.css` declares one in
  the preview's frame, a document of its own.)
- **The preview of a body (editor.md §12).** `src/rich-text/preview/` shows a
  body in a frame with `sandbox="allow-same-origin"`. Never add
  `allow-scripts` to it, never loosen its document's policy, and never put a
  body into the admin's own page: a preview shows what the server's sanitiser
  has not seen. A renderer's cleaning is the site's look, not a protection.
  Links in it have no address (`previewDocument` takes it off, with what
  could give one later): the sandbox does not stop a middle click from
  opening one.
  It shows a body as either of two sites. `frontend2/site.css` and
  `frontend2/sanitize.ts` are copies of website_frontend2's; a change of that
  site's look goes into both `site.css` and `vfg-content.css`. `angular/` is
  the live site, website_frontend, under MPL-2.0 (its own `LICENSE`): never
  edit, format or lint-fix the lines between the marks of
  `process-custom-tags.ts`, nor a rule of its `site.css`: tests hold the
  checksums of both, and both are copied again as a whole when the live site
  changes (editor.md §12.1, "When the copy must be updated"). It has no
  cleaning step, so only the frame and the policies stand between a pasted
  script and the admin.
- **An earlier body in the history (editor.md §12.3).** `RevisionFrame.tsx`
  has an empty `sandbox`: never add a token to it, not even
  `allow-same-origin` to measure its height, which is fixed for that reason.
  Its document, `revisionDocument`, has no `@font-face` rule, because such a
  frame gets no font without a CORS header, and no address of an embed. What
  is compared goes to the page as React text nodes only, and the comparison
  (`src/rich-text/compare/`) keeps its limits: a body may be megabytes long.
  The old admin's original of an imported body is only a download, a link
  with the `download` attribute; never read it into the page.
- **Fonts and images are files.** `build.assetsInlineLimit` is 0, because the
  CSP refuses the `data:` addresses that Vite writes for small ones;
  `src/recorder/production-bundle.test.ts` checks the build.
- **Development-only code stays out of production.** The clipboard recorder
  (`src/recorder/`, editor.md §13.1) is reachable only through the dynamic
  import that `src/main.tsx` guards with `__CLIPBOARD_RECORDER__`: always on
  the dev server, in a build only with `VITE_CLIPBOARD_RECORDER=1`, never in
  an image (the Containerfile pins it to `0`). No other application module
  imports `src/recorder/`; ESLint's `no-restricted-imports` fails one that
  does. Only `vite.config.ts` (for `recorder-flag.ts`) and tests may import
  it. `src/recorder/production-bundle.test.ts` fails if the image build holds
  the recorder's route or code.
- **The build-time source commit.** `VITE_SOURCE_COMMIT` is empty or a full
  40-character commit SHA; `vite.config.ts` rejects anything else. The footer
  links to the running commit (ADR 0012 §4).

## The admin gate

Run from `admin/`, with the Node.js major in `.node-version`:

```sh
npm ci
npm run lint        # ESLint, including the local/ rules of eslint-rules/
npm run format:check  # Prettier; `npm run format` rewrites the files it names
npm run typecheck   # tsc -b --noEmit over the app, the scripts and the E2E suite
npm test            # Vitest: unit tests, i18n completeness checks, licence-policy tests
npm run test:browser  # the paste and editing surface tests and the import's round trip in Chromium, Firefox and WebKit (below)
npm run licenses    # the licence check of the production dependencies and of the editor check's program
npm run clean-room  # no @react-admin/ (Enterprise) package in package.json or the lockfile
npm run build       # writes dist/, which backend3 serves at /admin
npm run editor-corpus -- <directory>  # the editor over exported bodies (below); CI runs it over the importer's fixtures only
npm run e2e         # Playwright: the admin in Chromium, /storage, the preview's isolation and the live sink chain in Chromium, Firefox and WebKit
```

The image build type-checks a copy of `admin/` alone, so a unit test reads a
file of the repository's `tests/` when it runs (`readFileSync`,
`import.meta.glob`) and never imports it: the import would pass every check
of a PR and break the image. ESLint's `no-restricted-imports` fails one.

`npm run e2e` needs backend3 already running with `LOCO_ENV=e2e` and serving
a `dist/` built as CI builds it
(`VITE_REPORT_MISSING_KEYS=1 VITE_CLIPBOARD_RECORDER=1 npm run build`), and
the seed account (`LOCO_ENV=e2e cargo loco db seed`; the root `AGENTS.md`,
"The seed account"). The admin specs fail on any CSP violation or console
error (`e2e/fixtures.ts`). A test of a page with a session calls
`signIn(page)` from `e2e/fixtures.ts` first. Every spec imports `test` from
`./fixtures.ts`, never from `@playwright/test`: its `context` fixture also
removes the request handlers of the test's context and of every page that
the context had, closed ones included, before the context closes
(`unrouteAll({ behavior: "ignoreErrors" })`), so a spec that routes a
request (`page.route`, `context.route`) gets that cleanup from the shared
fixture and adds no hook of its own. Closing the context frees the bodies
that `route.fetch()` fetched, so a handler that is between `route.fetch()`
and `response.json()` when a test ends would otherwise throw "Response has
been disposed" and fail a test that passed. The fixture's comment says why
it does not wait for such a handler, and `e2e/route-cleanup.spec.ts` makes
that race happen every time, so a broken cleanup fails the run. A context
that a test makes itself (`browser.newContext()`) is not the fixture's: a
test that routes one removes its handlers before it closes it. ESLint's
`no-restricted-imports` fails an import of `test`, or of the default export,
which is the same `test`, from `@playwright/test` or `playwright/test` under
`e2e/` (`eslint.config.js`). A test that expects an HTTP
error answer, such as the `401` of `/auth/me` before the sign-in, lists it in
`expectedHttpErrors` (status and path): Chromium logs every such answer as a
console error, and the guard ignores only the listed ones. A list of two or
more answers goes in Playwright's `[value, options]` form,
`test.use({ expectedHttpErrors: [[...], { scope: "test" }] })`: Playwright
takes any array whose second item is an object for that form, and would read
only the first answer (`e2e/session-expiry.spec.ts`). The path may be a
regular expression, for a record whose id the test learns only when it runs.
A test waits for the thing that it needs, never for a time. The limits of a
test (90 seconds) and of one `expect` (15 seconds, `playwright.config.ts`),
and of the unit tests' waits (15 seconds, `src/test/setup.ts`), are guards
against a test that hangs: a wait ends as soon as its check passes. They are
well over five seconds because React may put off a change of page for that
long while other updates go on (`src/test/setup.test.tsx`). So a slow machine
is no reason for a longer limit in a test; `test.slow()` is for a test whose
steps alone may take the server that long. A step that keeps the server busy
for seconds waits for its answer (`answerTo` of `e2e/sign-out.spec.ts`).
Nothing that a test reads may go away by itself: the test may look too late,
and a wait until it is gone would pass without the press that it checks.
Keys go where the focus is, and the body editor gives the focus back and takes
over a selection only in the page's next frame. So after a button or a menu of
the editor, a test expects the focus in the editor before it types
(`toBeFocused`); after a selection made with the keyboard or a click into a
text, it waits until the editor holds it before it goes to the toolbar
(`expectSelected`, `pressEnd` and `clickInto` of `e2e/body-editor.ts`; the
last two press or click again, because a key or a click may be lost when the
editor has only just got the focus). After a term typed into a picker, it
waits until the list is not busy (`aria-busy`) before it presses Enter: the
pickers mark their list as busy until the answer to that term is there, and
take no Enter from the one before. After a save that leads to another page, it
waits for that page, not only for its address (`expectEditPage` of
`e2e/fixtures.ts`).
The notices, sonner's toasts, stay in the tests until something closes them. A
person sees most of them for 4 seconds and a delete's for 10, and a test that
a busy machine held back for longer than that found none. So the `test` of
`e2e/fixtures.ts` stops sonner's timers in its pages, by telling them that they
are hidden (`keepNotices` of `e2e/sonner-notices.ts`); the admin's build is the
one that ships. So a check of how long a notice stays for a person belongs in
the unit tests. A test that opens a browser context of its own and reads a
notice there calls `keepNotices` on it first (`e2e/user-anonymise.spec.ts`).
A test finds a notice with `notices` or `noticeWith` of
`e2e/sonner-notices.ts` and reads it by closing it, with `closeNotice` or
`closeShownNotice`: one that stays open would answer for the next one of the
same text, and lies over what is below it. It takes back a delete with
`undoDelete` or `undoShownDelete`. All four expect the notice on the screen,
press its button with the keyboard and wait until it is gone; never click a
notice's „Bezárás” or „Visszavonás” with the pointer. A delete's notice gets
its „Visszavonás” after sonner has measured its height, so with the pointer on
it the notice changes its height and moves its close button out from under the
pointer and back, and a pointer click waited for that button until the test's
time ran out (the module's documentation has the details, and
`e2e/sonner-notices.spec.ts` closes such a notice once the stack, spread by
the resting pointer, has moved its button away, which it checks first).
ESLint's `no-restricted-syntax` fails, anywhere else under `e2e/`, sonner's
selector, a `getByText` of the notice of a delete, a restore or a permanent
delete, a click whose own expression names „Visszavonás”, and one whose own
expression names „Bezárás”, unless it goes through a dialog (a locator named
`dialog`, or `getByRole("dialog")`). A `getByText` of any other notice, and a
click on a locator that an earlier statement found, pass it, and review keeps
those out (`eslint.config.js`).
A test whose `afterEach` moves the records it wrote out of the live ones, or
deletes them, ends only once its page reads none of them any more: a read
sent after that cleanup answers `404`, rightly, and the guard fails the test.
So a create that opens the edit page waits for that page's read of the new
record (`save` of `e2e/event-forms.spec.ts`), and a test that ends with the
history panel open waits until the panel shows the revision of its last save
(`expectNewestInHistory` of `e2e/history.ts`). A test that ends on a
post's edit page, such as after a reload, waits until the form has read the
post's body and link (`expectPostFormRead` of `e2e/written-posts.ts`); one
that ends on a page's edit page, or moves the page to the trash from there,
waits until the form has read the page's body (`expectPageFormRead` of
`e2e/written-pages.ts`); and one that loads a newer version into the form
waits for that version's body before it saves (`e2e/stale-save.spec.ts`).
A test that writes a label names it with `writtenLabelName` of
`e2e/written-labels.ts`, so that the label list's tests, which run beside
it, still hold. It answers the question of one label's delete only once
the question shows how many live posts use the label
(`expectLabelUsageShown` there): the question reads that number when it
opens, and a read that the server answers after the delete gets a `404`,
which the guard fails.
A test of a list whose rows show the images of records that
other tests delete for good with their files (the posts, the authors, the
colleagues) opens the list at an address that already holds a search that
only its own or seeded rows match (`openPosts` of `e2e/posts.spec.ts`),
never unsearched, as the sidebar's link opens it: the unsearched first page
also shows the rows that those tests write and purge at the same time, and a
thumbnail whose file such a purge removed answers `404`, which the guard
rightly fails. A list whose images are media-library files that no test
removes is outside the rule: the banners' image is written once by
`e2e/banners.spec.ts`, and a banner's purge leaves its file. A test that signs
out or changes the password ends the seed account's sessions, which the other
tests share in parallel, and one that changes the account's address stops their
sign-ins, so it goes into `e2e/sign-out.spec.ts`: `playwright.config.ts` runs
that file in its own `sign-out` project, after every other admin test has passed,
one test at a time. Its forced password change sets the account's
`must_change_password` with `psql`, which must be on the PATH; so does a
state that no admin route makes, such as the refused version of
`e2e/revision-refusal.spec.ts`, the old admin's body of
`e2e/revision-view.spec.ts` or the imported body, with an image that lacks
its alternative text, of `e2e/image-alt-and-canary.spec.ts`. All go through
`e2e/database.ts`, which
writes the `DATABASE_URL` of the run's environment, which must be the
server's, or, while that is not set, `config/e2e.yaml`'s default,
`backend3_e2e` on `localhost:5432`, and refuses one that is not local. A run
on a database of its own sets the same `DATABASE_URL` for the server and for
`npm run e2e`.
Four specs run in all three engines, in the `engine-*` projects of
`playwright.config.ts`, so they need
`npx playwright install --with-deps chromium firefox webkit`:
`e2e/storage.spec.ts` opens files under `/storage`;
`e2e/body-preview-engines.spec.ts` shows hostile bodies in the body editor's
preview, as each of its two sites, and compares its geometry with the
editor's and that of the sites with each other (editor.md §12.2, §13.7);
`e2e/revision-view-engines.spec.ts` shows versions of a body, hostile ones
among them, in the history panel (editor.md §12.3); and
`e2e/sink-chain.spec.ts` sends the sanitiser's output through the public
site's own code into a page (editor.md §13.6, P6). The hostile body of the
second and the third is in `e2e/hostile-body.ts`, and the second has the
control that shows that each part of it acts without the protection. The last
one needs neither backend3 nor the admin. Its generated bodies come from the
Rust property tests: `bash ../scripts/ci/sanitiser-outputs.sh --out DIR`
writes them, and
`RICH_TEXT_OUTPUTS_DIR=DIR npx playwright test e2e/sink-chain.spec.ts` runs
over them (an absolute `DIR` for both). Without the variable those two tests
are skipped on your machine and fail in CI. What runs in its page
(`e2e/sink-chain-page.ts`) is sent there as text, so a function there uses no
name from outside itself, and it shares no code with the editor or the
sanitiser, whose mistakes it is to find.
The tests of hostile files and bodies do not use that guard: what the browser
stops is reported as exactly those errors, which is what they test. They
import `unguardedTest` of `e2e/fixtures.ts`, the same cleanup of request
handlers without the guard. The guard itself ignores one line, the browser's
report of a script that a sandboxed frame did not run, because Playwright puts
a script of its own into every frame, the preview's too.

`npm run editor-corpus -- <directory>` checks that the body editor returns
every stored body byte for byte (editor.md §13.4, data-migration.md V13). It
reads the file that `backend3-cli task export_rich_text_bodies
dir:<directory>` wrote. `scripts/editor-corpus/` is a Node.js program in
TypeScript, with a project of its own (`tsconfig.editor-corpus.json`), and
`vite.editor-corpus.config.ts` builds it into one file,
`dist-ssr/editor-corpus.mjs`, that runs without `node_modules`. What a change
there must keep:

- **The bodies are private.** Nothing that the program writes holds a piece of
  one: a failure is a table, an id and the names of the checks, an exception
  is the name of its class (`class-name.ts`), and a broken line is its number.
  Never write an error's message, a lost element's name or a diff. The tests
  put a marker into the bodies and look for it in everything written.
- **No rule of the editor is copied.** `J` is
  `src/rich-text/headless-editor.ts`, which the unit tests use too, and the
  comparisons call `loss-guard.ts` and `style-decls.ts`.
- **The exit codes** are 0 (every body passed), 20 (a body fails) and 21 (no
  result), apart from the codes that Node.js itself ends with. A run that
  checked no body has no result.
- **stdout holds the report alone**, but npm writes two lines of its own there
  first. A caller that reads the report uses
  `npm run --silent editor-corpus -- <directory>` or runs the built file.
- **A failed `bytes` is never harmless by itself.** The other checks do not see
  a lost text, paragraph or link address (`checks.ts`), so nothing may say that
  such a body is only spelled another way.
- **The modules that need the DOM** are loaded in the worker thread only, after
  `dom.ts` (`worker.ts`), because prosemirror-view looks at the DOM as it
  loads.
- **jsdom reads two files beside its own code**, which the build puts into the
  bundle. A jsdom update that moves them fails the build with a message that
  names the place in `vite.editor-corpus.config.ts`.

`../Containerfile.editor-check` ships the built file in a small image, with
`dist-ssr/licenses.txt`, the licence notices that the same build writes
(ADR 0145). When `program.build.test.ts` names a package without a licence text,
its npm package has no licence file: add the text of the project's repository
for exactly that version to `scripts/editor-corpus/licences/` and to
`MISSING_LICENCE_TEXTS` of the build. No test finds a part of a package that is
under another licence without the package saying so, as the data of tldts is
(MPL-2.0): look for one when a package comes into the program, and give it a
notice in `PART_NOTICES` of the build. `image.test.ts` reads the container file
and fails when anything else would get into the image. CI builds no image, so a
change of that file is built with podman first; its header has the commands.

CI runs it in the `Contract` job over the importer's fixtures, exported by the
task, and never over a body of the site. `AGENTS.md` ("Before you call it done")
has the two commands.

`npm run site-drift -- --site ORIGIN --article NUMBER` compares a public site
with the preview's copy of the live one (`src/rich-text/preview/angular/`,
editor.md §12.1, §13.7), on the page of that article. Any article that the site
shows will do; it is given because the site's server writes no link to one
into the front page. It is no part of the gate:
`.github/workflows/site-drift.yml` runs it weekly against the public site, and
`e2e/site-drift.spec.ts` against a local one made from the copy. That local
site answers as the public one was seen to, its front page and a missing
article included: keep it so, or the tests prove nothing about the real one.
Never run the check against the public site to try a change of it. Its log is
public, so nothing that stands on the site may get into it. When the article
is gone one day, the run says so, and its number is changed in the workflow.

`npm run test:browser` runs the paste tests (`src/rich-text/paste/*.test.ts`,
the degrade-safely suite among them, and
`src/rich-text/extensions/office-paste.test.ts`) in Chromium, Firefox and
WebKit through Vitest's browser mode (`vitest.browser.config.ts`,
`@vitest/browser-playwright`), because the paste filter reads styles through
each engine's CSSOM (editor.md §13.5), and the round trip of the import
normaliser's outputs (`src/rich-text/normaliser-round-trip.test.ts`,
data-migration.md §10 V13), because each engine has a parser of its own and
the check over the site's own bodies runs under jsdom only (editor.md §13.4).
It needs the same browsers as the
E2E suite (`npx playwright install --with-deps chromium firefox webkit`) but
no running backend3; the `Admin test` CI job runs it after `npm test`. The
same files also run under jsdom with `npm test`. A `*.browser.test.tsx` file
runs only in the browsers: it measures the layout and the cascade of the
admin's real stylesheets, which jsdom does not compute
(`src/components/site-rich-text/EditingSurface.browser.test.tsx`, the look of
the body editor's surface, `BodyPreview.browser.test.tsx` beside it, the
preview's frame and what the live site does differently in it, and
`src/resources/history/RichTextComparison.browser.test.tsx`, the room and the
frames of two versions of a body), or needs an
engine's own keys, clipboard and cursor
(`src/resources/SaveOnce.browser.test.tsx`, the inputs and the body editor of
a form whose save leads away,
`src/resources/site-settings/SiteSettingsPage.browser.test.tsx`, the rows of a
list in a form whose save stays,
`src/components/site-rich-text/EditorShortcuts.browser.test.tsx`, the list
shortcuts of the body editor over a body with an image, its list buttons at the
cursor and its table menu over cells selected with the mouse, and
`SlowPage.browser.test.tsx` beside it, a letter that comes while a slow form
renders the ones before it), or the browser's own
drags, which jsdom does not have (`src/components/tree/TreeDrag.browser.test.tsx`,
the drag and drop of the tree and the layout of its rows), or presses the mouse
where the layout decides what is under it
(`src/auth/SessionExpiryDialog.browser.test.tsx`, a
press beside the in-place sign-in with a popup open behind it), or makes the
window lower than a dialog or a popup
(`src/components/dialog-scroll/dialog-scroll.browser.test.tsx`, and
`src/resources/pickers.browser.test.tsx` for the pickers). Its tests
import `@/index.css` themselves. A test that looks at the page in the middle of
a drag moves the mouse with the command `mouse` of `vitest.browser.config.ts`,
twice on the same spot: during a drag, Playwright's Chromium sends `dragover`
only for a move within one element, while a real mouse repeats it even at rest.
An E2E test does the same with `page.mouse` (`pointAt` in
`e2e/menu-items.spec.ts`).
`vitest` and `@vitest/browser-playwright` move together: vitest names the
plugin's exact version as its peer (one Dependabot group).
