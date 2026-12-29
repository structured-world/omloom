<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, input, key, label, model, requestMessage, AssetKind as K } from './api';
import { equipmentFields, factName } from './equipment-fields';
import type { Field } from '../generated/omloom/v1/contracts';
import PlacementSearch from './PlacementSearch.vue';
import EquipmentField from './EquipmentField.vue';
import { firstFreeUnit } from './material-unit';
import { present } from '@/services/present';

const props = defineProps<{
  materials: model.PhysicalMaterial[];
  uses: model.PhysicalMaterialUnit[];
  items: model.Item[];
  working: model.WorkingContext;
  editable: boolean;
  receivable: boolean;
  canPlace: boolean;
  busy: boolean;
}>();
const emit = defineEmits<{
  update: [materials: model.PhysicalMaterial[]];
  remove: [material: number];
  place: [unit: model.PhysicalMaterialUnit];
  receive: [material: number, allocation: model.PhysicalMaterialAllocation];
  selected: [item: model.Item];
  create: [material: number, unit: number];
}>();
const { t } = useI18n();

const PAGE_SIZE = 25;
const MAX_LINES = 64;
const MAX_ALLOCATIONS = 64;
const MAX_QUANTITY = 4294967295;
const KINDS = [K.DEVICE, K.PHYSICAL_COMPONENT, K.RACK, K.CABLE];

const opened = ref(false);
const editing = ref(false);
const index = ref<number>();
const error = ref('');
const loading = ref(false);
const draft = ref(model.PhysicalMaterial.create());
const quantity = ref('');
const field = ref(equipmentFields[0]!);
const valid = ref(true);
const draftStale = ref(false);
const source = ref<model.Item>();
const receiving = ref<number>();
const unit = ref('');
const basis = ref('');
const wider = ref(false);
const placing = ref<number>();
const placementUnit = ref('');
const page = ref(0);

const blocked = computed(() => props.busy || loading.value);
const control = computed(() => ({ outlined: true, dense: true, disable: blocked.value }));
const button = computed(() => ({ noCaps: true, color: 'primary', disable: blocked.value }));
const kindOptions = KINDS.map((value) => ({ value, label: label(value) }));
const fieldOptions = equipmentFields.map((value) => ({ value, label: factName(value) }));

watch(
  () => props.materials,
  (current, previous) => {
    if (editing.value && index.value !== undefined) {
      const a = previous[index.value];
      const b = current[index.value];
      if (
        !a ||
        !b ||
        !model.PhysicalMaterial.equals({ ...a, allocations: [] }, { ...b, allocations: [] })
      ) {
        draftStale.value = true;
        error.value = t('physicalMaterials.errors.changed');
      }
    }
    if (receiving.value !== undefined) {
      const a = previous[receiving.value];
      const b = current[receiving.value];
      if (!a || !b || !model.PhysicalMaterial.equals(a, b)) receiving.value = undefined;
    }
    placing.value = undefined;
    page.value = 0;
  },
);

const rows = computed(() =>
  props.materials
    .slice(page.value * PAGE_SIZE, (page.value + 1) * PAGE_SIZE)
    .map((material, offset) => ({ material, line: page.value * PAGE_SIZE + offset })),
);
const received = computed(() =>
  receiving.value === undefined ? undefined : props.materials[receiving.value],
);
const placed = computed(() =>
  placing.value === undefined ? undefined : props.materials[placing.value],
);
const names = computed(() => {
  const result = new Map<string, string>();
  for (const item of props.items) {
    const name = item.fields.find((f) => f.name === 'name');
    if (name !== undefined) result.set(key(item.target), input(name));
  }
  return result;
});

/** Says why the text is not a count from 1 to `max`. */
function countProblem(value: string, max: number): string | undefined {
  if (!/^\d+$/.test(value) || !Number.isSafeInteger(Number(value)))
    return t('physicalMaterials.errors.whole');
  if (Number(value) < 1 || Number(value) > max) return t('physicalMaterials.errors.range', { max });
  return undefined;
}
function count(value: string, max: number) {
  const problem = countProblem(value, max);
  if (problem) throw Error(problem);
  return Number(value);
}
const countRules = (max: number) => [(value: string) => countProblem(value, max) ?? true];
const nameRules = [(value: string) => !!value.trim() || t('physicalMaterials.errors.name')];
const basisRules = [(value: string) => !!value.trim() || t('physicalMaterials.errors.basis')];

