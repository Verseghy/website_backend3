/**
 * The generic tree screen of ADR 0018 §3.4, "Tree with details": a
 * resource's records as a tree on one side and, beside it, the details pane
 * with the edit form of the selected node, with buttons for a new top-level
 * record and a new child. A screen hands it the resource, its create and
 * edit forms, the optional depth cap and the texts, and fills in what a node
 * shows beside its name; everything else is here, so every hierarchy gets
 * the same screen (the menu's is `src/resources/menu-items/MenuTree.tsx`).
 * It is built only from ADR 0018 §3.4 and from public documentation (the
 * clean-room rule there); no `@react-admin/*` package is involved.
 *
 * - **The records** come from the data provider's `getTree`
 *   (`src/data-provider/tree-methods.ts`), every live record at once, which
 *   `./Tree.tsx` nests. react-query reads them on each visit and again when
 *   the window regains focus (its defaults, which `src/main.tsx` keeps for
 *   ra-core's lists too), and the screen reads them after every save. A
 *   read that fails says so with a button that reads again: in place of the
 *   tree when there is none yet, and otherwise above the tree read before,
 *   which stays as the user left it.
 * - **The details pane** shows what the address names, below the
 *   resource's list address: the edit form of the selected node
 *   (`/admin/<resource>/7`), the create form (`/admin/<resource>/create`),
 *   or a line that asks to choose. The address holds the selection, so a
 *   reload, a bookmark and the Back button keep it (ADR 0004). Each node's
 *   name is a link to its address, `aria-current` on the selected one.
 * - **New records**: the header's button opens the create form for the top
 *   level, and the button beside a node opens it with that node chosen as
 *   the parent (`?source={"parent_id":…}`, which ra-core's create form
 *   reads). Only a node that the depth cap lets take a child offers one
 *   (`canHaveChildren` of `./tree-model.ts`). Both appear only for an
 *   account that may create records of the resource (ADR 0007 §7).
 * - **Moves**: „Fel” and „Le” on the selected node move it one place among
 *   its siblings, „Beljebb” last under the sibling above it and „Kijjebb”
 *   right after its parent (`./MoveButtons.tsx`, ADR 0018 §3.3, §3.4), for
 *   an account that may edit records of the resource; a button whose move
 *   the depth cap or a cycle rules out is disabled (`nodeMoves` of
 *   `./tree-moves.ts`). The tree shows the move at once
 *   and then the whole tree that the server answers; a refused move is put
 *   back, with its Hungarian message. A status line, which only a screen
 *   reader reads, says where the node is once the server has moved it (and
 *   under which parent, when it changed), and is cleared by a refusal, whose
 *   notification says why.
 * - **Drag and drop**, for the same account: every node has a handle, and a
 *   drop beside or inside another node, or below the last one, is the same
 *   move as a button's, with everything that follows from it. Where the
 *   depth cap or a cycle refuses a drop, the tree marks the place as not
 *   allowed (`./Tree.tsx`, `./use-tree-drag.ts`).
 * - **The trash** (ADR 0011 §8), for a resource that hands one over
 *   ({@link TreeTrash}): the header's „Lomtár” opens the resource's list of
 *   the records in the trash at `/admin/<resource>/trash`, in place of the
 *   tree and its pane, and the link beside it there leads back. Both are for
 *   an account that may restore records of the resource, the one that the
 *   server shows the trash to. A record in the trash has no place in the
 *   tree, so its trash is a list. Every step of the trash reads the tree
 *   again (`src/resources/trash/trash-cache.ts`): the server renumbers the
 *   siblings of a deleted or restored record.
 *
 * The forms are the resource's own, without their breadcrumb (the screen
 * has one); a save, and a refused save too, reads the tree again, so a new
 * record or a new name shows at once. The screen asks `list` access as
 * ra-core's list pages do, shows nothing until the answer is yes, and goes to
 * the access-denied page on a no (`src/auth/AccessPages.tsx`). The
 * resource's `<Resource>` has only this screen as its `list`, with
 * `hasCreate` and `hasEdit`: ra-core's own routes for the forms would hide
 * the tree.
 */
