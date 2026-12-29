import { computed, onDeactivated, onUnmounted, ref, shallowRef, watch, type Ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, isAccessFailure, key, model, requestMessage, type AssetRef } from './api';
import { present } from '@/services/present';

export const MAX_NODES = 128;
const MAX_LINKS = 256;
const MAX_BYTES = 512 * 1024;
const MAX_EXPANSIONS = 32;

type Expansion = {
  query: model.NetworkNeighborhoodQuery;
  root: model.Item;
  peers: Map<string, model.NetworkNeighbor>;
  edges: Map<string, model.NetworkLink>;
  next?: string | undefined;
  bytes: number;
  pages: number;
  cableEnds?: model.NetworkCableEnds | undefined;
};
type ReplayQuery = readonly [
  id: string,
  query: model.NetworkNeighborhoodQuery,
  pages: number,
  expanded: boolean,
];

function isRevisionConflict(failure: unknown) {
  return (
    failure instanceof Error &&
    'code' in failure &&
    ['FAILED_PRECONDITION', 'ABORTED'].includes(String(failure.code))
  );
}
// Only a refusal or a newer revision says anything about the recorded resource.
// Any other failed call, such as one to a busy host, leaves the choice to retry.
function isRetryableReadFailure(failure: unknown) {
  return (
    failure instanceof Error &&
    'code' in failure &&
    !isAccessFailure(failure) &&
    !isRevisionConflict(failure)
  );
}

function appendPage(
  query: model.NetworkNeighborhoodQuery,
  page: model.NetworkNeighborhood,
  prior?: Expansion,
): Expansion {
  const entry: Expansion = {
    query: present({ ...query, cursor: undefined }),
    root: page.root!,
    peers: new Map(prior?.peers),
    edges: new Map(prior?.edges),
    next: page.next,
    bytes: (prior?.bytes ?? 0) + model.NetworkNeighborhood.toBinary(page).length,
    pages: (prior?.pages ?? 0) + 1,
    cableEnds: page.cableEnds,
  };
  for (const peer of page.neighbors)
    if (peer.item?.target) entry.peers.set(key(peer.item.target), peer);
  for (const edge of page.edges) entry.edges.set(edge.relationId, edge);
  return entry;
}

function fits(
  entries: Map<string, Expansion>,
  items: number,
  links: number,
  keep: Map<string, model.Item>,
  root?: model.Item,
  reservedBytes = 0,
) {
  // An expanded root is already included in its serialized page.
  const rootBytes = root && !entries.has(key(root.target)) ? model.Item.toBinary(root).length : 0;
  const bytes =
    [...entries.values()].reduce((total, entry) => total + entry.bytes, reservedBytes) +
    [...keep.values()].reduce((total, item) => total + model.Item.toBinary(item).length, rootBytes);
  return items <= MAX_NODES && links <= MAX_LINKS && bytes <= MAX_BYTES;
}

