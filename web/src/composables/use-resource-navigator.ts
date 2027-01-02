import { onScopeDispose, ref, shallowRef, triggerRef, watch, type Ref, type ShallowRef } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind as K, call, isAccessFailure, key, model, type AssetRef } from '@/components/api';
import { present } from '@/services/present';
import { ResourceTree, type TreeEntry, type TreeNode } from '@/services/resource-tree';
import { searchText } from '@/services/search-text';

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

  /** A given `scope` leaves the list as it is and only tells which resources are outside. */
  constructor(query: model.Query, expandable: boolean, unavailable: () => string, scope?: Scope) {
    const compared = scope && model.WorkingScope.create(present({ ...scope }));
    const tree = shallowRef(
      new ResourceTree<ResourceEntry>(
        {
          async read(parent, shown, abort) {
            const asked = model.Query.create(
              present({ ...query, focus: parent?.item.target ?? query.focus }),
            );
            const after =
              shown &&
              model.ShownResource.create(
                present({ target: shown.item.target, revision: shown.revision }),
              );
            const browse = model.Browse.create(present({ query: asked, after, scope: compared }));
            const result = await call({ oneofKind: 'browse', browse }, undefined, abort);
            if (result.oneofKind !== 'browsePage') throw Error(unavailable());
            const { items, contexts, more, revision } = result.browsePage;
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
                  outside: !!context?.outsideScope,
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
      const search = open.value && searchText(term.value);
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
              search: searchText(term.value),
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
        const search = searchText(entered);
        if (search === searchText(term.value)) return;
        term.value = entered;
        matches.value?.tree.value.dispose();
        matches.value = search
          ? new LevelView(
              model.Query.create({ ...selection, search, levelOnly: false }),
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