import { useQueryClient } from "@tanstack/react-query"
import { ArrowLeft, Plus, RefreshCw, Trash2 } from "lucide-react"
import {
  LinkBase,
  Translate,
  useAuthenticated,
  useBasename,
  useCanAccess,
  useCreatePath,
  useGetResourceLabel,
  useHasDashboard,
  useRequireAccess,
  type Identifier,
} from "ra-core"
import {
  useCallback,
  useState,
  type ComponentType,
  type ReactNode,
  type RefObject,
} from "react"
import {
  Outlet,
  Route,
  Routes,
  useLocation,
  useMatch,
  useParams,
} from "react-router-dom"

import {
  CanAccessCreateButton,
  ResourceAccessGate,
} from "@/auth/access-buttons"
import {
  Breadcrumb,
  BreadcrumbItem,
  BreadcrumbPage,
} from "@/components/admin/breadcrumb"
import { Button, buttonVariants } from "@/components/ui/button"
import { useT, type MessageKey } from "@/i18n/keys"
import { cn } from "@/lib/utils"
import { truncateText } from "@/resources/truncate-text"

import {
  MoveButtons,
  usePressedMove,
  useTreeMove,
  type PressedMove,
  type TreeMove,
} from "./MoveButtons"
import { Tree, type TreeNodeState } from "./Tree"
import { treeKey, type TreeRecord } from "./tree-model"
import { nodeMoves, siblingPlaces } from "./tree-moves"
import { treeQueryKey, useTreeRecords } from "./tree-queries"

/** The texts of one tree screen, as keys of `hu.ts` in its own namespace. */
export interface TreeWithDetailsMessages {
  /** The accessible name of the tree's navigation landmark. */
  readonly label: MessageKey
  /** The header's button, which opens the create form on the top level. */
  readonly newTopLevel: MessageKey
  /**
   * The label of the button beside a node that opens the create form under
   * it; `%{name}` is the node's name.
   */
  readonly newChild: MessageKey
  /** The pane while no node is chosen. */
  readonly pick: MessageKey
  /** What stands in place of a tree without records. */
  readonly empty: MessageKey
  /** The alert of a read of the tree that failed. */
  readonly failed: MessageKey
}

/** What the screen hands its create and edit forms. */
export interface TreeFormProps {
  /** Always `true`: the screen shows the one breadcrumb. */
  readonly disableBreadcrumb: boolean
  /** The save's options beside the form's own: reading the tree again. */
  readonly mutationOptions: {
    /** Runs after every save, a refused one too. */
    readonly onSettled: () => void
  }
}

/**
 * The trash of a tree's resource (ADR 0011 §8): its records in the trash,
 * which the screen shows at `trash` in place of the tree and its pane. A
 * tree shows only live records, and a record in the trash has no place in
 * it, so the trash is a list of its own, which the header links to.
 */
export interface TreeTrash {
  /**
   * The list of the records in the trash, with their „Visszaállítás” and
   * „Végleges törlés” (`src/resources/trash/TrashDataTable.tsx`).
   */
  readonly list: ComponentType
  /** The header's link from the trash back to the tree. */
  readonly back: MessageKey
}

/** Props of {@link TreeWithDetails}. */
export interface TreeWithDetailsProps<R extends TreeRecord> {
  /**
   * The ra-core resource: its `getTree` gives the records, its create and
   * edit addresses hold the pane, and its access answers gate the screen and
   * the new-record buttons.
   */
  readonly resource: string
  /**
   * The depth cap, 1 being the top level (ADR 0018 §3.2); by default the
   * tree has any depth. It decides which nodes offer a new child, which
   * moves the buttons offer and which drops the tree takes; the server's rule
   * is the one that counts.
   */
  readonly maxDepth?: number
  /** The screen's texts, see {@link TreeWithDetailsMessages}. */
  readonly messages: TreeWithDetailsMessages
  /**
   * A node's name: its link's text, cut to 40 characters (SHR-05), and the
   * name in its buttons' labels.
   *
   * @param record - the node's record.
   */
  readonly nodeName: (record: R) => string
  /**
   * The line under a node's name, cut the same way, such as where it leads;
   * none by default.
   *
   * @param record - the node's record.
   */
  readonly nodeDescription?: (record: R) => string
  /**
   * What follows a node's name on its line, such as badges; nothing by
   * default.
   *
   * @param state - the node and what the tree knows of it.
   */
  readonly renderBadges?: (state: TreeNodeState<R>) => ReactNode
  /** The resource's create form, which the pane shows at `create`. */
  readonly create: ComponentType<TreeFormProps>
  /** The resource's edit form, which the pane shows at a record's id. */
  readonly edit: ComponentType<TreeFormProps>
  /**
   * The resource's trash; none by default. With it, the header links to
   * the trash for an account that may restore records of the resource, the
   * one that the server shows the trash to.
   */
  readonly trash?: TreeTrash
}

