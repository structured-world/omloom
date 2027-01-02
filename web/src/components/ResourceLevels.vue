<script setup lang="ts">
import type { QVirtualScroll } from 'quasar';
import {
  computed,
  nextTick,
  onBeforeUnmount,
  onMounted,
  ref,
  shallowReactive,
  useId,
  useTemplateRef,
  watch,
} from 'vue';
import { useI18n } from 'vue-i18n';
import {
  ownWords,
  useResourceContext,
  type Distinction,
  type Distinctions,
} from '@/composables/use-resource-context';
import { isBranch, type LevelView, type ResourceEntry } from '@/composables/use-resource-navigator';
import { byPointer } from '@/services/given-focus';
import { nearestPlaces } from '@/services/nearest-places';
import type { TreeNode, TreeRow } from '@/services/resource-tree';
import { withPlace } from '@/services/told-siblings';
import { useLiveInventoryStore } from '@/stores/live-inventory';
import { identityName, input, isAccessFailure, label, requestMessage } from './api';
import { resourceIcon } from './resource-icons';
import { isNumbered } from './resource-place';

/** Rows of a tree, or of its search. Another view needs another instance. */
const props = defineProps<{
  view: LevelView;
  caption: string;
  /** The resource whose contents or details are open. */
  selected: string;
  /** Which of its rows is the current one: a shared resource has a row on each way to it. */
  way?: readonly string[] | undefined;
  /** Matches stand apart from the tree, so each says where it is. */
  matches: boolean;
  /** Matches of every kind from everywhere: each says what it is, and opens its own card. */
  everything?: boolean;
  phone: boolean;
}>();
/** A choice brings along the words by which the person told the resource from its namesakes. */
const emit = defineEmits<{
  browse: [entry: ResourceEntry, words: Distinctions];
  open: [entry: ResourceEntry, words: Distinctions];
}>();
const { t } = useI18n();
const { namesakes } = useResourceContext();
const inventory = useLiveInventoryStore();
const uid = useId();

/** Deeper rows keep this indentation, so their names stay readable. */
const DEEPEST_INDENT = 8;
const rowHeight = computed(() => (props.phone ? 44 : 32) + (props.matches ? 16 : 0));
/** Not a computed value: the tree stays the same object, so its changes would go unnoticed. */
const tree = () => props.view.tree.value;
const list = useTemplateRef<QVirtualScroll>('list');
const area = () => list.value?.$el as HTMLElement | undefined;

/** The part of the list that is on the screen. */
const sight = ref({ top: 0, bottom: 0 });
/** The first resource on the screen, which stays in place when rows above it change. */
let anchor: { node: TreeNode<ResourceEntry>; offset: number } | undefined;
function look() {
  const element = area();
  if (!element) return;
  const { scrollTop, clientHeight } = element;
  sight.value = { top: scrollTop, bottom: scrollTop + clientHeight };
  const first = Math.floor(scrollTop / rowHeight.value);
  const end = Math.ceil((scrollTop + clientHeight) / rowHeight.value);
  anchor = undefined;
  // At the start a person expects to see a new first row.
  if (scrollTop > 0)
    for (const [at, row] of tree().rows(first, end).entries())
      if (row.kind === 'resource') {
        anchor = { node: row.node, offset: scrollTop - (first + at) * rowHeight.value };
        break;
      }
  tree().show(first, end);
}
// A change of order can move the anchor without changing the length of the list.
watch(
  props.view.tree,
  () => {
    const element = area();
    const at = anchor && tree().indexOf(anchor.node);
    if (!element || !anchor || at === undefined) return;
    const top = at * rowHeight.value + anchor.offset;
    if (Math.abs(top - element.scrollTop) >= 1) element.scrollTop = top;
  },
  { flush: 'post' },
);
watch(
  () => inventory.known,
  (revision) => tree().refresh(revision),
  { immediate: true },
);
watch(
  () => inventory.connectionLost,
  (lost) => {
    if (!lost) tree().retry();
  },
);
// The first resize of a returning tree measures the new element at zero.
// Keep the position of the old element until the new one can use it.
onBeforeUnmount(() => {
  const element = area();
  if (element) props.view.rememberPosition(element.scrollTop);
});
onMounted(() => {
  const element = area();
  if (!element) return;
  const { scrollTop, active } = props.view;
  if (scrollTop !== undefined) element.scrollTop = scrollTop;
  else if (active.value) bringIntoView(active.value);
  look();
});

