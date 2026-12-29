<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { QSelect } from 'quasar';
import { call, model, AssetKind as K, input, key, requestMessage, type AssetRef } from './api';
import { present } from '@/services/present';

type Kind =
  'server' | 'hypervisor' | 'equipment' | 'component' | 'enclosure' | 'port' | 'power' | 'material';
type Choice = { value: string; label: string; item?: model.Item; owner?: string | undefined };

const props = defineProps<{
  kind: Kind;
  roots: AssetRef[];
  direct?: boolean;
  allowedKinds?: number[];
}>();
const emit = defineEmits<{ select: [item?: model.Item]; ready: [value: boolean] }>();
const { t } = useI18n();

const SCOPES: Record<Kind, { view: model.View; kinds: K[] }> = {
  server: { view: model.View.HARDWARE, kinds: [K.DEVICE] },
  hypervisor: { view: model.View.VIRTUALIZATION, kinds: [K.SOFTWARE_INSTALLATION] },
  equipment: { view: model.View.HARDWARE, kinds: [K.DEVICE] },
  component: { view: model.View.HARDWARE, kinds: [K.PHYSICAL_COMPONENT] },
  enclosure: { view: model.View.HARDWARE, kinds: [K.RACK, K.PHYSICAL_POSITION] },
  port: { view: model.View.HARDWARE, kinds: [K.PORT] },
  power: { view: model.View.HARDWARE, kinds: [K.POWER_FEED] },
  material: { view: model.View.HARDWARE, kinds: [K.DEVICE, K.PHYSICAL_COMPONENT, K.CABLE, K.RACK] },
};

const field = ref<QSelect>();
const selected = ref<Choice | null>(null);
const page = ref(model.Page.create());
const paging = ref(false);
const error = ref('');
let search = '';

const choices = computed<Choice[]>(() => [
  { value: '', label: t('placement.unknown') },
  ...page.value.items.map((item) => ({
    value: key(item.target),
    label: input(item.fields.find((f) => f.name === 'name')) || item.target!.assetId.slice(-8),
    item,
    owner: page.value.contexts
      .find((c) => key(c.target) === key(item.target))
      ?.owners.map((o) => o.name)
      .filter(Boolean)
      .join(' / '),
  })),
]);

async function read(cursor?: string) {
  const reply = await call({
    oneofKind: 'query',
    query: model.Query.create(
      present({
        roots: props.roots,
        view: SCOPES[props.kind].view,
        kinds: props.allowedKinds ?? SCOPES[props.kind].kinds,
        columns: ['name'],
        search,
        cursor,
        limit: 25,
        includeContext: true,
        levelOnly: props.direct === true,
      }),
    ),
  });
  if (reply.oneofKind !== 'page') throw Error(t('placement.unavailable'));
  return reply.page;
}
async function filter(
  text: string,
  update: (apply: () => void, after?: (field: QSelect) => void) => void,
  abort: () => void,
) {
  search = text;
  error.value = '';
  try {
    const found = await read();
    // The field itself drops an answer that a newer search has replaced.
    update(
      () => {
        page.value = found;
      },
      (opened) => {
        if (!text || !found.items.length) return;
        // Enter takes the first match, not "Unknown" above it.
        opened.setOptionIndex(0);
        opened.moveOptionSelection(1, true);
      },
    );
  } catch (e) {
    if (search === text) error.value = requestMessage(e);
    abort();
  }
}
async function next() {
  const text = search;
  paging.value = true;
  try {
    const found = await read(page.value.next);
    if (search === text) page.value = found;
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    paging.value = false;
  }
}
function choose(choice: Choice | null) {
  selected.value = choice?.item ? choice : null;
  emit('select', choice?.item);
  emit('ready', true);
}
/** Text that names no chosen resource is an unfinished search, not a placement. */
function typed(text: string) {
  if (!text && selected.value) choose(null);
  else emit('ready', text === (selected.value?.label ?? ''));
}
watch(
  [() => props.kind, () => props.allowedKinds?.join('|'), () => props.roots.map(key).join('|')],
  () => {
    field.value?.hidePopup();
    field.value?.updateInputValue('', true);
    page.value = model.Page.create();
    error.value = '';
    choose(null);
  },
);
onMounted(() => emit('ready', true));
</script>

<template>
  <q-select
    ref="field"
    :model-value="selected"
    :options="choices"
    :label="$t(`placement.title.${kind}`)"
    :aria-label="$t('placement.find', { kind })"
    :placeholder="selected ? undefined : $t('placement.unknown')"
    :error="!!error"
    :error-message="error"
    outlined
    dense
    stack-label
    use-input
    fill-input
    hide-selected
    clearable
    input-debounce="250"
    maxlength="256"
    autocomplete="off"
    @filter="filter"
    @input-value="typed"
    @update:model-value="choose"
  >
    <template #option="{ itemProps, opt }">
      <q-item
        v-bind="itemProps"
        :aria-label="opt.item ? $t('placement.use', { kind, name: opt.label }) : opt.label"
      >
        <q-item-section>
          <q-item-label>{{ opt.label }}</q-item-label>
          <q-item-label v-if="opt.owner" caption>{{ opt.owner }}</q-item-label>
        </q-item-section>
      </q-item>
    </template>
    <template #after-options>
      <q-item v-if="!page.items.length">
        <q-item-section class="text-grey-8">{{
          $t('placement.none', { plural: $t(`placement.plural.${kind}`) })
        }}</q-item-section>
      </q-item>
      <q-btn
        v-if="page.next"
        flat
        no-caps
        color="primary"
        class="full-width"
        :label="$t('placement.next')"
        :loading="paging"
        @click="next"
      />
    </template>
  </q-select>
</template>
