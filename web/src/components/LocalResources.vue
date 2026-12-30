<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { key, label, type AssetRef, type model } from './api';
import { workspaceViews } from './workspace-views';
import {
  apartFrom,
  ownerDistinctions,
  useResourceContext,
} from '@/composables/use-resource-context';

/** On a phone the contents of the opened resource replace the list beside it. */
const props = defineProps<{
  view: model.View;
  items: model.Item[];
  contexts: Map<string, model.ItemContext>;
  more: boolean;
  /** What narrows the items; without any they are everything there is. */
  conditions: string[];
  creatable: boolean;
  allocatable: boolean;
  loading: boolean;
  /** A failed list read leaves the card open without a result. */
  listed: boolean;
  /** The contents of this resource have not arrived yet. */
  pending: boolean;
  name: (item: model.Item) => string;
}>();
const emit = defineEmits<{
  view: [view: model.View];
  unfilter: [];
  create: [];
  allocate: [];
  open: [target: AssetRef | undefined];
  next: [];
}>();
const { t } = useI18n();
const { contextPath } = useResourceContext();

const rows = computed(() => {
  const all = [...props.contexts.values()];
  const distinctions = ownerDistinctions(all);
  const listed = props.items.map((item) => {
    const id = key(item.target);
    const place = contextPath(props.contexts.get(id), all, distinctions);
    return { id, item, place, title: props.name(item) };
  });
  return listed.map(({ id, item, place, title }) => {
    // Without a title the row shows the identity already.
    const alike = listed.filter(
      (other) => title && other.id !== id && other.title === title && other.item.kind === item.kind,
    );
    const mark = apartFrom(
      item.target,
      place,
      alike.map((other) => other.place),
    );
    return { id, item, title: title || item.target?.assetId.slice(-8), mark };
  });
});

const views = computed(() =>
  workspaceViews.map(({ view, name }) => ({
    value: view,
    label: t(`workspace.views.${name}.title`),
  })),
);
</script>

<template>
  <q-card
    tag="section"
    flat
    bordered
    class="q-my-md"
    :aria-label="$t('resourceDetails.local.label')"
  >
    <q-card-section class="q-gutter-y-md">
      <q-select
        outlined
        dense
        emit-value
        map-options
        :label="$t('resourceDetails.local.perspective')"
        :model-value="view"
        :options="views"
        @update:model-value="emit('view', $event)"
      />
      <div v-if="creatable || allocatable" class="row q-gutter-sm">
        <q-btn
          v-if="creatable"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="loading"
          :label="$t('resourceDetails.local.create')"
          @click="emit('create')"
        />
        <q-btn
          v-if="allocatable"
          outline
          rounded
          no-caps
          color="primary"
          :disable="loading"
          :label="$t('resourceDetails.local.allocate')"
          @click="emit('allocate')"
        />
      </div>
      <div v-if="conditions.length" role="status">
        <div class="text-break">
          {{ $t('resourceDetails.local.filtered', { conditions: conditions.join(' · ') }) }}
        </div>
        <div v-if="listed && !loading && !pending && !items.length">
          {{ $t('resourceDetails.local.noMatch') }}
        </div>
        <q-btn
          flat
          dense
          no-caps
          color="primary"
          :label="$t('resourceDetails.local.unfilter')"
          @click="emit('unfilter')"
        />
      </div>
      <div v-if="pending" role="status">{{ $t('workspace.tree.loading') }}</div>
      <q-list v-if="items.length" separator>
        <q-item v-for="{ id, item, title, mark } in rows" :key="id" class="q-px-none">
          <q-item-section class="items-start text-break">
            <q-btn
              flat
              dense
              no-caps
              align="left"
              color="primary"
              :label="title"
              :aria-label="mark ? `${title}, ${mark}` : undefined"
              @click="emit('open', item.target)"
            />
            <q-item-label caption>{{
              [label(item.kind), mark].filter(Boolean).join(' · ')
            }}</q-item-label>
          </q-item-section>
        </q-item>
      </q-list>
      <div v-if="more">
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('resourceDetails.local.next')"
          @click="emit('next')"
        />
      </div>
    </q-card-section>
  </q-card>
</template>