/** The nearest position that shows the whole row, absent when it is on the screen already. */
function positionFor(at: number): number | undefined {
  const element = area();
  if (!element) return undefined;
  const { scrollTop, clientHeight } = element;
  const top = at * rowHeight.value;
  const lowest = top + rowHeight.value - clientHeight;
  // A zoomed page keeps a slightly different position than it was given.
  if (scrollTop - top >= 1) return top;
  return lowest - scrollTop >= 1 ? lowest : undefined;
}
/** Scrolls no further than the row needs, and tells whether it had to. */
function showRow(at: number): boolean {
  const position = positionFor(at);
  if (position === undefined) return false;
  area()!.scrollTop = position;
  return true;
}
/** The first row that is on the screen as a whole. */
const topRow = () => Math.ceil(((area()?.scrollTop ?? 0) - 1) / rowHeight.value);
function bringIntoView(node: TreeNode<ResourceEntry>) {
  const at = tree().indexOf(node);
  if (at !== undefined) showRow(at);
}
watch(
  () => props.view.active.value,
  async (node) => {
    tree().active = node;
    if (!node || !area()) return;
    // The rows of a branch that has just opened have to be there first.
    await nextTick();
    bringIntoView(node);
  },
  { immediate: true },
);
function activate(node: TreeNode<ResourceEntry>) {
  const { view } = props;
  // The same node again is no change to react to, but the wheel may have moved it away.
  if (view.active.value === node) bringIntoView(node);
  else view.active.value = node;
}
const activeRow = computed(() => {
  const node = props.view.active.value;
  const at = node && tree().indexOf(node);
  if (at === undefined) return undefined;
  return { at, id: tree().rows(at, at + 1)[0]?.id };
});
/** No part of the active row is on the screen, so the tree itself has to show the focus. */
const adrift = computed(() => {
  if (!activeRow.value) return true;
  const top = activeRow.value.at * rowHeight.value;
  return top + rowHeight.value <= sight.value.top || top >= sight.value.bottom;
});
/** Resources that have a row in the document; scrolling takes the far ones out of it. */
const drawn = shallowReactive(new Set<string>());
/** Only an existing row may be named as the active one. */
const activeId = computed(() => {
  const id = activeRow.value?.id;
  return id !== undefined && drawn.has(id) ? `${uid}${id}` : undefined;
});
/** Where the keyboard continues after its row has gone. */
let lastRow = 0;
watch(activeRow, (row) => {
  if (row) lastRow = row.at;
});

/** Rows that fit on the screen, less one that stays in sight across a page. */
const pageRows = () => Math.max(1, Math.floor((area()?.clientHeight ?? 0) / rowHeight.value) - 1);

/** Steps to the next resource; a row without one beside the active row is only shown. */
function goTo(from: number, step: 1 | -1) {
  for (let at = from; at >= 0 && at < tree().size; at += step) {
    const [row] = tree().rows(at, at + 1);
    if (row?.kind === 'resource') return activate(row.node);
    showRow(at);
    if (row?.kind === 'waiting') return;
  }
}
/**
 * Jumps to a row, or to the resource nearest to it on the way back. Where a whole screen
 * is still unread no resource is active, and the first one to arrive there becomes it.
 */