/**
 * Where the trash is, below the resource's list address
 * (`/admin/<resource>/trash`): no record's id, which is a number, reads as
 * it, and react-router ranks the fixed segment before `:id` anyway.
 */
export const TRASH_PATH = "trash"

// The key stays importable from the screen, where it was first.
export { treeQueryKey } from "./tree-queries"

/**
 * The address of the create form with `parent` chosen: ra-core's create
 * form reads the JSON of the `source` parameter as its starting record.
 *
 * @param parent - the parent's id.
 * @returns the query string, with its `?`.
 */
export function newChildSearch(parent: Identifier): string {
  return `?${new URLSearchParams({ source: JSON.stringify({ parent_id: parent }) })}`
}

/**
 * The callback that reads a resource's tree again, for a save's `onSettled`.
 *
 * @param resource - the ra-core resource.
 * @returns the callback.
 */
function useRefreshTree(resource: string): () => void {
  const queryClient = useQueryClient()
  return useCallback(() => {
    void queryClient.invalidateQueries({ queryKey: treeQueryKey(resource) })
  }, [queryClient, resource])
}

/**
 * Shows a text cut to the lists' 40 characters, with the whole text in its
 * tooltip when it is cut (SHR-05).
 *
 * @param props.text - the text.
 * @returns the text.
 */
function Cut({ text }: { readonly text: string }) {
  const shown = truncateText(text)
  return <span title={shown === text ? undefined : text}>{shown}</span>
}

/**
 * What a node shows: its name as a link to its edit form, what the screen
 * puts beside it, and the line under it.
 *
 * @param props.state - the node and whether it is selected.
 * @param props.screen - the screen's props.
 * @returns the node's content.
 */
function NodeContent<R extends TreeRecord>({
  state,
  screen,
}: {
  readonly state: TreeNodeState<R>
  readonly screen: TreeWithDetailsProps<R>
}) {
  const createPath = useCreatePath()
  const { record } = state.node
  const description = screen.nodeDescription?.(record)
  return (
    <div className="flex flex-col gap-0.5">
      <div className="flex flex-wrap items-center gap-x-2 gap-y-1">
        <LinkBase
          to={createPath({
            resource: screen.resource,
            type: "edit",
            id: record.id,
          })}
          aria-current={state.selected ? "page" : undefined}
          className="wrap-anywhere hover:underline aria-[current=page]:font-semibold"
        >
          <Cut text={screen.nodeName(record)} />
        </LinkBase>
        {screen.renderBadges?.(state)}
      </div>
      {description === undefined ? null : (
        <span className="text-sm wrap-anywhere text-muted-foreground">
          <Cut text={description} />
        </span>
      )}
    </div>
  )
}

/**
 * The button beside a node that opens the create form with the node chosen
 * as the parent, for an account that may create records, under the cap.
 *
 * @param props.state - the node and whether it may take a child.
 * @param props.screen - the screen's props.
 * @returns the link, or nothing.
 */
function NewChildButton<R extends TreeRecord>({
  state,
  screen,
}: {
  readonly state: TreeNodeState<R>
  readonly screen: TreeWithDetailsProps<R>
}) {
  const t = useT()
  const createPath = useCreatePath()
  if (!state.canHaveChildren) {
    return null
  }
  const { record } = state.node
  const label = t(screen.messages.newChild, { name: screen.nodeName(record) })
  return (
    <ResourceAccessGate action="create" resource={screen.resource}>
      <LinkBase
        to={{
          pathname: createPath({ resource: screen.resource, type: "create" }),
          search: newChildSearch(record.id),
        }}
        aria-label={label}
        title={label}
        className={cn(
          buttonVariants({ variant: "ghost", size: "icon-sm" }),
          "shrink-0"
        )}
      >
        <Plus aria-hidden />
      </LinkBase>
    </ResourceAccessGate>
  )
}

