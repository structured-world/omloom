<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  ownerDistinctions,
  ownWords,
  useResourceContext,
  withoutIdentity,
  type Distinction,
} from '@/composables/use-resource-context';
import { identityEnds, isIdentityEnd, speakApart, tellApart } from '@/services/told-apart';
import { tellSiblings, withPlace, type Told } from '@/services/told-siblings';
import InventoryResource from './InventoryResource.vue';
import {
  AssetKind as K,
  display,
  identityName,
  key,
  label,
  resourceName,
  type AssetRef,
  type model,
} from './api';
import { isAddressed, showsPlace } from './resource-place';

/** Each row carries its exact identity, so the page can return the focus to it. */
const props = defineProps<{
  items: model.Item[];
  contexts: Map<string, model.ItemContext>;
  columns: { id: string; name: string }[];
  sort: string;
  descending: boolean;
  loading: boolean;
  /** No list has arrived yet, so there is nothing to keep on the screen. */
  pending: boolean;
  /** The resource whose details are open. */
  opened: string;
  /** Rows follow their owners, or the responsible party of a workload. */
  grouping: 'owner' | 'party' | 'none';
  /** Workloads whose container changes wait; undefined while the check is not offered. */
  recreation?: { changed: Set<string>; incomplete: boolean } | undefined;
  phone: boolean;
}>();
const emit = defineEmits<{
  /** A row brings along what has told it from another row, for the way to it. */
  open: [target: AssetRef | undefined, words?: Distinction | undefined];
  owner: [party: model.PartyRef];
  recreation: [target: AssetRef];
  sort: [field: string, descending: boolean];
}>();
const selected = defineModel<string[]>('selected', { required: true });
/** On a phone the choice of resources is entered explicitly. */
const selecting = defineModel<boolean>('selecting', { required: true });
const { t } = useI18n();
const { contextPath, knownAddresses, ownerCaption } = useResourceContext();