function jumpTo(target: number, back: 1 | -1) {
  const reach = pageRows();
  const rows =
    back > 0
      ? tree().rows(target, target + reach + 1)
      : tree()
          .rows(Math.max(0, target - reach), target + 1)
          .reverse();
  const row = rows.find((it) => it.kind === 'resource');
  if (row) return activate(row.node);
  if (!rows.length) return;
  const { view } = props;
  view.active.value = undefined;
  lastRow = target;
  showRow(target);
}
function choose(node: TreeNode<ResourceEntry>) {
  activate(node);
  // The page returns the focus to where it was when the resource was opened.
  area()?.focus({ preventScroll: true });
  const { item, context } = node.entry;
  const { own, owners } = toldApart(node);
  const words = new Map(owners);
  // The branches on the way here have been told from their own neighbours.
  for (let on = tree().parentOf(node); on; on = tree().parentOf(on))
    words.set(on.entry.key, toldApart(on).own);
  words.set(node.entry.key, own);
  if (!props.everything && isBranch(item.kind, context) && !node.repeated)
    emit('browse', node.entry, words);
  else emit('open', node.entry, words);
}
function toggle(node: TreeNode<ResourceEntry>) {
  activate(node);
  // The button has taken the focus, and the keys are read by the tree alone.
  area()?.focus({ preventScroll: true });
  if (node.level) tree().collapse(node);
  else tree().expand(node);
}
/** The last choice here was a click, so Back with a pointer has no place of the keyboard to show. */
let clicked = false;
/** The focus came with a pointer, which shows its place itself. */
const pointed = ref(false);
function click(action: (node: TreeNode<ResourceEntry>) => void, node: TreeNode<ResourceEntry>) {
  clicked = true;
  pointed.value = byPointer();
  tree().abandonReveal();
  action(node);
}
/**
 * Reads again what has failed. The button goes away, so the focus moves to the tree at once;
 * the answer then takes it from nobody. From a failed row it goes to the resource just above.
 * The button for the whole tree keeps what is on the screen: an active row out of sight gives
 * way to the first one in sight, which can still be on its way.
 */
function retry(failed?: number) {
  const { view } = props;
  if (failed) {
    tree().abandonReveal();
    goTo(failed - 1, -1);
  } else if (
    failed === undefined &&
    activeRow.value &&
    positionFor(activeRow.value.at) !== undefined
  ) {
    tree().abandonReveal();
    view.active.value = undefined;
    lastRow = topRow();
  }
  tree().retry();
  area()?.focus({ preventScroll: true });
}
/** The keyboard has moved the mark, so what the row leaves out has to be shown without a pointer. */
const byKeyboard = ref(false);
function press(event: KeyboardEvent) {
  if (event.ctrlKey || event.metaKey || event.altKey || event.target !== area()) return;
  const node = activeRow.value && props.view.active.value;
  const at = activeRow.value?.at ?? Math.min(lastRow, tree().size - 1);
  const page = pageRows();
  /**
   * Opens only what the person sees marked; a row left behind by the wheel comes back first.
   * A key that is still held is the same press, so it does not open the row it brought back.
   */
  const open = () => {
    if (node && !event.repeat && !showRow(at)) choose(node);
  };
  const keys: Record<string, () => void> = {
    ArrowDown: () => goTo(node ? at + 1 : at, 1),
    ArrowUp: () => goTo(node ? at - 1 : at, -1),
    PageDown: () => jumpTo(Math.min(at + page, tree().size - 1), -1),
    PageUp: () => jumpTo(Math.max(at - page, 0), 1),
    Home: () => jumpTo(0, 1),
    End: () => jumpTo(tree().size - 1, -1),
    ArrowRight: () => {
      if (!node?.entry.expandable || node.repeated) return;
      if (!node.level) return tree().expand(node);
      // An open branch has a row of its own right below: its first resource, or what stands
      // for its contents. A step over that one would leave the branch.
      const [first] = tree().rows(at + 1, at + 2);
      if (first?.kind === 'resource') activate(first.node);
      else showRow(at + 1);
    },
    ArrowLeft: () => {
      const parent = node && tree().parentOf(node);
      if (node?.level) tree().collapse(node);
      else if (parent) activate(parent);
    },
    Enter: open,
    ' ': open,
  };
  const action = keys[event.key];
  if (!action) return;
  byKeyboard.value = true;
  pointed.value = clicked = false;
  event.preventDefault();
  // Only an act of the person: the focus that a tree is given on opening leaves its way alone.
  tree().abandonReveal();
  action();
}
/** The active row has no room for all of its words. */
const cut = ref(false);
// Its room changes with the width of the pane, and its words with the rows read so far.
watch(
  [activeId, byKeyboard, sight, props.view.tree],
  () => {
    const row = activeId.value && byKeyboard.value && document.getElementById(activeId.value);
    const words = row ? row.querySelector('.ellipsis') : undefined;
    cut.value = !!words && words.scrollWidth > words.clientWidth;
  },
  { flush: 'post' },
);
/** The window has lost the focus, not the tree: coming back to it is no step of the keyboard. */
let windowLeft = false;
function focused() {
  const returned = windowLeft;
  windowLeft = false;
  const element = area();
  if (!element) return;
  pointed.value = clicked && byPointer();
  byKeyboard.value = !pointed.value && element.matches(':focus-visible');
  const node = props.view.active.value;
  if (!node || !activeRow.value) goTo(topRow(), 1);
  else if (byKeyboard.value && !returned) bringIntoView(node);
}
function blurred() {
  windowLeft = document.activeElement === area();
  byKeyboard.value = false;
}
// The focus can arrive before the first rows, which then take it over.
watch(props.view.tree, () => {
  if (!props.view.active.value && area() && document.activeElement === area()) focused();
});
defineExpose({
  focus: (options?: FocusOptions) => area()?.focus(options),
  /** The focus is on the rows, or on a button in one of them. */
  holdsFocus: () => !!area()?.contains(document.activeElement),
});

