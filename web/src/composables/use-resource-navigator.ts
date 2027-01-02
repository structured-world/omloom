import { onScopeDispose, ref, shallowRef, triggerRef, watch, type Ref, type ShallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind as K, call, isAccessFailure, key, model, type AssetRef } from '@/components/api';
import { present } from '@/services/present';
import { ResourceTree, type TreeEntry, type TreeNode } from '@/services/resource-tree';

export interface ResourceEntry extends TreeEntry {
  readonly item: model.Item;
  readonly context: model.ItemContext | undefined;
  /** It is outside the scope that the view compares its resources with. */
  readonly outside: boolean;
}

/** What limits the permitted inventory to a part that the person has chosen. */
export interface Scope {
  roots: AssetRef[];
  network: model.NetworkSelection | undefined;
}

/** Kinds that can hold other resources; the server tells which of them hold nothing. */
const EXPANDABLE = new Set<K>([
  K.SITE,
  K.LOCATION,
  K.RACK,
  K.DEVICE,
  K.VIRTUAL_MACHINE,
  K.SOFTWARE_INSTALLATION,
  K.SERVICE,
  K.WORKLOAD,
  K.CONTAINER,
  K.INTERFACE,
  K.PORT,
  K.PHYSICAL_COMPONENT,
  K.PHYSICAL_POSITION,
  K.ADDRESS_SPACE,
  K.PREFIX,
  K.L2_DOMAIN,
  K.SOFTWARE_PRODUCT,
]);

/** Whether the contents of a resource can take the place of the list. */
export function isBranch(kind: K, context?: model.ItemContext): boolean {
  // Members of these are related to them, not placed in them.
  if (kind === K.L2_DOMAIN || kind === K.SOFTWARE_PRODUCT) return false;
  return EXPANDABLE.has(kind) && !context?.childless;
}

/** One tree with everything needed to show it again as it was left. */
export class LevelView {
  readonly id = Symbol();
  /** The tree changes in place, so it is read from this reference at every use. */
  readonly tree: ShallowRef<ResourceTree<ResourceEntry>>;
  /** The row that the keyboard acts on. */
  readonly active = shallowRef<TreeNode<ResourceEntry>>();
  /** Position to restore after leaving the tree without choosing another place. */
  private position: number | undefined;

  /** Resources of a flat `query` without a scope of its own are compared with the given `scope`. */
  constructor(query: model.Query, expandable: boolean, unavailable: () => string, scope?: Scope) {
    async function browse(
      query: model.Query,
      shown: ResourceEntry | undefined,
      abort: AbortSignal,
    ): Promise<model.BrowsePage> {
      const after =
        shown &&
        model.ShownResource.create(
          present({ target: shown.item.target, revision: shown.revision }),
        );
      const result = await call(
        { oneofKind: 'browse', browse: model.Browse.create(present({ query, after })) },
        undefined,
        abort,
      );
      if (result.oneofKind !== 'browsePage') throw Error(unavailable());
      return result.browsePage;
    }
    /**
     * The same page within the scope. Its resources are some of those on the page, in the same
     * order, so a resource that it does not list is outside.
     */
    async function inScope(
      { roots, network }: Scope,
      after: ResourceEntry | undefined,
      abort: AbortSignal,
    ) {
      const asked = model.Query.create(
        present({ ...query, roots, network, columns: ['name'], includeContext: false }),
      );
      try {
        const page = await browse(asked, after, abort);
        return { page, keys: new Set(page.items.map(({ target }) => key(target))) };
      } catch (error) {
        // A scope that may not be read any more holds nothing.
        if (isAccessFailure(error)) return { page: undefined, keys: new Set<string>() };
        throw error;
      }
    }
    /** Only then does a resource that one page lacks tell anything about the other page. */
    const sameState = (one: model.BrowsePage, other: model.BrowsePage) =>
      one.revision === other.revision && one.authorityRevision === other.authorityRevision;
    const tree = shallowRef(
      new ResourceTree<ResourceEntry>(
        {
          async read(parent, after, abort) {
            const asked = model.Query.create(
              present({ ...query, focus: parent?.item.target ?? query.focus }),
            );
            const pair = () =>
              Promise.all([browse(asked, after, abort), scope && inScope(scope, after, abort)]);
            let [page, within] = await pair();
            // After a change of the inventory or of the access between them, both are read again.
            for (let left = 3; within?.page && !sameState(within.page, page); left--) {
              if (!left) throw Error(unavailable());
              [page, within] = await pair();
            }
            const { items, contexts, more, revision } = page;
            const surroundings = new Map(contexts.map((context) => [key(context.target), context]));
            return {
              more,
              revision,
              entries: items.map((item) => {
                const context = surroundings.get(key(item.target));
                return {
                  key: key(item.target),
                  revision: item.revision,
                  expandable: expandable && EXPANDABLE.has(item.kind) && !context?.childless,
                  item,
                  context,
                  outside: !!within && !within.keys.has(key(item.target)),
                };
              }),
            };
          },
          judge(error) {
            if (isAccessFailure(error)) return 'withdrawn';
            const expired =
              error instanceof Error && 'code' in error && error.code === 'FAILED_PRECONDITION';
            return expired ? 'moved' : 'failed';
          },
        },
        () => triggerRef(tree),
      ),
    );
    this.tree = tree;
  }