type Heading = { title: string; owner: AssetRef | undefined; words?: Distinction };
type Row = {
  id: string;
  item: model.Item;
  context: model.ItemContext | undefined;
  /** Where it is, in as many words as tell it from the others on this page. */
  place: string;
  /** What the screen calls it: its name, else its CIDR, else the words for a missing name. */
  title: string;
  /** Its name for the controls that act on it. */
  spoken: string;
  /** The name of the button that opens it: the title and what tells it from the others here. */
  opener: string;
  /**
   * What tells it from another of its title, for the way to the row, which shows the place
   * itself and nothing unseen here.
   */
  words: Distinction | undefined;
  /** What the eye needs beside the title, where the row on a phone looks like another. */
  mark: string;
  /** The end of its identity, long enough to differ from the others on this page. */
  identity: string;
  heading?: Heading;
};
const rows = computed(() => {
  const groups = new Map<string, Row[]>();
  const all = [...props.contexts.values()];
  const distinctions = ownerDistinctions(all);
  const listed = props.items.map((item) => {
    const id = key(item.target);
    const context = props.contexts.get(id);
    const cidr = context?.prefixCidr;
    return {
      id,
      item,
      context,
      assetId: item.target?.assetId ?? '',
      words: contextPath(context, all, distinctions),
      name: identityName(item, cidr),
      title: resourceName(item, cidr) || t('workspace.table.unnamed'),
      address: isAddressed(item.kind) ? knownAddresses(item, context) : '',
    };
  });
  type Listed = (typeof listed)[number];
  // Rows are twins by the title on the screen, whether it is a name or what stands for it.
  const twins = (one: Listed, other: Listed) => one.title === other.title;
  const described = props.columns.some(({ id }) => id === 'description');
  const titles = new Map<string, Listed[]>();
  for (const one of listed) {
    const same = titles.get(one.title);
    if (same) same.push(one);
    else titles.set(one.title, [one]);
  }
  // As in the tree: by the place, the kind or the description, and only then by the identity.
  const toldRows = new Map<string, Told>();
  for (const same of titles.values()) {
    const siblings = same.map(({ id, item, assetId, words }) => ({
      id,
      assetId,
      kind: label(item.kind),
      // Words that are not on the screen would tell the person nothing.
      description: described ? value(item, 'description') : '',
      mark: '',
      places: words ? [words] : [],
    }));
    for (const [{ id }, told] of tellSiblings(siblings, false)) toldRows.set(id, told);
  }
  const openers = listed.map(({ id, assetId, title }) => {
    const told = toldRows.get(id);
    const distinction = told ? withPlace(told.before, told.words) : '';
    return { assetId, name: [title, distinction].filter(Boolean).join(', ') };
  });
  const spokenOpeners = speakApart(openers);
  // A record without a name is chosen by a label that has the end of its identity already.
  const spokenNames = speakApart(
    listed.map(({ assetId, name, title }, at) => ({
      assetId,
      name: name === title ? (openers[at]?.name ?? name) : name,
    })),
  );
  // The kind, the addresses and the other columns on the screen already tell some rows
  // apart. An address that is not known can still be the same one.
  const looksLike = (one: Listed, other: Listed, except = 'name') =>
    twins(one, other) &&
    one.item.kind === other.item.kind &&
    !(one.address && other.address && one.address !== other.address) &&
    props.columns.every(
      ({ id: column }) =>
        column === 'name' ||
        column === except ||
        value(one.item, column) === value(other.item, column),
    );
  const seenMarks = tellApart(listed, (one, other) => looksLike(one, other));
  const nameless = !props.columns.some(({ id }) => id === 'name');
  const identities = identityEnds(listed.map(({ assetId }) => assetId));
  for (const [at, one] of listed.entries()) {
    const { id, item, context, assetId, words: place, name, title } = one;
    const identity = identities[at] ?? '';
    const told = toldRows.get(id) ?? { before: '', words: '', beside: [] };
    const byIdentity = isIdentityEnd(assetId, told.words);
    const opener = spokenOpeners[at] ?? title;
    const spoken = spokenNames[at] ?? name;
    const seen = seenMarks[at];
    const placeShown = props.grouping === 'owner' || showsPlace(item.kind);
    let mark = !seen || (seen.by === 'words' && placeShown) ? '' : seen.words;
    // A missing description, or one that reads like an identity, does not say which row it is.
    if (
      byIdentity &&
      (mark || listed.some((other) => other !== one && looksLike(one, other, 'description')))
    )
      mark = told.words;
    // The way repeats only what the person could see here. A desktop has a column of identities.
    const unseen = props.phone && !nameless && !isIdentityEnd(assetId, mark);
    const own = told.words && !(unseen && byIdentity) ? ownWords(told) : undefined;
    const words = unseen ? withoutIdentity(own) : own;
    const marks = { spoken, opener, words, mark, identity };
    const row: Row = { id, item, context, place, title, ...marks };
    let group = 'local';
    let heading: Heading | undefined;
    if (props.grouping === 'party' && item.kind === K.WORKLOAD) {
      const party = context?.responsibility?.party;
      heading = { title: ownerCaption(context), owner: undefined };
      group = party ? `party:${JSON.stringify([party.issuer, party.subject])}` : heading.title;
    } else if (props.grouping !== 'none') {
      const owner = context?.owners.at(-1)?.target;
      const told = distinctions.get(key(owner));
      const marked = isIdentityEnd(owner?.assetId ?? '', told?.full ?? '');
      heading = { title: place, owner, words: told && marked ? told : withoutIdentity(told) };
      group =
        [...(context?.owners ?? []), ...(context?.alternativeOwners ?? [])]
          .map((owner) => key(owner.target))
          .join('/') || 'roots';
    }
    const members = groups.get(group);
    if (members) members.push(row);
    else groups.set(group, [heading?.title ? { ...row, heading } : row]);
  }
  return [...groups.values()].flat();
});
const tableColumns = computed(() =>
  ['select', 'kind', ...props.columns.map((column) => column.id), 'identity'].map((name) => ({
    name,
    label: name,
    field: name,
  })),
);

const pageSelected = computed({
  get: () =>
    props.items.length > 0 &&
    props.items.every((item) => selected.value.includes(key(item.target))),
  set: (chosen) => {
    const visible = props.items.flatMap((item) => (item.target ? [key(item.target)] : []));
    selected.value = chosen
      ? [...new Set([...selected.value, ...visible])]
      : selected.value.filter((id) => !visible.includes(id));
  },
});
const choosing = computed(() => selecting.value || selected.value.length > 0);
function toggleChoosing() {
  if (choosing.value) {
    selecting.value = false;
    selected.value = [];
  } else selecting.value = true;
}