/** One row at most is current. Among matches a resource stands only once. */
function isCurrent(node: TreeNode<ResourceEntry>) {
  if (node.entry.key !== props.selected) return false;
  if (props.matches) return true;
  const own = tree().wayTo(node);
  return own.length === props.way?.length && own.every((key, at) => key === props.way?.[at]);
}
const nameOf = ({ item, context }: ResourceEntry) => identityName(item, context?.prefixCidr);
const occupantsOf = ({ context }: ResourceEntry) =>
  (context?.occupants ?? []).map((occupant) => occupant.name || label(occupant.kind)).join(', ');
/** The address or prefix of a record where its name does not say it. */
function cidrOf(entry: ResourceEntry, name: string) {
  const cidr = input(entry.item.fields.find((field) => field.name === 'cidr'));
  return cidr === name ? '' : cidr;
}
const isNamed = ({ item }: ResourceEntry) =>
  !!input(item.fields.find((field) => field.name === 'name'));
type Namesakes = () => ReturnType<typeof namesakes>;
/**
 * Finds the rows of a name. They stand side by side, so one walk serves all of them, and those
 * that share it are remembered in `found`.
 */
function namesakesOf(node: TreeNode<ResourceEntry>, found: Map<ResourceEntry, Namesakes>) {
  const { entry } = node;
  const known = found.get(entry);
  if (known) return known();
  // The order ignores the case of names, so another spelling can stand between two equal ones.
  // Rows without a name follow each other, and the ends of their identities can be equal too.
  const named = isNamed(entry);
  const sorted = nameOf(entry).toLowerCase();
  const run = tree().alike(
    node,
    (other) => isNamed(other) === named && (!named || nameOf(other).toLowerCase() === sorted),
  );
  const names = new Map<string, ResourceEntry[]>();
  for (const one of [entry, ...run]) {
    const same = names.get(nameOf(one));
    if (same) same.push(one);
    else names.set(nameOf(one), [one]);
  }
  for (const entries of names.values()) {
    let result: ReturnType<typeof namesakes> | undefined;
    // Contents of several roots stand on one level, where the place tells them apart first.
    const once = () => (result ??= namesakes(entries, props.matches));
    for (const one of entries) found.set(one, once);
  }
  return found.get(entry)!();
}
/**
 * Where a row is and what tells it from the rows of its name, in full and in the few words
 * that it has room for.
 */
