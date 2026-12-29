<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, AssetKind as K, input, key, requestMessage } from './api';
import { present } from '@/services/present';

type Mode = 'preserve' | 'new' | 'existing' | 'none';

const props = defineProps<{
  address: string;
  prefixLength?: number | undefined;
  editing?: boolean;
  initialPrefix?: model.Item | undefined;
  working: model.WorkingContext;
}>();
const choice = defineModel<Partial<model.Address>>({ required: true });
const { t } = useI18n();

const mode = ref<Mode>(props.editing ? 'preserve' : props.initialPrefix ? 'existing' : 'new');
const name = ref('');
const search = ref('');
const selected = ref(props.initialPrefix ? key(props.initialPrefix.target) : '');
const candidates = ref<model.Item[]>(props.initialPrefix ? [props.initialPrefix] : []);
const cursor = ref<string>();
const loading = ref(false);
const error = ref('');
let searchTurn = 0;
watch(
  search,
  () => {
    searchTurn++;
    cursor.value = undefined;
    error.value = '';
    loading.value = false;
  },
  { flush: 'sync' },
);

const cidr = computed(() => props.prefixLength !== undefined || /\/\d+/.test(props.address));
const modes = computed(() => [
  ...(props.editing ? [{ value: 'preserve', label: t('addressPrefix.modes.preserve') }] : []),
  ...(props.initialPrefix ? [] : [{ value: 'new', label: t('addressPrefix.modes.new') }]),
  { value: 'existing', label: t('addressPrefix.modes.existing') },
  ...(!props.initialPrefix || props.editing
    ? [
        {
          value: 'none',
          label: t(props.editing ? 'addressPrefix.modes.remove' : 'addressPrefix.modes.none'),
        },
      ]
    : []),
]);
const fieldText = (item: model.Item, field: string) =>
  input(item.fields.find((f) => f.name === field));
const prefixes = computed(() =>
  candidates.value.map((item) => ({
    value: key(item.target),
    label: [
      fieldText(item, 'cidr'),
      fieldText(item, 'address_space') || t('addressPrefix.noNamespace'),
      fieldText(item, 'name') || item.target?.assetId.slice(-8),
    ].join(' · '),
  })),
);

function update() {
  const result: Partial<model.Address> =
    mode.value === 'new' && cidr.value
      ? present({ createPrefix: true, prefixName: name.value || undefined })
      : mode.value === 'existing'
        ? present({
            prefix: candidates.value.find((i) => key(i.target) === selected.value)?.target,
          })
        : mode.value === 'none' && props.editing
          ? { clearPrefix: true }
          : {};
  choice.value = result;
  return result;
}
function changeMode() {
  update();
  if (mode.value === 'existing') void load();
}
async function load(more = false) {
  const next = more ? cursor.value : undefined;
  if (more && !next) return;
  const turn = ++searchTurn;
  loading.value = true;
  try {
    error.value = '';
    const result = await call({
      oneofKind: 'query',
      query: model.Query.create(
        present({
          kinds: [K.PREFIX],
          columns: ['name', 'cidr', 'address_space'],
          search: search.value,
          limit: 3,
          cursor: next,
        }),
      ),
    });
    if (turn !== searchTurn) return;
    if (result.oneofKind !== 'page') throw Error(t('addressPrefix.unavailable'));
    const kept = candidates.value.find((item) => key(item.target) === selected.value);
    if (!more && kept && !result.page.items.some((item) => key(item.target) === selected.value))
      result.page.items.unshift(kept);
    if (more && candidates.value.length + result.page.items.length > 128)
      throw Error(t('addressPrefix.narrow'));
    candidates.value = more ? [...candidates.value, ...result.page.items] : result.page.items;
    cursor.value = result.page.next;
  } catch (e) {
    if (turn === searchTurn) error.value = requestMessage(e);
  } finally {
    if (turn === searchTurn) loading.value = false;
  }
}
defineExpose({
  request: () => {
    const result = update();
    if (mode.value === 'existing' && !result.prefix) throw Error(t('addressPrefix.required'));
    return result;
  },
});
</script>

<template>
  <q-card flat bordered tag="section" class="q-my-md" :aria-label="$t('addressPrefix.region')">
    <q-card-section class="q-gutter-y-md">
      <q-select
        v-model="mode"
        outlined
        dense
        emit-value
        map-options
        :label="$t('addressPrefix.relationship')"
        :options="modes"
        @update:model-value="changeMode"
      />
      <template v-if="mode === 'new'">
        <p v-if="!cidr">{{ $t('addressPrefix.noMask') }}</p>
        <template v-else>
          <q-input
            v-model="name"
            outlined
            dense
            :label="$t('addressPrefix.name')"
            maxlength="160"
            @update:model-value="update"
          />
          <p>{{ $t('addressPrefix.newHint') }}</p>
        </template>
      </template>
      <template v-if="mode === 'existing'">
        <p>{{ $t('addressPrefix.existingHint') }}</p>
        <div class="row items-center q-gutter-x-sm">
          <q-input
            v-model="search"
            class="col"
            outlined
            dense
            :label="$t('addressPrefix.find')"
            maxlength="256"
            @keydown.enter.prevent="load()"
          />
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            icon="search"
            :label="$t('addressPrefix.search')"
            :loading="loading"
            @click="load()"
          />
        </div>
        <q-select
          v-model="selected"
          outlined
          dense
          emit-value
          map-options
          :label="$t('addressPrefix.existing')"
          :options="prefixes"
          @update:model-value="update"
        />
        <q-btn
          v-if="cursor"
          flat
          rounded
          no-caps
          color="primary"
          :label="$t('addressPrefix.more')"
          @click="load(true)"
        />
      </template>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
    </q-card-section>
  </q-card>
</template>