/**
 * The buttons of a node: the new child's beside its name, and „Fel”, „Le”,
 * „Beljebb” and „Kijjebb” on the selected node, for an account that may edit
 * records of the resource (ADR 0018 §3.4, "on the selected node"). The four
 * have a line of their own below the name: the column is too narrow for them
 * beside it, and they would reach over the form.
 *
 * @param props.state - the node and what the tree knows of it.
 * @param props.screen - the screen's props.
 * @param props.records - the records that the tree shows, in which the
 *   buttons' moves are counted.
 * @param props.move - the screen's move.
 * @param props.pressedRef - the screen's last press of a move button.
 * @returns the buttons.
 */
function NodeActions<R extends TreeRecord>({
  state,
  screen,
  records,
  move,
  pressedRef,
}: {
  readonly state: TreeNodeState<R>
  readonly screen: TreeWithDetailsProps<R>
  readonly records: readonly R[]
  readonly move: TreeMove<R>["move"]
  readonly pressedRef: RefObject<PressedMove | null>
}) {
  const { record } = state.node
  return (
    <>
      <NewChildButton state={state} screen={screen} />
      {state.selected ? (
        <ResourceAccessGate action="edit" resource={screen.resource}>
          <div className="flex basis-full flex-wrap gap-1">
            <MoveButtons
              record={record}
              moves={nodeMoves(records, record, screen.maxDepth)}
              name={screen.nodeName(record)}
              move={move}
              pressedRef={pressedRef}
            />
          </div>
        </ResourceAccessGate>
      ) : null}
    </>
  )
}

/**
 * The tree's column: the tree, or what stands in its place while it is
 * read, when it is empty and when its first read failed; a failed later
 * read shows its alert above the tree read before.
 *
 * @param props.screen - the screen's props.
 * @param props.selectedId - the id of the record that the pane shows.
 * @returns the column's content.
 */
function TreeColumn<R extends TreeRecord>({
  screen,
  selectedId,
}: {
  readonly screen: TreeWithDetailsProps<R>
  readonly selectedId: string | undefined
}) {
  const t = useT()
  const { data, isError, isFetching, refetch } = useTreeRecords<R>(
    screen.resource
  )
  // Where the last moved node is, for a screen reader: said only once the
  // server has moved it, from the tree that it answered, and cleared by a
  // refusal, since that move did not happen (its notification says why).
  const [moved, setMoved] = useState("")
  const { nodeName } = screen
  const onMoved = useCallback(
    (record: R, tree: readonly R[]) => {
      const key = treeKey(record.id)
      const place = siblingPlaces(tree).get(key)
      // The server's record, whose name may have changed since the press.
      const current = tree.find((each) => treeKey(each.id) === key)
      if (place === undefined || current === undefined) {
        setMoved("")
        return
      }
      const values = {
        name: nodeName(current),
        place: place.index + 1,
        count: place.count,
      }
      // The parent before this press, as the tree showed it, and after it.
      const before =
        record.parent_id === null ? null : treeKey(record.parent_id)
      const after =
        current.parent_id === null ? null : treeKey(current.parent_id)
      const parent =
        after === null
          ? undefined
          : tree.find((each) => treeKey(each.id) === after)
      if (before === after) {
        setMoved(t("tree.moved", values))
      } else if (after === null) {
        setMoved(t("tree.moved_top", values))
      } else if (parent === undefined) {
        setMoved(t("tree.moved", values))
      } else {
        setMoved(t("tree.moved_under", { ...values, parent: nodeName(parent) }))
      }
    },
    [nodeName, t]
  )
  const onRefused = useCallback(() => {
    setMoved("")
  }, [])
  const { move } = useTreeMove<R>(screen.resource, { onMoved, onRefused })
  // The question of the buttons' gate (`NodeActions`), for the whole tree:
  // no handle until the answer is yes.
  const { canAccess: canEdit } = useCanAccess({
    action: "edit",
    resource: screen.resource,
  })
  // The last press of a move button, which outlives the node's buttons when
  // the node moves to another parent and is mounted anew.
  const pressedRef = usePressedMove()
  const failure = isError ? (
    <div role="alert" className="flex flex-col items-start gap-2 p-2">
      <p className="text-sm">{t(screen.messages.failed)}</p>
      <Button
        type="button"
        variant="outline"
        size="sm"
        disabled={isFetching}
        onClick={() => void refetch()}
      >
        <RefreshCw aria-hidden />
        {t("ra.action.refresh")}
      </Button>
    </div>
  ) : null
  if (data === undefined) {
    return (
      failure ?? (
        <p className="p-2 text-sm text-muted-foreground">
          {t("ra.message.loading")}
        </p>
      )
    )
  }
  return (
    <>
      {/* In front of the tree, which stays mounted with what the user
          opened and closed: the records it shows are still the last ones
          read. */}
      {failure}
      {data.length === 0 ? (
        <p className="p-2 text-sm text-muted-foreground">
          {t(screen.messages.empty)}
        </p>
      ) : (
        <Tree<R>
          records={data}
          maxDepth={screen.maxDepth}
          selectedId={selectedId}
          label={t(screen.messages.label)}
          nodeName={screen.nodeName}
          renderNode={(state) => <NodeContent state={state} screen={screen} />}
          renderActions={(state) => (
            <NodeActions
              state={state}
              screen={screen}
              records={data}
              move={move}
              pressedRef={pressedRef}
            />
          )}
          onDrop={canEdit === true ? move : undefined}
        />
      )}
      <p role="status" className="sr-only">
        {moved}
      </p>
    </>
  )
}

