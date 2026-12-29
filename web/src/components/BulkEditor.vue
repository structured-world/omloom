<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import TypedValue from './TypedValue.vue';
import { call, model, typedField, display, key, AssetKind } from './api';
import { useFieldErrors } from '@/composables/use-field-errors';

const props = defineProps<{
  items: model.Item[];
  revision: bigint;
  definitions: model.Definition[];
  working: model.WorkingContext;
}>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();

const MODES = ['preserve', 'set', 'clear'] as const;
const control = { outlined: true, dense: true };

const name = ref('description');
const mode = ref<(typeof MODES)[number]>('preserve');
const value = ref('');
const busy = ref(false);
const error = ref('');
const { fieldErrors, refuse, clear } = useFieldErrors(() =>
  mode.value === 'set' ? [name.value] : [],
);

const modes = computed(() =>
  MODES.map((option) => ({ value: option, label: t(`bulkEditor.modes.${option}`) })),
);
const builtIn = computed(() => [
  'description',
  'serial',
  ...(props.items.length && props.items.every(({ kind }) => kind === AssetKind.DOMAIN)
    ? ['dns_name']
    : []),
]);
const fields = computed(() => [
  ...builtIn.value.map((id) => ({ id, name: t(`fields.${id}`), type: model.FieldType.TEXT })),
  ...props.definitions.filter(
    (definition) =>
      !definition.retired && props.items.every(({ kind }) => definition.kinds.includes(kind)),
  ),
]);
const field = computed(() => fields.value.find(({ id }) => id === name.value));

watch(name, () => {
  value.value = '';
});

async function apply(remove = false) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  try {
    if (!field.value) throw Error(t('bulkEditor.unavailable'));
    const changes =
      remove || mode.value === 'preserve'
        ? []
        : [typedField(name.value, field.value.type, value.value, mode.value === 'clear')];
    await call(
      {
        oneofKind: 'bulk',
        bulk: model.Bulk.create({
          targets: props.items.flatMap(({ target }) => (target ? [target] : [])),
          expected: props.revision,
          remove,
          changes,
        }),
      },
      props.working,
    );
    emit('saved');
  } catch (e) {
    error.value = refuse(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <Dialog :title="$t('bulkEditor.title')" :dismissible="!busy" @close="emit('close')">
    <q-form @submit="apply()">
      <q-card-section class="q-gutter-y-md">
        <p>{{ $t('bulkEditor.hint', { count: items.length, revision: revision.toString() }) }}</p>
        <q-list separator class="selected-members scroll">
          <q-item v-for="item in items" :key="key(item.target)" class="q-px-none">
            <q-item-section class="text-break">
              <q-item-label>{{
                display(item.fields.find((entry) => entry.name === 'name'))
              }}</q-item-label>
              <q-item-label caption>{{ item.target?.assetId }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>
        <q-select
          v-model="name"
          v-bind="control"
          emit-value
          map-options
          option-value="id"
          option-label="name"
          :options="fields"
          :disable="busy"
          :label="$t('bulkEditor.field')"
        />
        <q-select
          v-model="mode"
          v-bind="control"
          emit-value
          map-options
          :options="modes"
          :disable="busy"
          :label="$t('bulkEditor.change')"
        />
        <TypedValue
          v-if="field && mode === 'set'"
          :key="name"
          v-model="value"
          :field="field"
          :label="$t('bulkEditor.value')"
          :refused="fieldErrors[name]"
          @update:model-value="clear(name)"
        />
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
      </q-card-section>
      <q-card-actions align="right">
        <q-btn
          flat
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('bulkEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          outline
          rounded
          no-caps
          color="negative"
          :disable="busy"
          :label="$t('bulkEditor.remove')"
          @click="apply(true)"
        />
        <q-btn
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || mode === 'preserve'"
          :label="$t('bulkEditor.apply')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