const ORDERS = [
  { value: 'name:asc', label: 'nameUp' },
  { value: 'name:desc', label: 'nameDown' },
  { value: 'kind:asc', label: 'kindUp' },
  { value: 'kind:desc', label: 'kindDown' },
] as const;
const orders = computed(() =>
  ORDERS.map((order) => ({
    value: order.value,
    label: t(`workspace.table.sorting.${order.label}`),
  })),
);
const order = computed({
  get: () => `${props.sort}:${props.descending ? 'desc' : 'asc'}`,
  set: (value) => {
    const [field = 'name', direction] = value.split(':');
    emit('sort', field, direction === 'desc');
  },
});
/** A repeated choice of the sorted column reverses it. */
function sortBy(field: string) {
  emit('sort', field, props.sort === field && !props.descending);
}
function direction(field: string) {
  if (props.sort !== field) return undefined;
  return props.descending ? 'descending' : 'ascending';
}
function sortIcon(field: string) {
  if (props.sort !== field) return undefined;
  return props.descending ? 'o_arrow_downward' : 'o_arrow_upward';
}

function value(item: model.Item, column: string) {
  return display(item.fields.find((field) => field.name === column));
}
function recreationOf(item: model.Item) {
  if (item.kind !== K.WORKLOAD || !props.recreation) return undefined;
  if (props.recreation.changed.has(key(item.target))) return 'changed';
  return props.recreation.incomplete ? 'unchecked' : undefined;
}
</script>