  rememberPosition(scrollTop: number) {
    this.position = scrollTop;
  }

  get scrollTop() {
    return this.position;
  }

  /** Goes on from this row, which has to be in sight when the tree is shown again. */
  resume(node: TreeNode<ResourceEntry>) {
    this.position = undefined;
    this.active.value = node;
  }

  /** Opens the way to a resource, named by the keys from its outermost known place. */
  reveal(path: readonly string[], reached: (node: TreeNode<ResourceEntry>) => void) {
    this.tree.value.reveal(path, (node) => {
      this.resume(node);
      reached(node);
    });
  }

  /** Opens the way to one row of this tree, and never to another row of the same resource. */
  revealWay(way: readonly string[]) {
    this.tree.value.revealWay(way, (node) => this.resume(node));
  }
}

/** What a person has opened and searched for within one selection. */
export interface Navigator {
  readonly query: model.Query;
  readonly levels: LevelView;
  readonly term: Readonly<Ref<string>>;
  readonly matches: Readonly<ShallowRef<LevelView | undefined>>;
  find(term: string): void;
}

/**
 * Searches every permitted record, whatever the section and the scope on the screen. Without a
 * term, and while the results are closed, nothing is read and nothing read before is kept.
 */
export function useResourceSearch(term: Ref<string>, scope: () => Scope | undefined) {
  const { t } = useI18n();
  const open = ref(false);
  const view = shallowRef<LevelView>();
  const drop = () => view.value?.tree.value.dispose();
  watch(
    () => {
      const search = open.value && term.value.trim();
      const within = scope();
      return (
        search &&
        JSON.stringify([
          search,
          within && model.Query.toJson(model.Query.create(present({ ...within }))),
        ])
      );
    },
    (asked) => {
      drop();
      view.value = asked
        ? new LevelView(
            model.Query.create({
              view: model.View.OVERVIEW,
              search: term.value.trim(),
              // The literal address or prefix tells a record from another one of its name.
              columns: ['name', 'description', 'cidr'],
              sort: 'name',
              limit: 25,
              includeContext: true,
              omitHostLocal: true,
            }),
            false,
            () => t('workspace.tree.unavailable'),
            scope(),
          )
        : undefined;
    },
  );
  onScopeDispose(drop);
  return { open, view };
}

/** Selections to which a person can return with their branches still open. */
const KEPT = 4;

/** Keeps the opened branches of the latest selections while the pane is closed or replaced. */
export function useResourceNavigator(query: () => model.Query | undefined) {
  const { t } = useI18n();
  const unavailable = () => t('workspace.tree.unavailable');
  const kept = new Map<string, Navigator>();
  const navigator = shallowRef<Navigator>();

  function start(selection: model.Query): Navigator {
    const term = ref('');
    const matches = shallowRef<LevelView>();
    return {
      query: selection,
      levels: new LevelView(selection, true, unavailable),
      term,
      matches,
      find(entered) {
        if (entered.trim() === term.value.trim()) return;
        term.value = entered;
        matches.value?.tree.value.dispose();
        matches.value = entered.trim()
          ? new LevelView(
              model.Query.create({ ...selection, search: entered.trim(), levelOnly: false }),
              false,
              unavailable,
            )
          : undefined;
      },
    };
  }
  function dispose({ levels, matches }: Navigator) {
    levels.tree.value.dispose();
    matches.value?.tree.value.dispose();
  }
  watch(
    () => {
      const selection = query();
      return selection && JSON.stringify(model.Query.toJson(selection));
    },
    (id) => {
      const selection = query();
      if (id === undefined || !selection) {
        navigator.value = undefined;
        return;
      }
      const next = kept.get(id) ?? start(selection);
      kept.delete(id);
      kept.set(id, next);
      for (const [oldest, abandoned] of kept) {
        if (kept.size <= KEPT) break;
        kept.delete(oldest);
        dispose(abandoned);
      }
      navigator.value = next;
    },
    { immediate: true },
  );
  onScopeDispose(() => {
    for (const abandoned of kept.values()) dispose(abandoned);
  });
  return navigator;
}