function toldApart(
  node: TreeNode<ResourceEntry>,
  found = new Map<ResourceEntry, Namesakes>(),
): { place: string; own: Distinction; distinction: Distinction; owners: Distinctions } {
  const { owners, told, everywhere } = namesakesOf(node, found);
  const { before, places, ...rest } = told.get(node.entry.key)!;
  const own = ownWords(rest);
  // The holder and what is around it, or more when that is the same for an equal name.
  const unknown = isNumbered(node.entry.item.kind) ? 'spaceUnknown' : 'placeUnknown';
  const place = props.matches
    ? nearestPlaces(places, everywhere, 2).join(' / ') || t(`workspace.tree.${unknown}`)
    : '';
  const distinction = { full: withPlace(before, own.full), brief: withPlace(before, own.brief) };
  return { place, own, distinction, owners };
}
/** The rows with the words they show, prepared once for each. */
function rows(from: number, count: number) {
  const found = new Map<ResourceEntry, Namesakes>();
  return tree()
    .rows(from, from + count)
    .map((row: TreeRow<ResourceEntry>, offset) => {
      if (row.kind !== 'resource') return { ...row, at: from + offset, resource: undefined };
      const { node } = row;
      const { entry } = node;
      const name = nameOf(entry);
      const kind = label(entry.item.kind);
      const cidr = cidrOf(entry, name);
      const occupants = occupantsOf(entry);
      const { place, distinction } = toldApart(node, found);
      const outside = entry.outside ? t('workspace.search.outside') : '';
      const resource = {
        node,
        name,
        occupants,
        distinction: distinction.brief,
        title: [name, distinction.full].filter(Boolean).join(' · '),
        toggled: [name, distinction.full].filter(Boolean).join(', '),
        shortened: distinction.brief !== distinction.full,
        // The end can be cut off. Equal names can stand for one address in two places, so the
        // place comes before it.
        place: props.everything ? [kind, place, cidr].filter(Boolean).join(' · ') : place,
        outside,
        icon: resourceIcon(entry.item.kind),
        openable: entry.expandable && !node.repeated,
        // The tree only draws the kind, so it is said here.
        spoken: [
          name,
          [kind, cidr].filter(Boolean).join(' '),
          occupants,
          distinction.full === kind ? '' : distinction.full,
          place,
          outside,
        ]
          .filter(Boolean)
          .join(', '),
      };
      return { ...row, resource };
    });
}
type Row = ReturnType<typeof rows>[number];
</script>