/**
 * The tree beside the pane that the address names, in two columns, the pane
 * below the tree on a narrow screen. A layout route: the route below it
 * holds the selected record's `id`, which react-router hands to this route's
 * params too.
 *
 * @param props.screen - the screen's props.
 * @returns the two columns.
 */
function TreeLayout<R extends TreeRecord>({
  screen,
}: {
  readonly screen: TreeWithDetailsProps<R>
}) {
  const { id } = useParams()
  return (
    <div className="grid items-start gap-6 lg:grid-cols-[minmax(16rem,24rem)_minmax(0,1fr)]">
      <div className="min-w-0 rounded-md border p-2">
        <TreeColumn screen={screen} selectedId={id} />
      </div>
      <div className="min-w-0">
        <Outlet />
      </div>
    </div>
  )
}

/**
 * The pane while no record is chosen.
 *
 * @param props.message - the line's key.
 * @returns the line that asks to choose.
 */
function NoSelection({ message }: { readonly message: MessageKey }) {
  const t = useT()
  return <p className="text-muted-foreground">{t(message)}</p>
}

/**
 * The edit form of the record that the address names.
 *
 * @param props.form - the resource's edit form.
 * @param props.refresh - reads the tree again.
 * @returns the pane.
 */
function EditPane({
  form: Form,
  refresh,
}: {
  readonly form: ComponentType<TreeFormProps>
  readonly refresh: () => void
}) {
  const { id } = useParams()
  return (
    // A new record, a new form: what was typed for one never shows for
    // another.
    <Form key={id} disableBreadcrumb mutationOptions={{ onSettled: refresh }} />
  )
}

/**
 * The create form, with the parent of the address chosen.
 *
 * @param props.form - the resource's create form.
 * @param props.refresh - reads the tree again.
 * @returns the pane.
 */
function CreatePane({
  form: Form,
  refresh,
}: {
  readonly form: ComponentType<TreeFormProps>
  readonly refresh: () => void
}) {
  const { search } = useLocation()
  return (
    // ra-core's create form takes the record of the address once, when it
    // mounts, so another parent's button, or the top level's after it,
    // needs a new form: without the key the form keeps the first parent
    // and saves the record under it.
    <Form
      key={search}
      disableBreadcrumb
      mutationOptions={{ onSettled: refresh }}
    />
  )
}

/**
 * The trash in place of the tree and its pane: its heading and the
 * resource's list of it, for an account that may restore records of the
 * resource; nothing for another, whom the header offers no link to it.
 *
 * @param props.trash - the resource's trash.
 * @param props.resource - the ra-core resource.
 * @returns the pane.
 */
function TrashPane({
  trash: { list: List },
  resource,
}: {
  readonly trash: TreeTrash
  readonly resource: string
}) {
  const t = useT()
  return (
    <ResourceAccessGate action="restore" resource={resource}>
      <section
        aria-labelledby="tree-trash-heading"
        className="flex flex-col gap-2"
      >
        <h3 id="tree-trash-heading" className="text-lg font-semibold">
          {t("trash.name")}
        </h3>
        <List />
      </section>
    </ResourceAccessGate>
  )
}

