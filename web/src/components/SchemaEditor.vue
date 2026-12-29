<script setup lang="ts">
import { computed, reactive, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, kinds, label, display } from './api';
import { useFieldErrors } from '@/composables/use-field-errors';

const props = defineProps<{ definitions: model.Definition[]; revision: bigint }>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();

const TYPES = [
  model.FieldType.TEXT,
  model.FieldType.INTEGER,
  model.FieldType.BOOLEAN,
  model.FieldType.DATE,
  model.FieldType.CHOICE,
];
const control = { outlined: true, dense: true };

const selected = ref('');
const draft = reactive(model.Definition.create());
const choices = ref('');
const convert = ref(false);
const remove = ref(false);
const preview = ref<model.MigrationPreview>();
const busy = ref(false);
const error = ref('');
let edits = 0;

const definitionOptions = computed(() => [
  { value: '', label: t('schemaEditor.create') },
  ...props.definitions.map(({ id, name, retired }) => ({
    value: id,
    label: retired ? t('schemaEditor.retired', { name }) : name,
  })),
]);
const types = computed(() =>
  TYPES.map((type) => ({ value: type, label: t(`schemaEditor.types.${model.FieldType[type]}`) })),
);
const required = [(value: string) => !!value || t('schemaEditor.nameRequired')];

/** The server names a refused value alike in a definition and in its migration. */
const places = (name: string) => [name, `definition.${name}`];
const choicePlaces = computed(() =>
  ['choices', ...choices.value.split('\n').map((_, i) => `choices[${i}]`)].flatMap(places),
);
const { fieldErrors, refuse } = useFieldErrors(() => [
  ...['name', 'description', 'kinds'].flatMap(places),
  ...(draft.type === model.FieldType.CHOICE ? choicePlaces.value : []),
]);
const refusedAt = (names: string[]) => names.map((name) => fieldErrors.value[name]).find(Boolean);

watch(selected, (id) => {
  Object.assign(
    draft,
    model.Definition.create(props.definitions.find((definition) => definition.id === id) ?? {}),
  );
  choices.value = draft.choices.join('\n');
});
// A preview describes exactly the reviewed draft, so any edit withdraws it.
watch(
  [draft, choices, convert, remove],
  () => {
    edits++;
    preview.value = undefined;
    fieldErrors.value = {};
  },
  { deep: true, flush: 'sync' },
);

function same(left: readonly unknown[], right: readonly unknown[]) {
  return left.length === right.length && left.every((value, i) => value === right[i]);
}
async function save(apply = false) {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  const reviewed = edits;
  try {
    const definition = model.Definition.create({
      ...draft,
      choices:
        draft.type === model.FieldType.CHOICE ? choices.value.split('\n').filter(Boolean) : [],
      kinds: [...draft.kinds].sort((a, b) => a - b),
      generation: 0n,
    });
    const old = props.definitions.find(({ id }) => id === draft.id);
    const migrates =
      old &&
      (old.type !== definition.type ||
        !same(old.kinds, definition.kinds) ||
        !same(old.choices, definition.choices));
    const result = await call(
      migrates
        ? {
            oneofKind: 'migration',
            migration: model.Migration.create({
              definition,
              expected: props.revision,
              apply,
              convertTypes: convert.value,
              removeInapplicable: remove.value,
            }),
          }
        : { oneofKind: 'definition', definition },
    );
    if (migrates && !apply && result.oneofKind === 'migrationPreview') {
      if (reviewed === edits) preview.value = result.migrationPreview;
      return;
    }
    emit('saved');
  } catch (e) {
    error.value = refuse(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <Dialog :title="$t('schemaEditor.title')" :dismissible="!busy" @close="emit('close')">
    <q-form @submit="save(false)">
      <q-card-section class="q-gutter-y-md">
        <q-select
          v-model="selected"
          v-bind="control"
          emit-value
          map-options
          :options="definitionOptions"
          :disable="busy"
          :label="$t('schemaEditor.definition')"
        />
        <q-input
          v-model="draft.name"
          v-bind="control"
          maxlength="100"
          :disable="busy"
          :label="$t('schemaEditor.name')"
          :rules="required"
          lazy-rules
          :error="refusedAt(places('name')) ? true : null"
          :error-message="refusedAt(places('name'))"
        />
        <q-input
          v-model="draft.description"
          v-bind="control"
          type="textarea"
          autogrow
          maxlength="1000"
          :disable="busy"
          :label="$t('schemaEditor.help')"
          :error="!!refusedAt(places('description'))"
          :error-message="refusedAt(places('description'))"
        />
        <q-select
          v-model="draft.type"
          v-bind="control"
          emit-value
          map-options
          :options="types"
          :disable="busy"
          :label="$t('schemaEditor.type')"
        />
        <q-input
          v-if="draft.type === model.FieldType.CHOICE"
          v-model="choices"
          v-bind="control"
          type="textarea"
          autogrow
          :disable="busy"
          :label="$t('schemaEditor.choices')"
          :error="!!refusedAt(choicePlaces)"
          :error-message="refusedAt(choicePlaces)"
        />
        <div role="group" :aria-label="$t('schemaEditor.appliesTo')">
          <div class="text-weight-medium">{{ $t('schemaEditor.appliesTo') }}</div>
          <div v-if="refusedAt(places('kinds'))" role="alert" class="text-negative">
            {{ $t('schemaEditor.kindsRequired') }}
          </div>
          <div class="row">
            <q-checkbox
              v-for="kind in kinds"
              :key="kind"
              v-model="draft.kinds"
              class="col-12 col-sm-6"
              :val="kind"
              :label="label(kind)"
              :disable="busy"
            />
          </div>
        </div>
        <div class="column items-start">
          <q-checkbox
            v-model="draft.searchable"
            :label="$t('schemaEditor.searchable')"
            :disable="busy"
          />
          <q-checkbox v-model="draft.retired" :label="$t('schemaEditor.retire')" :disable="busy" />
          <template v-if="draft.id">
            <q-checkbox v-model="convert" :label="$t('schemaEditor.convert')" :disable="busy" />
            <q-checkbox v-model="remove" :label="$t('schemaEditor.remove')" :disable="busy" />
          </template>
        </div>
        <section
          v-if="preview"
          class="q-gutter-y-sm"
          :aria-label="$t('schemaEditor.preview.region')"
        >
          <q-banner rounded class="bg-info text-dark">{{
            $t('schemaEditor.preview.summary', {
              affected: preview.affected.toString(),
              removed: preview.removed.toString(),
              invalid: preview.invalid.toString(),
            })
          }}</q-banner>
          <q-list v-if="preview.issues.length" separator>
            <q-item
              v-for="(issue, i) in preview.issues"
              :key="issue.target?.assetId ?? i"
              class="q-px-none"
            >
              <q-item-section class="text-break">{{
                $t('schemaEditor.preview.issue', {
                  resource: issue.target?.assetId,
                  value: display(issue.value),
                  diagnostic: issue.diagnostic,
                })
              }}</q-item-section>
            </q-item>
          </q-list>
          <p v-if="preview.invalid > BigInt(preview.issues.length)" class="text-grey-8">
            {{
              $t('schemaEditor.preview.examples', {
                shown: preview.issues.length,
                invalid: preview.invalid.toString(),
              })
            }}
          </p>
          <p>{{ $t('schemaEditor.preview.atomic') }}</p>
        </section>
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
          :label="$t('schemaEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          v-if="preview"
          key="apply"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || preview.invalid !== 0n"
          :label="$t('schemaEditor.apply')"
          @click="save(true)"
        />
        <q-btn
          v-else
          key="review"
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('schemaEditor.review')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
