import { computed, onDeactivated, onUnmounted, ref, shallowRef, watch, type Ref } from 'vue';
import { call, isAccessFailure, key, model, requestMessage, type AssetRef } from './api';

const MAX_NODES = 128;
const MAX_LINKS = 256;
const MAX_BYTES = 512 * 1024;
const MAX_EXPANSIONS = 32;

type Expansion = {
  query: model.NetworkNeighborhoodQuery;
  root: model.Item;
  peers: Map<string, model.NetworkNeighbor>;
  edges: Map<string, model.NetworkLink>;
  next?: string;
  bytes: number;
  cableEnds?: model.NetworkCableEnds;
};

export function useNetworkNeighborhood(root: Ref<AssetRef | undefined>, scope: Ref<model.WorkingContext>, sites: Ref<AssetRef[]>, unplaced: Ref<boolean>, visible: Ref<boolean>, revision: Ref<bigint>, pins: Ref<model.NetworkPin[]>, selected: Ref<AssetRef | undefined>) {
  const expansions = shallowRef(new Map<string, Expansion>());
  const retained = shallowRef(new Map<string, model.Item>());
  const rootItem = shallowRef<model.Item>();
  const basis = ref<bigint>();
  const busy = ref(false);
  const error = ref('');
  let request: AbortController | undefined;
  let context = '';

  function cancel() {
    request?.abort();
    request = undefined;
    busy.value = false;
  }

  function collect(entries: Map<string, Expansion>, keep = retained.value) {
    const items = new Map<string, model.Item>();
    const links = new Map<string, model.NetworkLink>();
    const boundaries = new Map<string, model.NetworkNeighbor>();
    if (rootItem.value) items.set(key(rootItem.value.target), rootItem.value);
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
    const { items, links, boundaries } = collect(expansions.value);
    return {
      items: [...items.values()],
      edges: [...links.values()].filter(edge => items.has(key(edge.from)) && items.has(key(edge.to))),
      boundaries: [...boundaries.values()].filter(peer => !items.has(key(peer.item?.target))),
    };
  });
  function reset() {
    cancel();
    expansions.value = new Map();
    retained.value = new Map();
    rootItem.value = undefined;
    basis.value = undefined;
    error.value = '';
  }
  function preservedItems() {
    const old = collect(expansions.value).items;
    const keep = new Map<string, model.Item>();
    for (const id of [key(selected.value), ...pins.value.map(pin => key(pin.target))]) {
      const item = old.get(id);
      if (item) keep.set(id, item);
    }
    return keep;
  }
  async function expand(target: AssetRef, kinds: number[], direction: model.NetworkDirection, more = false) {
    const id = key(target);
    const prior = expansions.value.get(id);
    if (more && !prior?.next) return;
    if (!more && !prior && expansions.value.size >= MAX_EXPANSIONS) {
      error.value = 'Collapse an expansion before opening another.';
      return;
    }
    request?.abort();
    const operation = new AbortController();
    request = operation;
    busy.value = true;
    error.value = '';
    const query = more && prior ? { ...prior.query, cursor: prior.next } : model.NetworkNeighborhoodQuery.create({ root: target, kinds, direction, sites: sites.value, unplaced: unplaced.value });
    try {
      const result = await call({ oneofKind: 'networkNeighborhood', networkNeighborhood: query }, model.WorkingContext.create({ ...scope.value, expected: basis.value }), operation.signal);
      if (request !== operation) return;
      if (result.oneofKind !== 'networkNeighborhood' || !result.networkNeighborhood.root) throw Error('Neighborhood unavailable.');
      const page = result.networkNeighborhood;
      // The independent list may finish while the first expansion is in flight.
      if (page.revision < revision.value || (basis.value !== undefined && basis.value !== page.revision)) {
        reset();
        error.value = 'Inventory changed. Refresh the neighborhood.';
        return;
      }
      const entry: Expansion = {
        query: { ...query, cursor: undefined }, root: page.root!,
        peers: new Map(more ? prior?.peers : undefined), edges: new Map(more ? prior?.edges : undefined),
        next: page.next, bytes: (more ? prior?.bytes ?? 0 : 0) + model.NetworkNeighborhood.toBinary(page).length,
        cableEnds: page.cableEnds,
      };
      for (const peer of page.neighbors) if (peer.item?.target) entry.peers.set(key(peer.item.target), peer);
      for (const edge of page.edges) entry.edges.set(edge.relationId, edge);
      const next = new Map(expansions.value).set(id, entry);
      const keep = preservedItems();
      const collected = collect(next, keep);
      const bytes = [...next.values()].reduce((total, value) => total + value.bytes, 0)
        + [...keep.values()].reduce((total, item) => total + model.Item.toBinary(item).length, 0);
      if (collected.items.size + collected.boundaries.size > MAX_NODES || collected.links.size > MAX_LINKS || bytes > MAX_BYTES) {
        error.value = 'Neighborhood limit reached. Collapse an expansion or choose a narrower relationship type.';
        return;
      }
      if (id === key(root.value)) rootItem.value = page.root;
      basis.value = page.revision;
      retained.value = keep;
      expansions.value = next;
    } catch (failure) {
      if (request !== operation) return;
      if (isAccessFailure(failure) || (failure instanceof Error && 'code' in failure && ['FAILED_PRECONDITION', 'ABORTED'].includes(String(failure.code)))) reset();
      error.value = requestMessage(failure);
    } finally {
      if (request === operation) { busy.value = false; request = undefined; }
    }
  }
  function collapse(target: AssetRef) {
    cancel();
    const next = new Map(expansions.value);
    next.delete(key(target));
    retained.value = preservedItems();
    expansions.value = next;
    error.value = '';
  }
  function refresh() {
    reset();
    if (root.value) void expand(root.value, [], model.NetworkDirection.BOTH);
  }
  watch([root, scope, sites, unplaced, visible, revision], () => {
    if (!visible.value) {
      cancel();
      return;
    }
    const signature = JSON.stringify([key(root.value), scope.value.roots.map(key), key(scope.value.focus), sites.value.map(key), unplaced.value]);
    if (signature !== context || (root.value && basis.value === undefined && !request && !error.value) || (basis.value !== undefined && basis.value < revision.value)) {
      context = signature;
      refresh();
    }
  }, { immediate: true });
  onDeactivated(cancel);
  onUnmounted(cancel);
  return { expansions, projection, busy, error, expand, collapse, refresh };
}
