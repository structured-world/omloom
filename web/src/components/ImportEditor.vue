<script setup lang="ts">
import { ref, computed, onMounted, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { call, model, key, label, display, requestMessage, AssetKind } from './api';
import { equipmentFields, factName } from './equipment-fields';
import { useSoftwareFields } from '@/composables/use-software-fields';
import { present } from '@/services/present';
import { useLiveInventoryStore } from '@/stores/live-inventory';

const props = defineProps<{ definitions: model.Definition[]; working: model.WorkingContext }>();
const emit = defineEmits<{ close: []; saved: [] }>();
const { t } = useI18n();
const inventory = useLiveInventoryStore();
const softwareFields = useSoftwareFields();

/** The server refuses an import with more mappings. */
const MAX_MAPPINGS = 32;
/** A cell with this text clears the field; an empty cell leaves it as it is. */
const CLEAR = '<clear>';
/** Fields named by this form. The others bring their own names. */
const OWN_FIELDS = [
  'name',
  'dns_name',
  'description',
  'serial',
  'address',
  'prefix_length',
  'meaning',
  'zone',
  'participants',
  'cidr',
  'address_space',
  'broadcast',
  'prefix',
  'create_prefix',
  'prefix_name',
] as const;
const control = { outlined: true, dense: true };

const csv = ref('');
const source = ref('');
const kind = ref(AssetKind.DEVICE);
const mappings = ref([{ source: 'name', field: 'name' }]);
const preview = ref<model.Preview>();
const error = ref('');
const busy = ref(false);
const actions = ref<model.Actions>();
const parent = ref('');
const revision = ref<bigint>();

const available = computed(() => [
  ...(actions.value?.creations ?? []),
  ...(actions.value?.allocations.filter((c) => c.kind === AssetKind.PREFIX) ?? []),
]);
function choiceContext(choice: model.Actions['creations'][number]) {
  return choice.parent ?? choice.prefixContext;
}
function contextName(item: model.Item) {
  return (
    display(item.fields.find((f) => f.name === 'name')) || item.target?.assetId.slice(-8) || ''
  );
}
const parents = computed(() => [
  ...new Map(
    available.value.flatMap((c) => {
      const context = choiceContext(c);
      return context?.target ? [[key(context.target), context] as const] : [];
    }),
  ).values(),
]);
const parentOptions = computed(() =>
  parents.value.map((p) => ({ value: key(p.target), label: contextName(p) })),
);
const choices = computed(() =>
  available.value.filter((c) => key(choiceContext(c)?.target) === parent.value),
);
const choice = computed(() => choices.value.find((c) => c.kind === kind.value));
const kindOptions = computed(() =>
  choices.value.map((c) => ({ value: c.kind, label: label(c.kind) })),
);
const destinations = computed(() =>
  [
    ...OWN_FIELDS.map((id) => ({ id, name: t(`importEditor.fields.${id}`) })),
    ...equipmentFields.map((id) => ({ id, name: factName(id) })),
    ...softwareFields(choice.value?.fields ?? []).filter((f) => !equipmentFields.includes(f.id)),
    ...props.definitions.filter((d) => !d.retired && d.kinds.includes(kind.value)),
  ].filter((f) => choice.value?.fields.includes(f.id)),
);

const rules = computed(() => ({
  source: [(value: string) => !!value || t('importEditor.sourceRequired')],
  parent: [(value: string) => !!value || t('importEditor.parentRequired')],
  csv: [(value: string) => !!value || t('importEditor.csvRequired')],
  column: [(value: string) => !!value || t('importEditor.columnRequired')],
  field: [
    (value: string) =>
      destinations.value.some((f) => f.id === value) || t('importEditor.fieldInapplicable'),
  ],
}));

let draft = 0;
watch(choices, (options) => {
  if (!options.some((c) => c.kind === kind.value) && options[0]) kind.value = options[0].kind;
});
watch(
  [csv, source, kind, parent, mappings],
  () => {
    draft++;
    preview.value = undefined;
  },
  { deep: true, flush: 'sync' },
);

onMounted(async () => {
  try {
    const result = await call(
      { oneofKind: 'prepare', prepare: model.Prepare.create() },
      model.WorkingContext.create(present({ ...props.working, expected: undefined })),
    );
    if (result.oneofKind !== 'actions') throw Error(t('importEditor.unavailable'));
    actions.value = result.actions;
    revision.value = result.actions.revision;
    if (parents.value.length === 1) parent.value = key(parents.value[0]!.target);
  } catch (e) {
    error.value = requestMessage(e);
  }
});

async function run(command: model.Import, expected: bigint | undefined) {
  const prefix = choice.value?.prefixContext?.target;
  return call(
    { oneofKind: 'import', import: command },
    model.WorkingContext.create(
      present({
        ...props.working,
        ...(prefix ? { roots: [prefix], focus: undefined } : {}),
        expected,
      }),
    ),
  );
}
async function prepare() {
  if (busy.value) return;
  error.value = '';
  if (!choice.value) {
    error.value = t('importEditor.noKind');
    return;
  }
  const prepared = draft;
  busy.value = true;
  try {
    const result = await run(
      model.Import.create(
        present({
          csv: csv.value,
          source: source.value,
          kind: kind.value,
          mappings: mappings.value,
          parent: choice.value.parent?.target,
        }),
      ),
      revision.value,
    );
    if (result.oneofKind !== 'preview') return;
    // Editing the draft clears its preview, but must retain the revision acknowledged by the store.
    revision.value = result.preview.revision;
    inventory.read(result.preview.revision);
    if (prepared === draft) preview.value = result.preview;
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    busy.value = false;
  }
}
async function apply() {
  const reviewed = preview.value;
  if (busy.value || !reviewed?.id) return;
  error.value = '';
  busy.value = true;
  try {
    await run(model.Import.create({ preview: reviewed.id }), reviewed.revision);
    emit('saved');
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <Dialog :title="$t('importEditor.title')" @close="emit('close')">
    <q-form @submit="prepare">
      <q-card-section class="q-gutter-y-md">
        <p class="text-grey-8">{{ $t('importEditor.hint', { clear: CLEAR }) }}</p>
        <q-input
          v-model="source"
          v-bind="control"
          maxlength="100"
          :label="$t('importEditor.source')"
          :rules="rules.source"
          lazy-rules
        />
        <p v-if="parents.length === 1" class="text-break">
          {{ $t('importEditor.onlyParent', { name: contextName(parents[0]!) }) }}
        </p>
        <q-select
          v-else-if="parents.length"
          v-model="parent"
          v-bind="control"
          emit-value
          map-options
          :label="$t('importEditor.parent')"
          :options="parentOptions"
          :rules="rules.parent"
          lazy-rules
        />
        <q-select
          v-model="kind"
          v-bind="control"
          emit-value
          map-options
          :loading="!actions && !error"
          :disable="!choices.length"
          :label="$t('importEditor.kind')"
          :options="kindOptions"
        />
        <q-input
          v-model="csv"
          v-bind="control"
          type="textarea"
          rows="7"
          maxlength="262144"
          :label="$t('importEditor.csv')"
          placeholder="external_id,name&#10;router-1,Edge router"
          :rules="rules.csv"
          lazy-rules
        />
        <p v-if="kind === AssetKind.L2_DOMAIN" class="text-grey-8">
          {{ $t('importEditor.participants') }}
        </p>
        <div v-for="(mapping, i) in mappings" :key="i" class="row q-col-gutter-sm items-start">
          <div class="col-12 col-sm">
            <q-input
              v-model="mapping.source"
              v-bind="control"
              :label="$t('importEditor.column')"
              :rules="rules.column"
              lazy-rules
            />
          </div>
          <div class="col-12 col-sm">
            <q-select
              v-model="mapping.field"
              v-bind="control"
              emit-value
              map-options
              option-value="id"
              option-label="name"
              :label="$t('importEditor.field')"
              :options="destinations"
              :rules="rules.field"
              lazy-rules
              reactive-rules
            />
          </div>
          <div v-if="i" class="col-auto">
            <q-btn
              flat
              rounded
              no-caps
              color="negative"
              :label="$t('importEditor.removeMapping')"
              @click="mappings.splice(i, 1)"
            />
          </div>
        </div>
        <q-btn
          v-if="mappings.length < MAX_MAPPINGS"
          outline
          rounded
          no-caps
          color="primary"
          icon="o_add"
          :label="$t('importEditor.addMapping')"
          @click="mappings.push({ source: '', field: 'description' })"
        />
        <q-card v-if="preview" flat bordered tag="section">
          <q-card-section>
            <h3 class="q-mb-sm">{{ $t('importEditor.review', { count: preview.rows.length }) }}</h3>
            <p v-if="!preview.id" role="alert">{{ $t('importEditor.fixErrors') }}</p>
            <q-list separator>
              <q-item v-for="line in preview.rows" :key="line.row" class="q-px-none">
                <q-item-section class="text-break">
                  <q-item-label class="text-weight-medium">{{
                    $t('importEditor.row', { number: line.row })
                  }}</q-item-label>
                  <q-item-label>{{
                    line.diagnostic ||
                    $t(line.change?.target ? 'importEditor.update' : 'importEditor.create')
                  }}</q-item-label>
                  <q-item-label v-for="f in line.change?.changes" :key="f.name" caption>{{
                    $t('importEditor.change', {
                      field: destinations.find((d) => d.id === f.name)?.name ?? f.name,
                      value: display(f),
                    })
                  }}</q-item-label>
                </q-item-section>
              </q-item>
            </q-list>
          </q-card-section>
        </q-card>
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
          :label="$t('importEditor.cancel')"
          @click="emit('close')"
        />
        <q-btn
          type="submit"
          :outline="!!preview?.id"
          :unelevated="!preview?.id"
          rounded
          no-caps
          color="primary"
          :disable="busy || revision === undefined"
          :label="$t('importEditor.prepare')"
        />
        <q-btn
          v-if="preview?.id"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy"
          :label="$t('importEditor.apply')"
          @click="apply"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