/**
 * The header's links between the tree and the trash, for an account that
 * may restore records of the resource: „Lomtár” beside the tree, and the
 * screen's way back in the trash.
 *
 * @param props.resource - the ra-core resource.
 * @param props.trash - the resource's trash.
 * @returns the link, or nothing.
 */
function TrashLink({
  resource,
  trash,
}: {
  readonly resource: string
  readonly trash: TreeTrash
}) {
  const t = useT()
  const createPath = useCreatePath()
  const listPath = createPath({ resource, type: "list" })
  const inTrash = useMatch(`${listPath}/${TRASH_PATH}/*`) !== null
  return (
    <ResourceAccessGate action="restore" resource={resource}>
      <LinkBase
        to={inTrash ? listPath : `${listPath}/${TRASH_PATH}`}
        className={buttonVariants({ variant: "outline" })}
      >
        {inTrash ? <ArrowLeft aria-hidden /> : <Trash2 aria-hidden />}
        {t(inTrash ? trash.back : "trash.name")}
      </LinkBase>
    </ResourceAccessGate>
  )
}

/**
 * The screen once its access is known: the header with the breadcrumb, the
 * title and the new top-level record's button, over the tree and its pane.
 *
 * @param props.screen - the screen's props.
 * @returns the page.
 */
function TreeScreen<R extends TreeRecord>({
  screen,
}: {
  readonly screen: TreeWithDetailsProps<R>
}) {
  const t = useT()
  const getResourceLabel = useGetResourceLabel()
  const hasDashboard = useHasDashboard()
  const basename = useBasename()
  const refresh = useRefreshTree(screen.resource)
  const title = getResourceLabel(screen.resource, 2)
  return (
    <>
      <Breadcrumb>
        {hasDashboard ? (
          <BreadcrumbItem>
            <LinkBase to={`${basename}/`}>
              <Translate i18nKey="ra.page.dashboard" />
            </LinkBase>
          </BreadcrumbItem>
        ) : null}
        <BreadcrumbPage>{title}</BreadcrumbPage>
      </Breadcrumb>
      <div className="my-2 flex flex-wrap items-start justify-between gap-2">
        <h2 className="mb-2 text-2xl font-bold tracking-tight">
          {t("ra.page.list", { name: title })}
        </h2>
        <div className="flex flex-wrap items-center gap-2">
          {screen.trash === undefined ? null : (
            <TrashLink resource={screen.resource} trash={screen.trash} />
          )}
          <CanAccessCreateButton
            resource={screen.resource}
            label={screen.messages.newTopLevel}
          />
        </div>
      </div>
      <Routes>
        {screen.trash === undefined ? null : (
          <Route
            path={`${TRASH_PATH}/*`}
            element={
              <TrashPane trash={screen.trash} resource={screen.resource} />
            }
          />
        )}
        <Route element={<TreeLayout screen={screen} />}>
          <Route
            index
            element={<NoSelection message={screen.messages.pick} />}
          />
          <Route
            path="create/*"
            element={<CreatePane form={screen.create} refresh={refresh} />}
          />
          <Route
            path=":id/*"
            element={<EditPane form={screen.edit} refresh={refresh} />}
          />
        </Route>
      </Routes>
    </>
  )
}

/**
 * A resource's tree screen, the `list` of its `<Resource>`, which also holds
 * its create and edit forms.
 *
 * @param props - see {@link TreeWithDetailsProps}.
 * @returns the page, once the account may list the resource; nothing
 *   before, and nothing while a no or a failed question leads away.
 */
export function TreeWithDetails<R extends TreeRecord>(
  props: TreeWithDetailsProps<R>
) {
  const { isPending: isPendingAuthenticated } = useAuthenticated()
  const question = {
    action: "list",
    resource: props.resource,
    enabled: !isPendingAuthenticated,
  }
  // Leads to the access-denied page on a no and to the authentication-error
  // page on a failure, as ra-core's list pages do.
  const { isPending: isPendingAccess } = useRequireAccess(question)
  // The same question, answered from ra-core's cache, for the answer itself,
  // which useRequireAccess does not return: the screen, and its read of the
  // tree, wait for a yes rather than run until that redirect.
  const { canAccess } = useCanAccess(question)
  if (isPendingAuthenticated || isPendingAccess || canAccess !== true) {
    return null
  }
  return <TreeScreen screen={props} />
}