<template>
  <div :class="{ selecting: choosing }">
    <div v-if="phone && items.length" class="row items-center q-col-gutter-sm q-pa-sm">
      <div>
        <q-btn
          outline
          rounded
          no-caps
          color="primary"
          :aria-pressed="choosing"
          :label="$t(choosing ? 'workspace.table.cancelSelection' : 'workspace.table.select')"
          @click="toggleChoosing"
        />
      </div>
      <div v-if="choosing">
        <q-checkbox
          v-model="pageSelected"
          :disable="loading"
          :label="$t('workspace.table.selectPageShort')"
          :aria-label="$t('workspace.table.selectPhonePage')"
        />
      </div>
      <div :class="choosing ? 'col-12' : 'col'">
        <q-select
          v-model="order"
          outlined
          dense
          emit-value
          map-options
          :label="$t('workspace.table.sort')"
          :options="orders"
        />
      </div>
    </div>

    <q-list v-if="pending" aria-hidden="true" separator>
      <q-item v-for="index in 4" :key="index">
        <q-item-section
          ><q-skeleton type="text" width="30%" /><q-skeleton type="text" width="60%"
        /></q-item-section>
      </q-item>
    </q-list>

    <q-list v-if="phone" separator>
      <template
        v-for="{
          id,
          item,
          context,
          place,
          title,
          spoken,
          opener,
          words,
          mark,
          identity,
          heading,
        } in rows"
        :key="id"
      >
        <q-item v-if="heading" class="context-group">
          <q-item-section class="items-start">
            <q-btn
              v-if="heading.owner"
              flat
              dense
              no-caps
              align="left"
              class="resource-action"
              color="primary"
              :label="heading.title"
              :aria-label="$t('workspace.table.openOwner', { name: heading.title })"
              @click="emit('open', heading.owner, heading.words)"
            />
            <strong v-else>{{ heading.title }}</strong>
            <q-item-label caption>{{ $t('workspace.table.onPage') }}</q-item-label>
          </q-item-section>
        </q-item>
        <q-item :active="id === opened" :data-resource="id">
          <q-item-section v-if="choosing" side top>
            <q-checkbox
              v-model="selected"
              :val="id"
              :disable="loading"
              :aria-label="$t('workspace.table.selectOne', { name: spoken })"
            />
          </q-item-section>
          <q-item-section class="items-start text-break">
            <!-- A kind is plain text, not the live status that a badge announces. -->
            <q-badge class="kind-tag" role="presentation">{{ label(item.kind) }}</q-badge>
            <template v-for="column in columns" :key="column.id">
              <InventoryResource
                v-if="column.id === 'name'"
                :item="item"
                :context="context"
                :place="place"
                :caption="title"
                :opener="opener"
                :mark="mark"
                :recreation="recreationOf(item)"
                @open="emit('open', item.target, words)"
                @owner="emit('owner', $event)"
                @recreation="item.target && emit('recreation', item.target)"
              />
              <q-item-label v-else-if="value(item, column.id)" caption>
                {{
                  $t('workspace.table.field', { name: column.name, value: value(item, column.id) })
                }}
              </q-item-label>
            </template>
            <q-btn
              v-if="!columns.some((column) => column.id === 'name')"
              flat
              dense
              no-caps
              class="resource-action mono"
              icon-right="o_north_east"
              :label="identity"
              @click="emit('open', item.target, words)"
            />
          </q-item-section>
        </q-item>
      </template>
    </q-list>

    <!-- The server sorts and pages; the table shows exactly what it returned. -->
    <q-table
      v-else
      flat
      hide-bottom
      row-key="id"
      :rows="rows"
      :columns="tableColumns"
      :pagination="{ rowsPerPage: 0 }"
    >
      <template #header>
        <q-tr>
          <q-th auto-width>
            <q-checkbox
              v-model="pageSelected"
              :disable="loading"
              :aria-label="$t('workspace.table.selectPage')"
            />
          </q-th>
          <q-th class="text-left" :aria-sort="direction('kind')">
            <q-btn
              flat
              dense
              no-caps
              :icon-right="sortIcon('kind')"
              :label="$t('workspace.table.kind')"
              @click="sortBy('kind')"
            />
          </q-th>
          <q-th
            v-for="column in columns"
            :key="column.id"
            class="text-left"
            :aria-sort="direction(column.id)"
          >
            <q-btn
              v-if="column.id === 'name'"
              flat
              dense
              no-caps
              :icon-right="sortIcon('name')"
              :label="column.name"
              @click="sortBy('name')"
            />
            <template v-else>{{ column.name }}</template>
          </q-th>
          <q-th class="text-left">{{ $t('workspace.table.identity') }}</q-th>
        </q-tr>
      </template>
      <template
        #body="{
          row: { id, item, context, place, title, spoken, opener, words, identity, heading },
        }"
      >
        <q-tr v-if="heading" :key="`owner/${id}`" class="context-group">
          <q-td :colspan="columns.length + 3">
            <q-btn
              v-if="heading.owner"
              flat
              dense
              no-caps
              align="left"
              class="resource-action"
              color="primary"
              :label="heading.title"
              :aria-label="$t('workspace.table.openOwner', { name: heading.title })"
              @click="emit('open', heading.owner, heading.words)"
            />
            <strong v-else>{{ heading.title }}</strong>
            <div class="text-caption">{{ $t('workspace.table.onPage') }}</div>
          </q-td>
        </q-tr>
        <q-tr :key="id" :class="{ selected: id === opened }" :data-resource="id">
          <q-td auto-width>
            <q-checkbox
              v-model="selected"
              :val="id"
              :disable="loading"
              :aria-label="$t('workspace.table.selectOne', { name: spoken })"
            />
          </q-td>
          <q-td
            ><q-badge class="kind-tag" role="presentation">{{ label(item.kind) }}</q-badge></q-td
          >
          <q-td v-for="column in columns" :key="column.id">
            <InventoryResource
              v-if="column.id === 'name'"
              :item="item"
              :context="context"
              :place="place"
              :caption="title"
              :opener="opener"
              :recreation="recreationOf(item)"
              @open="emit('open', item.target, words)"
              @owner="emit('owner', $event)"
              @recreation="item.target && emit('recreation', item.target)"
            />
            <template v-else>{{ value(item, column.id) || '·' }}</template>
          </q-td>
          <q-td>
            <q-btn
              flat
              dense
              no-caps
              class="resource-action mono"
              icon-right="o_north_east"
              :label="identity"
              @click="emit('open', item.target, words)"
            />
          </q-td>
        </q-tr>
      </template>
    </q-table>
  </div>
</template>