export function useNetworkNeighborhood(
  root: Ref<AssetRef | undefined>,
  scope: Ref<model.WorkingContext>,
  sites: Ref<AssetRef[]>,
  unplaced: Ref<boolean>,
  visible: Ref<boolean>,
  revision: Ref<bigint>,
  pins: Ref<model.NetworkPin[]>,
  selected: Ref<AssetRef | undefined>,
) {
  const { t } = useI18n();
  const expansions = shallowRef(new Map<string, Expansion>());
  const retained = shallowRef(new Map<string, model.Item>());
  const rootItem = shallowRef<model.Item>();
  const firstPage = shallowRef<Expansion>();
  const basis = ref<bigint>();
  const busy = ref(false);
  const revalidating = ref(false);
  const error = ref('');
  let request: AbortController | undefined;
  let context = '';
  const pendingReplay = shallowRef<ReplayQuery[]>();
  const recovering = computed(() => pendingReplay.value !== undefined);

  function cancel() {
    firstPage.value = undefined;
    request?.abort();
    request = undefined;
    busy.value = false;
    revalidating.value = false;
  }

  function collect(
    entries: Map<string, Expansion>,
    keep = retained.value,
    selectedRoot = rootItem.value,
  ) {
    const items = new Map<string, model.Item>();
    const links = new Map<string, model.NetworkLink>();
    const boundaries = new Map<string, model.NetworkNeighbor>();
    if (selectedRoot) items.set(key(selectedRoot.target), selectedRoot);
    for (const [id, item] of keep) items.set(id, item);
    for (const entry of entries.values()) {
      items.set(key(entry.root.target), entry.root);
      for (const [id, peer] of entry.peers) {
        if (!peer.item) continue;
        if (peer.outsideScope) boundaries.set(id, peer);
        else items.set(id, peer.item);
      }
      for (const [id, edge] of entry.edges) links.set(id, edge);
    }
    return { items, links, boundaries };
  }
  const projection = computed(() => {
    const { items, links, boundaries } = firstPage.value
      ? collect(
          new Map([[key(firstPage.value.root.target), firstPage.value]]),
          new Map(),
          firstPage.value.root,
        )
      : collect(expansions.value);
    return {
      items: [...items.values()],
      edges: [...links.values()].filter(
        (edge) => items.has(key(edge.from)) && items.has(key(edge.to)),
      ),
      boundaries: [...boundaries.values()].filter((peer) => !items.has(key(peer.item?.target))),
    };
  });
  function reset(replay?: ReplayQuery[]) {
    cancel();
    pendingReplay.value = replay;
    expansions.value = new Map();
    retained.value = new Map();
    rootItem.value = undefined;
    basis.value = undefined;
    error.value = '';
  }
  function preservedItems() {
    const old = collect(expansions.value).items;
    const keep = new Map<string, model.Item>();
    for (const id of [key(selected.value), ...pins.value.map((pin) => key(pin.target))]) {
      if (id === key(root.value)) continue;
      const item = old.get(id);
      if (item) keep.set(id, item);
    }
    return keep;
  }
  // Another page continues an earlier choice. Record it in the interrupted plan
  // and finish the recovery once the scene holds everything the plan asks for.
  function continuedReplay(
    id: string,
    entry: Expansion,
    entries: Map<string, Expansion>,
    items: Map<string, model.Item>,
  ) {
    const plan = pendingReplay.value?.map((planned): ReplayQuery => {
      const [plannedId, query, pages, expanded] = planned;
      if (plannedId !== id || (!expanded && id !== key(root.value))) return planned;
      const same = model.NetworkNeighborhoodQuery.equals(query, entry.query);
      return [id, entry.query, same ? Math.max(pages, entry.pages) : entry.pages, true];
    });
    const restored = plan?.every(([plannedId, , pages, expanded]) => {
      const loaded = entries.get(plannedId);
      return expanded ? loaded && (loaded.pages >= pages || !loaded.next) : items.has(plannedId);
    });
    return restored ? undefined : plan;
  }
  async function expand(
    target: AssetRef,
    kinds: number[],
    direction: model.NetworkDirection,
    more = false,
    recoveringRoot = false,
  ) {
    const id = key(target);
    const prior = expansions.value.get(id);
    if (more && !prior?.next) return;
    if (!more && !prior && expansions.value.size >= MAX_EXPANSIONS) {
      error.value = t('networkTopology.errors.expansions');
      return;
    }
    request?.abort();
    const operation = new AbortController();
    request = operation;
    busy.value = true;
    error.value = '';
    const query =
      more && prior
        ? present({ ...prior.query, cursor: prior.next })
        : model.NetworkNeighborhoodQuery.create({
            root: target,
            kinds,
            direction,
            sites: sites.value,
            unplaced: unplaced.value,
          });
    try {
      const result = await call(
        { oneofKind: 'networkNeighborhood', networkNeighborhood: query },
        model.WorkingContext.create(present({ ...scope.value, expected: basis.value })),
        operation.signal,
      );
      if (request !== operation) return;
      if (result.oneofKind !== 'networkNeighborhood' || !result.networkNeighborhood.root)
        throw Error(t('networkTopology.errors.unavailable'));
      const page = result.networkNeighborhood;
      // The independent list may finish while the first expansion is in flight.
      if (
        page.revision < revision.value ||
        (basis.value !== undefined && basis.value !== page.revision)
      ) {
        reset(recoveringRoot || more ? pendingReplay.value : undefined);
        error.value = t('networkTopology.errors.changed');
        return;
      }
      const entry = appendPage(query, page, more ? prior : undefined);
      const next = new Map(expansions.value).set(id, entry);
      const keep = preservedItems();
      const collected = collect(next, keep);
      if (
        !fits(
          next,
          collected.items.size + collected.boundaries.size,
          collected.links.size,
          keep,
          rootItem.value,
        )
      ) {
        error.value = t('networkTopology.errors.limit');
        return;
      }
      if (id === key(root.value)) rootItem.value = page.root;
      basis.value = page.revision;
      retained.value = keep;
      expansions.value = next;
      // Only the request that published this page may change recovery state.
      if (recoveringRoot) error.value = t('networkTopology.errors.restore');
      else
        pendingReplay.value = more ? continuedReplay(id, entry, next, collected.items) : undefined;
    } catch (failure) {
      if (request !== operation) return;
      if (isAccessFailure(failure)) reset();
      else if (isRevisionConflict(failure))
        reset(recoveringRoot || more ? pendingReplay.value : undefined);
      error.value = requestMessage(failure);
    } finally {
      if (request === operation) {
        busy.value = false;
        request = undefined;
      }
    }
  }
  function collapse(target: AssetRef) {
    cancel();
    pendingReplay.value = undefined;
    const next = new Map(expansions.value);
    next.delete(key(target));
    retained.value = preservedItems();
    expansions.value = next;
    error.value = '';
  }
  // Recheck the current choices, including those an interrupted refresh still owes.
  function refresh() {
    if (pendingReplay.value || basis.value !== undefined) void revalidate(pendingReplay.value);
    else startFromRoot();
  }
  function startFromRoot() {
    reset();
    if (root.value) void expand(root.value, [], model.NetworkDirection.BOTH);
  }
  // Reopen the same bounded expansion queries at one fresh revision. Never reuse
  // an old continuation or a label from the earlier authorization snapshot.
  async function revalidate(retry?: ReplayQuery[]) {
    const subject = root.value;
    if (!subject) return;
    cancel();
    const operation = new AbortController();
    request = operation;
    busy.value = true;
    error.value = '';
    const old = expansions.value;
    revalidating.value = true;
    const next = new Map<string, Expansion>();
    const keep = new Map<string, model.Item>();
    let freshRoot: model.Item | undefined;
    let expected: bigint | undefined;
    const rootId = key(subject);
    const rootQuery =
      old.get(rootId)?.query ??
      model.NetworkNeighborhoodQuery.create({
        root: subject,
        sites: sites.value,
        unplaced: unplaced.value,
      });
    // A card inspected after expansion may lose its page on replay. Keep only
    // its identity for a scoped read if the refreshed pages omit it.
    const targets = new Map<string, AssetRef | undefined>();
    const oldCards = collect(old).items;
    if (selected.value) targets.set(key(selected.value), selected.value);
    for (const pin of pins.value) {
      const id = key(pin.target);
      if (oldCards.has(id)) targets.set(id, pin.target);
    }
    for (const [id, item] of retained.value) targets.set(id, item.target);
    // A retry also owes the cards that the interrupted replay could not restore.
    for (const [id, query, , expanded] of retry ?? []) if (!expanded) targets.set(id, query.root);
    targets.delete(rootId);
    // An expanded card needs this read too: its expansion may fail or not fit.
    // Current choices come first when cards owed by earlier retries exceed the scene.
    const retainedQueries = [...targets]
      .slice(0, MAX_NODES - 1)
      .map(([id, target]): ReplayQuery => [
        id,
        model.NetworkNeighborhoodQuery.create(
          present({
            root: target,
            sites: sites.value,
            unplaced: unplaced.value,
          }),
        ),
        1,
        false,
      ]);
    const reservedCards = new Map(
      retainedQueries.map(([id]) => {
        const item = oldCards.get(id);
        return [id, item ? model.Item.toBinary(item).length : 0];
      }),
    );
    const planned: ReplayQuery[] = retry?.filter(
      ([id, , , expanded]) => id === rootId || expanded,
    ) ?? [
      [rootId, rootQuery, old.get(rootId)?.pages ?? 1, old.has(rootId)] as const,
      ...[...old]
        .filter(([id]) => id !== rootId)
        .map(([id, entry]) => [id, entry.query, entry.pages, true] as const),
    ];
    // Card reads follow the expansions, which usually make them unnecessary.
    const queries = [...planned, ...retainedQueries];
    // Leaving the map cancels this read. The plan lets it resume on return, so
    // the earlier scene is not presented as rechecked.
    pendingReplay.value = queries;
    const refused = new Set<string>();
    const unavailable = new Set<ReplayQuery>();
    let revisionChanged = false;
    try {
      for (const planned of queries) {
        const [id, query, pages, expanded] = planned;
        // A refused expansion settles its own card too: both read the same resource.
        if (
          id !== rootId &&
          !expanded &&
          (refused.has(id) || collect(next, keep, freshRoot).items.has(id))
        )
          continue;
        let entry: Expansion | undefined;
        for (let index = 0; index < pages; index++) {
          const current = present({ ...query, cursor: entry?.next });
          let reply;
          try {
            reply = await call(
              { oneofKind: 'networkNeighborhood', networkNeighborhood: current },
              model.WorkingContext.create(present({ ...scope.value, expected })),
              operation.signal,
            );
          } catch (failure) {
            if (request !== operation) return;
            revisionChanged = isRevisionConflict(failure);
            const retryable = isRetryableReadFailure(failure);
            if (id === rootId ? !entry || !retryable : !isAccessFailure(failure) && !retryable)
              throw failure;
            if (retryable) unavailable.add(planned);
            else refused.add(id);
            // Retryable continuation failures leave already authorized pages usable.
            if (!retryable || !entry) {
              next.delete(id);
              keep.delete(id);
            }
            error.value = requestMessage(failure);
            break;
          }
          if (request !== operation) return;
          if (reply.oneofKind !== 'networkNeighborhood' || !reply.networkNeighborhood.root)
            throw Error(t('networkTopology.errors.unavailable'));
          const page = reply.networkNeighborhood;
          if (
            page.revision < revision.value ||
            (expected !== undefined && expected !== page.revision)
          ) {
            revisionChanged = true;
            throw Error(t('networkTopology.errors.changed'));
          }
          expected = page.revision;
          const candidate = appendPage(query, page, entry);
          const candidateRoot = id === rootId ? candidate.root : freshRoot;
          if (expanded) next.set(id, candidate);
          else if (id !== rootId) keep.set(id, candidate.root);
          const collected = collect(next, keep, candidateRoot);
          let reserved = 0;
          let reservedBytes = 0;
          // Growth must leave room for the cards read after the expansions. The
          // first root page is exempt: without it there is no scene to keep.
          if (expanded && freshRoot)
            for (const [cardId, bytes] of reservedCards) {
              if (collected.items.has(cardId)) continue;
              reserved++;
              reservedBytes += bytes;
            }
          if (
            !fits(
              next,
              collected.items.size + collected.boundaries.size + reserved,
              collected.links.size,
              keep,
              candidateRoot,
              reservedBytes,
            )
          ) {
            const message = t('networkTopology.errors.limit');
            // Roll back only the oversized candidate. Previously accepted pages
            // retain the same revision and stay inside all scene limits.
            if (!freshRoot) throw Error(message);
            if (expanded && entry) next.set(id, entry);
            else next.delete(id);
            if (!expanded && id !== rootId) keep.delete(id);
            error.value = message;
            break;
          }
          entry = candidate;
          if (id === rootId && !freshRoot) firstPage.value = candidate;
          freshRoot = candidateRoot;
          if (!entry.next) break;
        }
      }
      expansions.value = next;
      retained.value = keep;
      rootItem.value = freshRoot;
      basis.value = expected;
      // The next refresh retries temporarily unavailable branches with the rest.
      // Cards already read are retained by the scene. A refusal settles its
      // resource even when an earlier read of it was only unavailable.
      const unsettled = queries.filter(([id]) => !refused.has(id));
      pendingReplay.value = unsettled.some((planned) => unavailable.has(planned))
        ? unsettled.filter(
            (planned) => unavailable.has(planned) || planned[3] || planned[0] === rootId,
          )
        : undefined;
    } catch (failure) {
      if (request !== operation) return;
      // Only bounded query intent survives an interrupted read, without stale
      // results or cursors. A refused root discards that intent as well.
      reset(
        revisionChanged || isRetryableReadFailure(failure)
          ? queries.filter(([id]) => !refused.has(id))
          : undefined,
      );
      if (revisionChanged && freshRoot) {
        // A later page conflicted. Fetch only the root at a fresh revision,
        // keeping the original queries for an explicit full replay.
        await expand(subject, [], model.NetworkDirection.BOTH, false, true);
      } else {
        error.value = requestMessage(failure);
      }
    } finally {
      if (request === operation) {
        firstPage.value = undefined;
        busy.value = false;
        revalidating.value = false;
        request = undefined;
      }
    }
  }
  watch(
    [root, scope, sites, unplaced, visible, revision],
    (_, previous) => {
      if (!visible.value) {
        cancel();
        return;
      }
      const signature = JSON.stringify([
        key(root.value),
        scope.value.roots.map(key),
        key(scope.value.focus),
        sites.value.map(key),
        unplaced.value,
      ]);
      if (signature !== context) {
        // Choices made for another root or scope do not carry over.
        context = signature;
        startFromRoot();
      } else if (root.value && basis.value === undefined && !request && !error.value) {
        refresh();
      } else if (
        pendingReplay.value
          ? !request || (previous[5] !== undefined && revision.value > previous[5])
          : basis.value !== undefined && basis.value < revision.value
      ) {
        // Resume an interrupted read on return, or supersede it on newer inventory.
        refresh();
      }
    },
    { immediate: true },
  );
  onDeactivated(cancel);
  onUnmounted(cancel);
  return {
    expansions,
    projection,
    firstPage,
    busy,
    revalidating,
    recovering,
    error,
    expand,
    collapse,
    refresh,
    startFromRoot,
  };
}