function start(line?: number) {
  placing.value = undefined;
  receiving.value = undefined;
  index.value = line;
  draft.value =
    line === undefined
      ? model.PhysicalMaterial.create({ kind: K.DEVICE })
      : model.PhysicalMaterial.clone(props.materials[line]!);
  quantity.value = line === undefined ? '' : String(draft.value.quantity);
  field.value = equipmentFields[0]!;
  source.value = undefined;
  valid.value = true;
  draftStale.value = false;
  editing.value = true;
  error.value = '';
}
function startPlacing(line: number) {
  placing.value = line;
  placementUnit.value = '';
  editing.value = false;
  receiving.value = undefined;
}
function startReceiving(line: number) {
  placing.value = undefined;
  editing.value = false;
  receiving.value = line;
  source.value = undefined;
  wider.value = false;
  basis.value = '';
  offerFreeUnit(props.materials[line]!);
}
function offerFreeUnit(material: model.PhysicalMaterial) {
  const free = firstFreeUnit(material);
  unit.value = free === undefined ? '' : String(free + 1);
}
watch(
  () => received.value?.allocations,
  () => {
    const material = received.value;
    if (!material || countProblem(unit.value, Number.MAX_SAFE_INTEGER)) return;
    const selected = Number(unit.value) - 1;
    if (selected < material.quantity && !material.allocations.some((a) => a.unit === selected))
      return;
    offerFreeUnit(material);
  },
  { deep: true },
);

/** Shows why an action is refused next to the forms. */
function attempt(action: () => void) {
  error.value = '';
  try {
    action();
  } catch (e) {
    error.value = requestMessage(e);
  }
}
function createReceived() {
  attempt(() => {
    const line = receiving.value;
    if (line === undefined) return;
    emit('create', line, count(unit.value, props.materials[line]!.quantity) - 1);
  });
}
function claim(value: Field | undefined) {
  draft.value.specifications = draft.value.specifications.filter((f) => f.name !== field.value);
  if (value) draft.value.specifications.push(value);
}
function removePhysicalSpecification() {
  delete draft.value.physical;
}
async function copySpecification() {
  if (!source.value?.target) return;
  loading.value = true;
  error.value = '';
  const owner = draft.value;
  const target = source.value.target;
  try {
    if (source.value.kind !== draft.value.kind)
      throw Error(t('physicalMaterials.errors.sourceKind'));
    const reply = await call(
      {
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'read', read: { enclosure: target, occupants: false } } },
      },
      props.working,
    );
    if (!editing.value || owner !== draft.value) return;
    if (reply.oneofKind !== 'physical') throw Error(t('physicalMaterials.errors.unavailable'));
    const item = reply.physical.items.find((i) => key(i.target) === key(target));
    draft.value.specifications = item
      ? item.fields.filter(
          (f) => equipmentFields.includes(f.name) && f.value.oneofKind === 'equipment',
        )
      : [];
    const profile = reply.physical.definitions.find((d) => key(d.target) === key(target));
    if (profile)
      draft.value.physical = model.PhysicalDefinition.create(
        present({
          ...profile,
          target: undefined,
          occupancyCoverage: undefined,
          powerSourcesComplete: false,
        }),
      );
    else removePhysicalSpecification();
    valid.value = true;
  } catch (e) {
    error.value = requestMessage(e);
  } finally {
    loading.value = false;
  }
}
function commit() {
  attempt(() => {
    if (draftStale.value) throw Error(t('physicalMaterials.errors.changed'));
    if (!valid.value) throw Error(t('physicalMaterials.errors.specification'));
    const requested = count(quantity.value, MAX_QUANTITY);
    const allocations =
      index.value === undefined
        ? draft.value.allocations
        : props.materials[index.value]?.allocations;
    if (!allocations) throw Error(t('physicalMaterials.errors.gone'));
    if (allocations.some((a) => a.unit >= requested))
      throw Error(t('physicalMaterials.errors.allocated'));
    if (
      index.value !== undefined &&
      props.uses.some((u) => u.material === index.value && u.unit >= requested)
    )
      throw Error(t('physicalMaterials.errors.placed'));
    const value = model.PhysicalMaterial.create({
      ...draft.value,
      quantity: requested,
      allocations,
    });
    const next = props.materials.slice();
    if (index.value === undefined) {
      if (next.length >= MAX_LINES) throw Error(t('physicalMaterials.errors.lines'));
      next.push(value);
    } else next[index.value] = value;
    emit('update', next);
    editing.value = false;
  });
}
function receive() {
  attempt(() => {
    const line = receiving.value;
    const material = received.value;
    if (line === undefined || !material || !source.value?.target)
      throw Error(t('physicalMaterials.errors.resource'));
    if (source.value.kind !== material.kind)
      throw Error(t('physicalMaterials.errors.resourceKind'));
    const allocation = model.PhysicalMaterialAllocation.create({
      unit: count(unit.value, material.quantity) - 1,
      item: source.value.target,
      basis: basis.value,
    });
    if (props.editable) {
      const next = props.materials.map((m) => model.PhysicalMaterial.clone(m));
      const allocations = next[line]!.allocations;
      const old = allocations.findIndex((a) => a.unit === allocation.unit);
      if (old === -1) {
        if (next.reduce((n, m) => n + m.allocations.length, 0) >= MAX_ALLOCATIONS)
          throw Error(t('physicalMaterials.errors.allocations'));
        allocations.push(allocation);
      } else allocations[old] = allocation;
      emit('update', next);
      emit('selected', source.value);
    } else emit('receive', line, allocation);
    receiving.value = undefined;
  });
}
function place() {
  attempt(() => {
    const line = placing.value;
    const material = placed.value;
    if (line === undefined || !material) throw Error(t('physicalMaterials.errors.requirement'));
    const selected = count(placementUnit.value, material.quantity) - 1;
    if (props.uses.some((u) => u.material === line && u.unit === selected))
      throw Error(t('physicalMaterials.errors.unitPlaced'));
    emit('place', model.PhysicalMaterialUnit.create({ material: line, unit: selected }));
    placing.value = undefined;
  });
}
</script>

