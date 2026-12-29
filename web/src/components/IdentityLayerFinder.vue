<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind, call, identityName, key, model, type AssetRef } from './api';
import { useExclusive } from '@/composables/use-exclusive';
import { present } from '@/services/present';

/** Offers the direct children of the layers that already have a mapping. */
const props = defineProps<{ mapped: AssetRef[]; disable: boolean }>();
const emit = defineEmits<{ add: [duplicate: AssetRef, retained: AssetRef] }>();
const { t } = useI18n();
const { busy, error, exclusively } = useExclusive();

const inline = { flat: true, rounded: true, noCaps: true, color: 'primary' };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const layer = ref(AssetKind.SOFTWARE_INSTALLATION);
const search = ref('');
const page = ref<model.Page>();
const duplicate = ref<model.Item>();
const retained = ref<model.Item>();

const locked = computed(() => props.disable || busy.value);
const layers = computed(() => [
  { value: AssetKind.SOFTWARE_INSTALLATION, label: t('identityCorrection.layers.installation') },
  { value: AssetKind.INTERFACE, label: t('identityCorrection.layers.interface') },
]);
const nameOf = (item: model.Item | undefined) =>
  item ? identityName(item) : t('identityCorrection.layers.none');
const owners = (item: model.Item) =>
  page.value?.contexts
    .find((context) => key(context.target) === key(item.target))
    ?.owners.map((owner) => owner.name)
    .join(' / ');

const find = (cursor?: string) =>
  exclusively(async () => {
    const response = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          roots: props.mapped,
          kinds: [layer.value],
          columns: ['name'],
          search: search.value,
          limit: 25,
          cursor,
          includeContext: true,
          levelOnly: true,
        }),
      ),
    });
    if (response.oneofKind !== 'page') throw Error(t('identityCorrection.errors.layers'));
    page.value = response.page;
  });
function add() {
  if (duplicate.value?.target && retained.value?.target)
    emit('add', duplicate.value.target, retained.value.target);
}
watch(
  () => props.mapped.length,
  () => {
    duplicate.value = undefined;
    retained.value = undefined;
    page.value = undefined;
  },
);
</script>

<template>
  <div class="q-gutter-y-md">
    <p>{{ $t('identityCorrection.layers.hint') }}</p>
    <q-select
      v-model="layer"
      outlined
      dense
      emit-value
      map-options
      :disable="locked"
      :label="$t('identityCorrection.layers.layer')"
      :options="layers"
    />
    <q-input
      v-model="search"
      outlined
      dense
      maxlength="256"
      :disable="locked"
      :label="$t('identityCorrection.layers.search')"
      @keydown.enter.prevent="find()"
    >
      <template #after
        ><q-btn
          v-bind="inline"
          :disable="locked"
          :label="$t('identityCorrection.layers.find')"
          @click="find()"
      /></template>
    </q-input>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
      error
    }}</q-banner>
    <q-list v-if="page?.items.length" tag="ul" bordered separator class="rounded-borders q-pa-none">
      <q-item v-for="item in page.items" :key="key(item.target)" tag="li">
        <q-item-section class="text-break">
          <q-item-label>{{ identityName(item) }}</q-item-label>
          <q-item-label v-if="owners(item)" caption>{{ owners(item) }}</q-item-label>
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="inline"
              :disable="locked"
              :label="$t('identityCorrection.layers.duplicate')"
              @click="duplicate = item"
            />
            <q-btn
              v-bind="inline"
              :disable="locked"
              :label="$t('identityCorrection.layers.retained')"
              @click="retained = item"
            />
          </div>
        </q-item-section>
      </q-item>
    </q-list>
    <p v-else-if="page" role="status">{{ $t('identityCorrection.layers.empty') }}</p>
    <div v-if="page?.next">
      <q-btn
        v-bind="inline"
        :disable="locked"
        :label="$t('identityCorrection.layers.next')"
        @click="find(page.next)"
      />
    </div>
    <p class="text-break">
      {{
        $t('identityCorrection.layers.chosen', {
          duplicate: nameOf(duplicate),
          retained: nameOf(retained),
        })
      }}
    </p>
    <div>
      <q-btn
        v-bind="secondary"
        :disable="locked || !duplicate || !retained"
        :label="$t('identityCorrection.layers.add')"
        @click="add"
      />
    </div>
  </div>
</template>