<template>
  <div class="col column no-wrap">
    <div v-if="tree().failure" class="row items-center no-wrap q-px-sm" role="alert">
      <span class="col text-break">{{ $t('workspace.tree.outdated') }}</span>
      <q-btn
        flat
        dense
        no-caps
        color="primary"
        no-wrap
        :label="$t('workspace.tree.retry')"
        :aria-label="$t('workspace.tree.retryAll')"
        @click="retry()"
      />
    </div>
    <div class="col relative-position">
      <!-- One focused element: a row can leave the screen, and the document, while it is active. -->
      <q-virtual-scroll
        ref="list"
        class="resource-levels absolute-full"
        :class="{ pointed, adrift }"
        role="tree"
        :aria-label="caption"
        :aria-activedescendant="activeId"
        :items-fn="(from: number, count: number) => rows(from, count)"
        :items-size="tree().size"
        :virtual-scroll-item-size="rowHeight"
        :virtual-scroll-slice-ratio-before="0.5"
        :virtual-scroll-slice-ratio-after="0.5"
        :style="{ '--row-height': `${rowHeight}px` }"
        @scroll.passive="look"
        @keydown="press"
        @focus="focused"
        @blur="blurred"
      >
        <template #default="{ item: row }: { item: Row }">
          <div
            v-if="row.kind === 'resource' && row.resource"
            :id="`${uid}${row.id}`"
            :key="row.id"
            role="treeitem"
            class="resource-row row items-center no-wrap"
            :class="{ active: row.id === activeRow?.id }"
            :style="{ '--depth': Math.min(row.depth, DEEPEST_INDENT) }"
            :aria-label="row.resource.spoken"
            :aria-level="row.depth + 1"
            :aria-posinset="row.position"
            :aria-setsize="row.siblings"
            :aria-expanded="row.resource.openable ? !!row.node.level : undefined"
            :aria-current="isCurrent(row.node) ? 'true' : undefined"
            :title="row.resource.title"
            @vue:mounted="drawn.add(row.id)"
            @vue:unmounted="drawn.delete(row.id)"
            @mousedown.prevent="byKeyboard = false"
            @click="click(choose, row.node)"
          >
            <q-btn
              v-if="row.resource.openable"
              flat
              round
              dense
              size="sm"
              tabindex="-1"
              :ripple="false"
              :icon="row.node.level ? 'o_expand_more' : 'o_chevron_right'"
              :aria-label="
                $t(row.node.level ? 'workspace.tree.collapse' : 'workspace.tree.expand', {
                  name: row.resource.toggled,
                })
              "
              @click.stop="click(toggle, row.node)"
            />
            <span v-else-if="!matches" class="resource-row-spacer" />
            <q-icon :name="row.resource.icon" size="18px" class="q-mr-sm" aria-hidden="true" />
            <div class="col ellipsis">
              <span>{{ row.resource.name }}</span>
              <span v-if="row.resource.occupants"> · {{ row.resource.occupants }}</span>
              <small v-if="row.resource.distinction"> · {{ row.resource.distinction }}</small>
              <div
                v-if="matches"
                class="resource-row-place ellipsis"
                :class="{ 'starts-with-kind': everything }"
              >
                {{ row.resource.place }}
              </div>
            </div>
            <q-badge v-if="row.resource.outside" outline color="primary" class="q-ml-sm">{{
              row.resource.outside
            }}</q-badge>
            <q-tooltip
              v-if="
                byKeyboard &&
                row.id === activeRow?.id &&
                (row.resource.shortened || (cut && row.resource.distinction))
              "
              :model-value="true"
              no-parent-event
              anchor="bottom left"
              self="top left"
              :offset="[0, 4]"
              >{{ row.resource.title }}</q-tooltip
            >
          </div>
          <div
            v-else
            :key="row.id"
            role="none"
            class="resource-row row items-center no-wrap"
            :style="{ '--depth': Math.min(row.depth, DEEPEST_INDENT) }"
          >
            <span class="resource-row-spacer" />
            <q-skeleton
              v-if="row.kind === 'waiting'"
              type="text"
              width="60%"
              role="img"
              :aria-label="$t('workspace.tree.loading')"
            />
            <span v-else-if="row.kind === 'empty'" class="text-grey-8">{{
              $t(matches ? 'workspace.tree.noMatch' : 'workspace.tree.empty')
            }}</span>
            <template v-else-if="row.kind === 'failed'">
              <span class="col ellipsis" role="alert" :title="requestMessage(row.error)">{{
                isAccessFailure(row.error) ? requestMessage(row.error) : $t('workspace.tree.failed')
              }}</span>
              <q-btn
                flat
                dense
                no-caps
                no-wrap
                color="primary"
                :label="$t('workspace.tree.retry')"
                :aria-label="
                  row.parent
                    ? $t('workspace.tree.retryOf', { name: nameOf(row.parent.entry) })
                    : $t('workspace.tree.retryAll')
                "
                @click="retry(row.at)"
              />
            </template>
          </div>
        </template>
      </q-virtual-scroll>
      <q-resize-observer @resize="look" />
    </div>
  </div>
</template>