<template>
  <q-card flat bordered class="q-my-md">
    <q-expansion-item
      v-model="opened"
      :label="$t('physicalMaterials.title', { count: materials.length })"
    >
      <div v-if="opened" class="q-pa-md q-gutter-y-md">
        <p>{{ $t('physicalMaterials.hint') }}</p>
        <p v-if="editable">{{ $t('physicalMaterials.saveHint') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <q-btn
          v-if="editable && !editing"
          v-bind="button"
          outline
          rounded
          :disable="blocked || materials.length >= MAX_LINES"
          :label="$t('physicalMaterials.add')"
          @click="start()"
        />

        <q-list v-if="rows.length" bordered separator class="rounded-borders">
          <q-item v-for="{ material, line } in rows" :key="line">
            <q-item-section>
              <q-item-label class="text-weight-medium text-break">{{ material.name }}</q-item-label>
              <q-item-label caption>{{
                $t('physicalMaterials.allocated', {
                  kind: label(material.kind),
                  allocated: material.allocations.length,
                  quantity: material.quantity,
                })
              }}</q-item-label>
              <q-item-label v-for="f in material.specifications" :key="f.name" class="text-break"
                >{{ factName(f.name) }}: {{ input(f) }}</q-item-label
              >
              <q-expansion-item
                v-for="a in material.allocations"
                :key="a.unit"
                dense
                header-class="q-px-none"
                :label="
                  $t('physicalMaterials.unit', {
                    number: a.unit + 1,
                    name: names.get(key(a.item)) ?? $t('physicalMaterials.nameUnavailable'),
                  })
                "
                :caption="$t('physicalMaterials.basisTitle')"
              >
                <p class="text-break">{{ a.basis }}</p>
              </q-expansion-item>
              <div class="row q-gutter-sm q-mt-xs">
                <q-btn
                  v-if="receivable"
                  v-bind="button"
                  outline
                  rounded
                  :label="$t('physicalMaterials.receive', { number: line + 1 })"
                  @click="startReceiving(line)"
                />
                <q-btn
                  v-if="editable && canPlace && material.kind === K.DEVICE"
                  v-bind="button"
                  outline
                  rounded
                  :label="$t('physicalMaterials.place', { number: line + 1 })"
                  @click="startPlacing(line)"
                />
                <q-btn
                  v-if="editable"
                  v-bind="button"
                  flat
                  rounded
                  :label="$t('physicalMaterials.edit', { number: line + 1 })"
                  @click="start(line)"
                />
                <q-btn
                  v-if="editable"
                  v-bind="button"
                  flat
                  rounded
                  color="negative"
                  :label="$t('physicalMaterials.remove', { number: line + 1 })"
                  @click="emit('remove', line)"
                />
              </div>
            </q-item-section>
          </q-item>
        </q-list>
        <div v-if="materials.length > PAGE_SIZE" class="row q-gutter-sm">
          <q-btn
            v-bind="button"
            flat
            rounded
            :disable="blocked || page === 0"
            :label="$t('physicalMaterials.previous')"
            @click="page--"
          />
          <q-btn
            v-bind="button"
            flat
            rounded
            :disable="blocked || (page + 1) * PAGE_SIZE >= materials.length"
            :label="$t('physicalMaterials.next')"
            @click="page++"
          />
        </div>

        <q-form
          v-if="placed && editable"
          class="q-gutter-y-md"
          :aria-label="$t('physicalMaterials.placing.title')"
          @submit="place"
        >
          <q-input
            v-model="placementUnit"
            v-bind="control"
            inputmode="numeric"
            :label="$t('physicalMaterials.placing.unit')"
            :rules="countRules(placed.quantity)"
            lazy-rules
          />
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="button"
              type="submit"
              unelevated
              rounded
              :label="$t('physicalMaterials.placing.submit')"
            />
            <q-btn
              v-bind="button"
              flat
              rounded
              :label="$t('physicalMaterials.placing.close')"
              @click="placing = undefined"
            />
          </div>
        </q-form>

        <q-form
          v-if="editing && editable"
          class="q-gutter-y-md"
          :aria-label="$t('physicalMaterials.editor.title')"
          @submit="commit"
        >
          <q-input
            v-model="draft.name"
            v-bind="control"
            maxlength="160"
            :label="$t('physicalMaterials.editor.name')"
            :rules="nameRules"
            lazy-rules
          />
          <q-input
            v-model="quantity"
            v-bind="control"
            inputmode="numeric"
            :label="$t('physicalMaterials.editor.quantity')"
            :rules="countRules(MAX_QUANTITY)"
            lazy-rules
          />
          <q-select
            v-model="draft.kind"
            v-bind="control"
            emit-value
            map-options
            :label="$t('physicalMaterials.editor.kind')"
            :options="kindOptions"
          />
          <q-expansion-item
            v-if="draft.kind === K.DEVICE || draft.kind === K.PHYSICAL_COMPONENT"
            header-class="q-px-none"
            :label="$t('physicalMaterials.editor.equipment')"
          >
            <q-select
              v-model="field"
              v-bind="control"
              emit-value
              map-options
              :label="$t('physicalMaterials.editor.field')"
              :options="fieldOptions"
            />
            <EquipmentField
              :key="field + String(loading)"
              :name="field"
              :value="draft.specifications.find((f) => f.name === field)"
              claims-only
              :disabled="blocked"
              @change="claim"
              @valid="valid = $event"
            />
          </q-expansion-item>
          <q-expansion-item
            header-class="q-px-none"
            :label="$t('physicalMaterials.editor.physical')"
          >
            <div class="q-gutter-y-sm">
              <PlacementSearch
                kind="material"
                :roots="working.roots"
                :disable="blocked"
                @select="source = $event"
              />
              <q-btn
                v-bind="button"
                outline
                rounded
                :disable="blocked || !source"
                :loading="loading"
                :label="$t('physicalMaterials.editor.copy')"
                @click="copySpecification"
              />
              <template v-if="draft.physical">
                <p class="text-break">
                  {{ $t('physicalMaterials.editor.copied', { basis: draft.physical.basis }) }}
                </p>
                <q-btn
                  v-bind="button"
                  flat
                  rounded
                  color="negative"
                  :label="$t('physicalMaterials.editor.removePhysical')"
                  @click="removePhysicalSpecification"
                />
              </template>
            </div>
          </q-expansion-item>
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="button"
              type="submit"
              unelevated
              rounded
              :label="$t('physicalMaterials.editor.submit')"
            />
            <q-btn
              v-bind="button"
              flat
              rounded
              :label="$t('physicalMaterials.editor.close')"
              @click="editing = false"
            />
          </div>
        </q-form>

        <q-form
          v-if="received && receivable"
          class="q-gutter-y-md"
          :aria-label="$t('physicalMaterials.receiving.title')"
          @submit="receive"
        >
          <q-input
            v-model="unit"
            v-bind="control"
            inputmode="numeric"
            :label="$t('physicalMaterials.receiving.unit')"
            :rules="countRules(received.quantity)"
            lazy-rules
          />
          <q-checkbox
            v-if="working.roots.length"
            v-model="wider"
            :disable="blocked"
            :label="$t('physicalMaterials.receiving.wider')"
          />
          <PlacementSearch
            kind="material"
            :roots="wider ? [] : working.roots"
            :allowed-kinds="[received.kind]"
            :disable="blocked"
            @select="source = $event"
          />
          <q-btn
            v-if="received.kind === K.DEVICE"
            v-bind="button"
            outline
            rounded
            :label="$t('physicalMaterials.receiving.create')"
            @click="createReceived"
          />
          <q-input
            v-model="basis"
            v-bind="control"
            maxlength="512"
            :label="$t('physicalMaterials.basisTitle')"
            :rules="basisRules"
            lazy-rules
          />
          <div class="row q-gutter-sm">
            <q-btn
              v-bind="button"
              type="submit"
              unelevated
              rounded
              :disable="blocked || !source"
              :label="$t('physicalMaterials.receiving.submit')"
            />
            <q-btn
              v-bind="button"
              flat
              rounded
              :label="$t('physicalMaterials.receiving.close')"
              @click="receiving = undefined"
            />
          </div>
        </q-form>
      </div>
    </q-expansion-item>
  </q-card>
</template>
