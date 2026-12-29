<script setup lang="ts">
import { computed, nextTick, ref, shallowRef, toRef, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { enumLabel, key, label, model, RelationKind, type AssetRef } from './api';
import {
  CARD_HEIGHT,
  CARD_WIDTH,
  networkOrder,
  networkPath,
  networkPosition,
  type Point,
} from './network-layout';
import { MAX_NODES, useNetworkNeighborhood } from './network-neighborhood';

const props = defineProps<{
  page: model.Page;
  pins: model.NetworkPin[];
  selected?: AssetRef | undefined;
  root?: AssetRef | undefined;
  table: boolean;
  scope: model.WorkingContext;
  sites: AssetRef[];
  unplaced: boolean;
  visible: boolean;
  loading: boolean;
  name: (item: model.Item) => string;
}>();
const emit = defineEmits<{
  open: [target: AssetRef];
  boundary: [target: AssetRef];
  closeNeighborhood: [];
  showMap: [];
  pin: [pin: model.NetworkPin];
  clear: [];
}>();
const { t } = useI18n();
const selection = { outlined: true, dense: true, emitValue: true, mapOptions: true };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const arrange = ref(false);
const linksOpen = ref(false);
const zoom = ref(1);
const scroll = ref<HTMLElement>();
const stage = ref<HTMLElement>();
const position = ref(new Map<string, number>());
const inspected = shallowRef<AssetRef>();
const scene = ref<HTMLElement>();
const neighborhood = useNetworkNeighborhood(
  toRef(props, 'root'),
  toRef(props, 'scope'),
  toRef(props, 'sites'),
  toRef(props, 'unplaced'),
  toRef(props, 'visible'),
  computed(() => props.page.revision),
  toRef(props, 'pins'),
  inspected,
);
const active = ref('');
const relationKind = ref(0);
const direction = ref(model.NetworkDirection.BOTH);
const activeEntry = computed(() =>
  neighborhood.revalidating.value ? undefined : neighborhood.expansions.value.get(active.value),
);
const filteredExpansions = computed(() =>
  [...neighborhood.expansions.value.values()].filter(
    (entry) => entry.query.kinds.length || entry.query.direction !== model.NetworkDirection.BOTH,
  ),
);
const expandedItems = computed(() =>
  props.root ? neighborhood.projection.value.items : props.page.items,
);
const activeItem = computed(() =>
  expandedItems.value.find((item) => key(item.target) === active.value),
);
let layoutRoot = '';
let returnFocus = false;
watch(
  [() => key(props.root), () => props.visible],
  ([id, visible]) => {
    if (!visible || id === layoutRoot) return;
    layoutRoot = id;
    returnFocus = false;
    active.value = id;
    inspected.value = undefined;
    position.value = new Map();
  },
  { immediate: true },
);
watch(
  () => props.selected,
  (target) => {
    if (target && props.root) {
      active.value = key(target);
      inspected.value = target;
    }
  },
);
watch(
  () => props.visible,
  (visible, wasVisible) => {
    if (!visible && wasVisible && inspected.value) returnFocus = true;
  },
);
watch(
  [() => props.visible, () => props.loading, neighborhood.busy],
  async (_, __, onCleanup) => {
    if (!returnFocus || !props.visible) return;
    if (props.loading || neighborhood.busy.value) {
      // A new focus choice supersedes the deferred return from the inspector.
      const cancelReturn = () => {
        returnFocus = false;
      };
      document.addEventListener('focusin', cancelReturn, { once: true });
      onCleanup(() => document.removeEventListener('focusin', cancelReturn));
      return;
    }
    await nextTick();
    if (!returnFocus || !props.visible || props.loading || neighborhood.busy.value) return;
    const card = scene.value?.querySelector<HTMLButtonElement>(
      `[data-network-node="${CSS.escape(key(inspected.value))}"]`,
    );
    returnFocus = false;
    (card ?? scene.value)?.focus({ preventScroll: true });
  },
  { flush: 'post' },
);
watch(activeEntry, (entry) => {
  if (entry) {
    relationKind.value = entry.query.kinds[0] ?? 0;
    direction.value = entry.query.direction;
  }
});
watch([expandedItems, neighborhood.recovering], ([items, recovering]) => {
  if (
    props.root &&
    !recovering &&
    !neighborhood.revalidating.value &&
    !items.some((item) => key(item.target) === active.value)
  )
    active.value = key(props.root);
});
const relationKinds = [
  RelationKind.MEMBER_OF,
  RelationKind.ON,
  RelationKind.ASSIGNED_TO,
  RelationKind.CONTAINS,
  RelationKind.HAS_PORT,
  RelationKind.CARRIES,
  RelationKind.CONNECTED_TO,
  RelationKind.USES,
];
function relationLabel(kind: number) {
  return enumLabel(RelationKind, kind).replaceAll('_', ' ');
}
const relationOptions = computed(() => [
  { value: 0, label: t('networkTopology.expansion.allRelations') },
  ...relationKinds.map((kind) => ({ value: kind, label: relationLabel(kind) })),
]);
const directionOptions = computed(() =>
  [
    model.NetworkDirection.BOTH,
    model.NetworkDirection.OUTGOING,
    model.NetworkDirection.INCOMING,
  ].map((value) => ({
    value,
    label: t(`networkTopology.expansion.directions.${model.NetworkDirection[value]}`),
  })),
);
function filterLabel({ root, query }: { root: model.Item; query: model.NetworkNeighborhoodQuery }) {
  return t('networkTopology.filters.clear', {
    name: labels.value.get(key(root.target)),
    kinds: query.kinds.map(relationLabel).join(', ') || t('networkTopology.filters.all'),
    direction: t(`networkTopology.filters.directions.${model.NetworkDirection[query.direction]}`),
  });
}
function endLabel(end: model.PhysicalCableEnd) {
  const { oneofKind } = end.attachment;
  return t(
    `networkTopology.cable.${oneofKind === 'loose' || oneofKind === 'connected' ? oneofKind : 'unknown'}`,
  );
}
function expandActive(more = false) {
  const target = activeItem.value?.target ?? props.root;
  if (target)
    void neighborhood.expand(
      target,
      relationKind.value ? [relationKind.value] : [],
      direction.value,
      more,
    );
}
function collapseActive() {
  if (activeItem.value?.target) neighborhood.collapse(activeItem.value.target);
}
const links = computed(() =>
  (props.root ? neighborhood.projection.value.edges : (props.page.topology?.edges ?? [])).map(
    (edge) => ({
      edge,
      from: key(edge.from),
      to: key(edge.to),
    }),
  ),
);
const order = computed(() =>
  networkOrder(
    expandedItems.value.map((item) => key(item.target)),
    links.value,
  ),
);
function place(reset = false) {
  const next = new Map<string, number>();
  // Reserve the previous scene's slots while only the fresh root page is shown.
  // Its cards come first in the map. The count bounds growth across interrupted
  // replays; a slot number may exceed the card limit in a full scene.
  if (!reset && (neighborhood.recovering.value || neighborhood.revalidating.value)) {
    for (const [id, slot] of position.value) {
      if (next.size === MAX_NODES) break;
      next.set(id, slot);
    }
  }
  if (!reset)
    for (const id of order.value) {
      const slot = position.value.get(id);
      if (slot !== undefined && (props.root || slot < order.value.length)) next.set(id, slot);
    }
  const used = new Set(next.values());
  let slot = 0;
  for (const id of order.value) {
    if (next.has(id)) continue;
    while (used.has(slot)) slot++;
    next.set(id, slot++);
  }
  position.value = next;
}
watch(
  [order, neighborhood.recovering],
  ([items, recovering]) => {
    if (!recovering || items.length) place();
  },
  { immediate: true },
);
const pins = computed(() => new Map(props.pins.map((pin) => [key(pin.target), pin])));
const prefixTitles = computed(
  () => new Map(props.page.contexts.map((context) => [key(context.target), context.prefixCidr])),
);
const labels = computed(() => {
  const names = expandedItems.value.map((item) => props.name(item) || t('workspace.table.unnamed'));
  const counts = new Map<string, number>();
  for (const name of names) counts.set(name, (counts.get(name) ?? 0) + 1);
  return new Map(
    expandedItems.value.map((item, index) => {
      const name = names[index]!;
      const caption =
        (counts.get(name) ?? 0) > 1 && item.target
          ? `${name} · ${item.target.assetId.slice(-8)}`
          : name;
      return [key(item.target), caption];
    }),
  );
});
const subjectOptions = computed(() =>
  [...labels.value].map(([value, label]) => ({ value, label })),
);
const nodes = computed(() =>
  expandedItems.value.map((item) => {
    const id = key(item.target);
    const base = networkPosition(position.value.get(id) ?? 0, 4);
    const pin = pins.value.get(id);
    const point = {
      x: pin?.x ?? base.x,
      y: pin?.y ?? base.y,
    };
    return { item, id, point };
  }),
);
const paths = computed(() => {
  const points = new Map(nodes.value.map((node) => [node.id, node.point]));
  const lanes = new Map<string, number>();
  return links.value.flatMap(({ edge, from, to }) => {
    const a = points.get(from);
    const b = points.get(to);
    if (!a || !b) return [];
    const pair = from < to ? `${from}/${to}` : `${to}/${from}`;
    const lane = lanes.get(pair) ?? 0;
    lanes.set(pair, lane + 1);
    const offset = lane % 2 ? -(lane + 1) / 2 : lane / 2;
    return [{ edge, path: networkPath(a, b, from <= to ? offset : -offset) }];
  });
});
const drag = shallowRef<{ id: string; dx: number; dy: number; pointer: number; origin: Point }>();
// Fit signed coordinates into view between gestures. During a drag the same
// origin must position the cards and convert each pointer update.
const offset = computed(
  () =>
    drag.value?.origin ?? {
      x: 8 - Math.min(8, ...nodes.value.map((n) => n.point.x)),
      y: 8 - Math.min(8, ...nodes.value.map((n) => n.point.y)),
    },
);
const width = computed(() =>
  Math.max(260, ...nodes.value.map((n) => n.point.x + offset.value.x + CARD_WIDTH + 40)),
);
const height = computed(() =>
  Math.max(152, ...nodes.value.map((n) => n.point.y + offset.value.y + CARD_HEIGHT + 40)),
);
const minimumZoom = computed(() =>
  Math.min(0.35, (scroll.value?.clientWidth || width.value) / width.value),
);
const highlighted = ref('');
const caption = ref<HTMLElement>();
const linkList = ref<HTMLElement>();
const announcement = ref('');
const activeLink = computed(() =>
  links.value.find((link) => link.edge.relationId === highlighted.value),
);
const linkCaptions = computed(() => {
  const names = new Map<string, string>();
  const groups = new Map<string, string[]>();
  for (const { edge, from, to } of links.value) {
    const text = t('networkTopology.links.caption', {
      from: labels.value.get(from),
      relation: relationLabel(edge.kind),
      to: labels.value.get(to),
    });
    names.set(edge.relationId, text);
    const group = groups.get(text) ?? [];
    group.push(edge.relationId);
    groups.set(text, group);
  }
  for (const [text, ids] of groups)
    if (ids.length > 1) {
      ids.sort().forEach((id, index) =>
        names.set(
          id,
          t('networkTopology.links.duplicate', {
            caption: text,
            position: index + 1,
            count: ids.length,
          }),
        ),
      );
    }
  return names;
});
const pendingEndpoint = ref('');
function jump(id: string) {
  pendingEndpoint.value = id;
  if (props.table) emit('showMap');
}
// Table navigation mounts the scroll container only after the route changes.
watch(
  [pendingEndpoint, scroll, () => props.visible, () => props.table],
  ([id, viewport, visible, table]) => {
    if (!id || !viewport || !visible || table) return;
    pendingEndpoint.value = '';
    const node = nodes.value.find((node) => node.id === id);
    if (!node || !activeLink.value) return;
    const x = (node.point.x + offset.value.x + CARD_WIDTH / 2) * zoom.value;
    const y = (node.point.y + offset.value.y + CARD_HEIGHT / 2) * zoom.value;
    viewport.scrollTo({
      left: Math.max(0, x - viewport.clientWidth / 2),
      top: Math.max(0, y - viewport.clientHeight / 2),
    });
    caption.value?.scrollIntoView({ block: 'nearest' });
    viewport.scrollIntoView({ block: 'nearest' });
  },
  { flush: 'post' },
);
function showLink(id: string) {
  highlighted.value = id;
  announcement.value = '';
  if (activeLink.value) jump(activeLink.value.from);
}
async function clearHighlight() {
  const id = highlighted.value;
  pendingEndpoint.value = '';
  highlighted.value = '';
  await nextTick();
  const row = linkList.value?.querySelector<HTMLElement>(`[data-relation-id="${CSS.escape(id)}"]`);
  (row ?? linkList.value?.querySelector<HTMLElement>('[aria-expanded]'))?.focus();
}
watch([links, neighborhood.busy], ([, busy]) => {
  // A pending read may still return the link. Decide on the completed scene.
  if (!busy && highlighted.value && !activeLink.value) {
    pendingEndpoint.value = '';
    highlighted.value = '';
    announcement.value = t('networkTopology.links.gone');
  }
});
function fit() {
  if (!scroll.value?.clientWidth) return;
  zoom.value = Math.min(1, scroll.value.clientWidth / width.value);
  scroll.value.scrollTo(0, 0);
}
function move(node: (typeof nodes.value)[number], x: number, y: number) {
  if (!node.item.target) return;
  emit('pin', {
    target: node.item.target,
    x: Math.round(Math.max(-4096, Math.min(4096, x))),
    y: Math.round(Math.max(-4096, Math.min(4096, y))),
  });
}
function start(event: PointerEvent, node: (typeof nodes.value)[number]) {
  if (!arrange.value || event.button !== 0 || !stage.value || drag.value) return;
  const rect = stage.value.getBoundingClientRect();
  const origin = offset.value;
  drag.value = {
    id: node.id,
    dx: (event.clientX - rect.left) / zoom.value - origin.x - node.point.x,
    dy: (event.clientY - rect.top) / zoom.value - origin.y - node.point.y,
    pointer: event.pointerId,
    origin,
  };
  (event.currentTarget as HTMLElement).setPointerCapture(event.pointerId);
}
function update(event: PointerEvent, node: (typeof nodes.value)[number]) {
  const active = drag.value;
  if (active?.id !== node.id || active.pointer !== event.pointerId || !stage.value) return;
  const rect = stage.value.getBoundingClientRect();
  move(
    node,
    (event.clientX - rect.left) / zoom.value - active.origin.x - active.dx,
    (event.clientY - rect.top) / zoom.value - active.origin.y - active.dy,
  );
}
function finish(event: PointerEvent) {
  if (drag.value?.pointer === event.pointerId) drag.value = undefined;
}
function moveWithKey(event: KeyboardEvent, node: (typeof nodes.value)[number]) {
  if (!arrange.value) return;
  const delta = { ArrowLeft: [-16, 0], ArrowRight: [16, 0], ArrowUp: [0, -16], ArrowDown: [0, 16] }[
    event.key
  ];
  if (!delta) return;
  event.preventDefault();
  move(node, node.point.x + delta[0]!, node.point.y + delta[1]!);
}
function inspect(target?: AssetRef) {
  if ((!arrange.value || props.table) && target) openDetails(target);
}
function openDetails(target: AssetRef) {
  if (props.root) {
    active.value = key(target);
    inspected.value = target;
  }
  emit('open', target);
}
</script>

<template>
  <section
    ref="scene"
    tabindex="-1"
    class="network-topology"
    :aria-label="$t('networkTopology.region')"
  >
    <div class="network-topology-tools">
      <div class="network-topology-caption">
        <h2>{{ $t(`networkTopology.${root ? 'neighborhood' : 'map'}.title`) }}</h2>
        <p class="text-grey-8 q-mb-none">
          {{ $t(`networkTopology.${root ? 'neighborhood' : 'map'}.hint`) }}
        </p>
      </div>
      <div v-if="nodes.length && !table" class="row items-center q-gutter-sm">
        <q-btn v-bind="secondary" :label="$t('networkTopology.tools.fit')" @click="fit" />
        <q-btn
          outline
          round
          color="primary"
          icon="remove"
          :aria-label="$t('networkTopology.tools.zoomOut')"
          :disable="zoom <= minimumZoom"
          @click="zoom = Math.max(minimumZoom, zoom / 1.2)"
        />
        <q-btn
          outline
          round
          color="primary"
          icon="add"
          :aria-label="$t('networkTopology.tools.zoomIn')"
          :disable="zoom >= 1.8"
          @click="zoom = Math.min(1.8, zoom * 1.2)"
        />
        <q-btn
          v-bind="secondary"
          :outline="!arrange"
          :unelevated="arrange"
          :aria-pressed="arrange"
          :label="$t(arrange ? 'networkTopology.tools.arranged' : 'networkTopology.tools.arrange')"
          @click="arrange = !arrange"
        />
        <q-btn
          v-if="arrange"
          v-bind="inline"
          :label="$t('networkTopology.tools.reset')"
          @click="
            place(true);
            emit('clear');
          "
        />
      </div>
    </div>
    <template v-if="root">
      <div v-show="!neighborhood.revalidating.value" class="network-topology-tools q-pt-none">
        <q-select
          v-model="active"
          v-bind="selection"
          class="network-topology-choice"
          :options="subjectOptions"
          :disable="!subjectOptions.length"
          :display-value="labels.get(active) ?? ''"
          :label="$t('networkTopology.expansion.subject')"
        />
        <q-select
          v-model="relationKind"
          v-bind="selection"
          class="network-topology-choice"
          :options="relationOptions"
          :label="$t('networkTopology.expansion.relation')"
        />
        <q-select
          v-model="direction"
          v-bind="selection"
          class="network-topology-choice"
          :options="directionOptions"
          :label="$t('networkTopology.expansion.direction')"
        />
        <div class="row q-gutter-sm">
          <q-btn
            v-bind="secondary"
            :disable="neighborhood.busy.value || !activeItem"
            :label="$t('networkTopology.expansion.expand')"
            @click="expandActive()"
          />
          <q-btn
            v-bind="inline"
            :disable="!activeEntry"
            :label="$t('networkTopology.expansion.collapse')"
            @click="collapseActive"
          />
          <q-btn
            v-if="activeEntry?.next"
            v-bind="inline"
            :disable="neighborhood.busy.value"
            :label="$t('networkTopology.expansion.more')"
            @click="expandActive(true)"
          />
        </div>
      </div>
      <div class="row q-gutter-sm q-px-sm q-pb-md">
        <q-btn
          v-if="!neighborhood.revalidating.value"
          v-bind="inline"
          icon="refresh"
          :label="$t('networkTopology.neighborhood.refresh')"
          @click="neighborhood.refresh()"
        />
        <q-btn
          v-if="neighborhood.revalidating.value || !neighborhood.busy.value"
          v-bind="inline"
          :label="$t('networkTopology.neighborhood.start')"
          @click="neighborhood.startFromRoot()"
        />
        <q-btn
          v-bind="inline"
          :label="$t('networkTopology.neighborhood.close')"
          @click="emit('closeNeighborhood')"
        />
      </div>
      <p v-if="neighborhood.busy.value" class="text-grey-8 q-px-md" role="status">
        {{ $t('networkTopology.neighborhood.loading') }}
      </p>
      <p v-if="neighborhood.error.value" class="q-px-md" role="status">
        {{ neighborhood.error.value }}
      </p>
    </template>
    <div v-show="!neighborhood.revalidating.value || neighborhood.firstPage.value">
      <div
        v-if="root && !neighborhood.revalidating.value && filteredExpansions.length"
        role="group"
        class="row q-gutter-sm q-px-sm q-pb-md"
        :aria-label="$t('networkTopology.filters.title')"
      >
        <q-btn
          v-for="entry in filteredExpansions"
          :key="key(entry.root.target)"
          v-bind="secondary"
          icon-right="close"
          :disable="neighborhood.busy.value"
          :label="filterLabel(entry)"
          @click="neighborhood.expand(entry.root.target!, [], model.NetworkDirection.BOTH)"
        />
      </div>
      <div v-if="activeEntry?.cableEnds" class="q-px-md q-pb-md">
        <h3>{{ $t('networkTopology.cable.title') }}</h3>
        <p v-if="!activeEntry.cableEnds.ends.length">{{ $t('networkTopology.cable.none') }}</p>
        <q-list v-else bordered separator dense class="network-topology-list rounded-borders">
          <q-item v-for="end in activeEntry.cableEnds.ends" :key="end.key">
            <q-item-section class="text-break">{{ end.name }}</q-item-section>
            <q-item-section side>{{ endLabel(end) }}</q-item-section>
          </q-item>
        </q-list>
        <q-btn
          v-if="activeEntry.cableEnds.more && activeItem?.target"
          v-bind="inline"
          :label="$t('networkTopology.cable.more')"
          @click="openDetails(activeItem.target)"
        />
      </div>
      <div v-if="root && neighborhood.projection.value.boundaries.length" class="q-px-md q-pb-md">
        <h3>{{ $t('networkTopology.boundary.title') }}</h3>
        <q-list bordered separator class="network-topology-list rounded-borders">
          <q-item
            v-for="peer in neighborhood.projection.value.boundaries"
            :key="key(peer.item?.target)"
            class="q-pa-none"
          >
            <q-btn
              v-if="peer.item?.target"
              v-bind="inline"
              align="left"
              class="full-width"
              :label="
                $t('networkTopology.boundary.open', {
                  name: name(peer.item) || label(peer.item.kind),
                })
              "
              @click="emit('boundary', peer.item.target)"
            />
          </q-item>
        </q-list>
      </div>
      <p v-if="arrange && !table" class="text-grey-8 q-px-md">
        {{ $t('networkTopology.tools.hint') }}
      </p>
      <p v-if="!root && page.topology?.moreEdges" class="text-grey-8 q-px-md">
        {{ $t('networkTopology.links.more') }}
      </p>
      <p v-if="announcement" class="q-px-md" role="status">{{ announcement }}</p>
      <div
        v-if="activeLink"
        ref="caption"
        class="network-topology-tools network-link-highlight"
        role="status"
      >
        <strong class="network-topology-caption text-break">{{
          $t('networkTopology.links.selected', {
            caption: linkCaptions.get(activeLink.edge.relationId),
          })
        }}</strong>
        <div class="row q-gutter-sm">
          <q-btn
            v-bind="secondary"
            :label="$t('networkTopology.links.showEnd', { name: labels.get(activeLink.from) })"
            @click="jump(activeLink.from)"
          />
          <q-btn
            v-bind="secondary"
            :label="$t('networkTopology.links.showEnd', { name: labels.get(activeLink.to) })"
            @click="jump(activeLink.to)"
          />
          <q-btn
            v-bind="inline"
            :label="$t('networkTopology.links.clear')"
            @click="clearHighlight"
          />
        </div>
      </div>
      <q-list
        v-if="table && root"
        bordered
        separator
        class="network-topology-list rounded-borders q-mx-md q-mb-md"
        :aria-label="$t('networkTopology.neighborhood.resources')"
      >
        <q-item v-for="node in nodes" :key="node.id" class="q-pl-none">
          <q-item-section
            ><q-btn
              v-bind="inline"
              align="left"
              :data-network-node="node.id"
              :label="labels.get(node.id)"
              @click="inspect(node.item.target!)"
          /></q-item-section>
          <q-item-section side>{{ label(node.item.kind) }}</q-item-section>
        </q-item>
      </q-list>
      <div
        v-if="nodes.length && !table"
        ref="scroll"
        class="network-topology-scroll"
        tabindex="0"
        :aria-label="$t('networkTopology.diagram')"
      >
        <div
          class="network-topology-frame"
          :style="{ width: width * zoom + 'px', height: height * zoom + 'px' }"
        >
          <div
            ref="stage"
            class="network-topology-stage"
            :class="{ arranging: arrange }"
            :style="{ width: width + 'px', height: height + 'px', transform: `scale(${zoom})` }"
          >
            <svg
              aria-hidden="true"
              :width="width"
              :height="height"
              :viewBox="`${-offset.x} ${-offset.y} ${width} ${height}`"
            >
              <path
                v-for="link in paths"
                :key="link.edge.relationId"
                :d="link.path"
                :class="{
                  membership: [RelationKind.ON, RelationKind.MEMBER_OF].includes(link.edge.kind),
                  highlighted: link.edge.relationId === highlighted,
                }"
              />
            </svg>
            <button
              v-for="node in nodes"
              :key="node.id"
              class="network-topology-node"
              :data-network-node="node.id"
              :aria-label="
                $t('networkTopology.card', {
                  name: labels.get(node.id),
                  kind: label(node.item.kind),
                })
              "
              :title="prefixTitles.get(node.id)"
              :style="{
                left: node.point.x + 'px',
                top: node.point.y + 'px',
                translate: `${offset.x}px ${offset.y}px`,
                width: CARD_WIDTH + 'px',
                height: CARD_HEIGHT + 'px',
              }"
              :class="{
                'link-end': activeLink && [activeLink.from, activeLink.to].includes(node.id),
              }"
              :aria-current="node.id === key(selected) ? 'true' : undefined"
              @click="inspect(node.item.target)"
              @pointerdown="start($event, node)"
              @pointermove="update($event, node)"
              @lostpointercapture="finish"
              @keydown="moveWithKey($event, node)"
            >
              <small aria-hidden="true">{{ label(node.item.kind) }}</small>
              <strong>{{ labels.get(node.id) }}</strong>
            </button>
          </div>
        </div>
      </div>
      <div v-if="links.length" ref="linkList">
        <q-expansion-item
          v-model="linksOpen"
          :label="$t(root ? 'networkTopology.links.neighborhood' : 'networkTopology.links.page')"
        >
          <q-list v-if="linksOpen" separator class="network-topology-list">
            <q-item v-for="{ edge } in links" :key="edge.relationId" class="q-pa-none">
              <q-btn
                v-bind="inline"
                align="left"
                class="full-width"
                :data-relation-id="edge.relationId"
                :aria-pressed="edge.relationId === highlighted"
                :label="
                  $t(
                    edge.relationId === highlighted
                      ? 'networkTopology.links.chosen'
                      : 'networkTopology.links.show',
                    { caption: linkCaptions.get(edge.relationId) },
                  )
                "
                @click="showLink(edge.relationId)"
              />
            </q-item>
          </q-list>
        </q-expansion-item>
      </div>
    </div>
  </section>
</template>
