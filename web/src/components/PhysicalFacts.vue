<script setup lang="ts">
import { nextTick, onMounted, reactive, ref, watch, type ComponentPublicInstance } from 'vue';
import { useI18n } from 'vue-i18n';
import type { QInput } from 'quasar';
import { call, model, AssetKind as K, type AssetRef } from './api';
import { parseChannels } from './channel-list';
import MatingEditor from './MatingEditor.vue';
import {
  millimetres,
  micrometres,
  nonnegativeMicrometres,
  signedMicrometres,
} from './physical-units';
import { railGrid } from './rack-grid';
import RecordedMeanwhile from './RecordedMeanwhile.vue';
import { useCurrentRead } from '@/composables/use-current-read';
import { useDraft } from '@/composables/use-draft';
import { useExclusive } from '@/composables/use-exclusive';
import { useMatingText } from '@/composables/use-mating-text';
import { usePhysicalRules } from '@/composables/use-physical-rules';
import { useRules, type NumberInput } from '@/composables/use-rules';
import { present } from '@/services/present';

const props = defineProps<{
  target: AssetRef;
  kind: K;
  working: model.WorkingContext;
  reveal?: boolean;
}>();
const emit = defineEmits<{ saved: []; equipment: [] }>();
const { t } = useI18n();
const { required, chosen, within } = useRules();
const measured = usePhysicalRules();
const { matingLabel, matingText } = useMatingText();
const { busy, error, exclusively, quietly } = useExclusive(measured.explain);

const MAX_UINT32 = 0xffffffff;
const AXES = ['x', 'y', 'z'] as const;
const FACES = ['beforeXUm', 'afterXUm', 'beforeYUm', 'afterYUm', 'beforeZUm', 'afterZUm'] as const;
const QUANTITIES = [
  'maxMassG',
  'demandMw',
  'capacityMw',
  'coolingMw',
  'coolingCapacityMw',
] as const;
type Axis = (typeof AXES)[number];
const {
  PhysicalComponentKind: Component,
  PhysicalAssemblyKind: Assembly,
  PhysicalRackDirection: Direction,
} = model;

const control = { outlined: true, dense: true, lazyRules: true };
const selection = { ...control, emitValue: true, mapOptions: true };
const secondary = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const componentOptions = Object.values(Component)
  .filter((kind) => typeof kind === 'number')
  .map((value) => ({ value, label: t(`physical.components.${Component[value]}`) }));
const assemblyOptions = Object.values(Assembly)
  .filter((kind) => typeof kind === 'number')
  .map((value) => ({ value, label: t(`physical.assemblies.${Assembly[value]}`) }));
const directionOptions = [Direction.TOP_DOWN, Direction.BOTTOM_UP].map((value) => ({
  value,
  label: t(`physicalFacts.grid.directions.${Direction[value]}`),
}));

const equipment = [K.DEVICE, K.PHYSICAL_COMPONENT].includes(props.kind);
const powered = equipment || [K.PORT, K.POWER_FEED].includes(props.kind);

const opened = ref(false);
const panel = ref<ComponentPublicInstance>();
const sections = reactive({
  power: false,
  grid: false,
  occupancy: false,
  capacity: false,
  clearance: false,
});
const revision = ref<bigint>();
const { editing: current, draft: form, conflicts, edit, adopt, take } = useDraft(formOf);

function fieldLabel(path: string) {
  const [field = '', part = '', side = ''] = path.split('.');
  switch (field) {
    case 'mating':
      return matingLabel(path) ?? path;
    case 'powerSourcesComplete':
      return t('physicalFacts.power.complete');
    case 'assemblyKind':
      return t('physicalFacts.assembly');
    case 'mounting':
      return t('physicalFacts.capacity.mounting');
    case 'quantities':
      return t(`physicalFacts.capacity.${part}`);
    case 'volume':
      return t(`physicalFacts.dimensions.${part}`);
    case 'occupancy':
      return side
        ? t(`physicalFacts.occupancy.${side}`, { axis: part.toUpperCase() })
        : t('physicalFacts.occupancy.known');
    default:
      return t(`physicalFacts.${path}`);
  }
}
function fieldText(path: string, value: unknown) {
  if (path === 'componentKind')
    return t(`physical.components.${Component[value as model.PhysicalComponentKind]}`);
  if (path === 'assemblyKind')
    return t(`physical.assemblies.${Assembly[value as model.PhysicalAssemblyKind]}`);
  if (path === 'grid.direction' && value)
    return t(`physicalFacts.grid.directions.${Direction[value as model.PhysicalRackDirection]}`);
  return matingText(path, value);
}

function formOf(known?: model.PhysicalDefinition) {
  const length = (axis: Axis) => {
    const extent = known?.volume?.[axis];
    return extent ? millimetres(extent.lengthUm) : '';
  };
  const margin = (face: (typeof FACES)[number]) =>
    known?.clearance ? millimetres(known.clearance[face]) : '';
  const quantity = (name: (typeof QUANTITIES)[number]) => known?.[name]?.toString() ?? '';
  const grid = known?.rackGrid;
  return {
    basis: known?.basis ?? '',
    componentKind: known?.componentKind ?? Component.UNSPECIFIED,
    assemblyKind: known?.assemblyKind ?? Assembly.UNSPECIFIED,
    powerSourcesComplete: known?.powerSourcesComplete ?? false,
    mounting: known?.mounting ?? '',
    channels: known?.channels.join(', ') ?? '',
    mating: known?.mating && model.PhysicalMating.clone(known.mating),
    quantities: {
      maxMassG: quantity('maxMassG'),
      demandMw: quantity('demandMw'),
      capacityMw: quantity('capacityMw'),
      coolingMw: quantity('coolingMw'),
      coolingCapacityMw: quantity('coolingCapacityMw'),
    },
    volume: { known: !!known?.volume, x: length('x'), y: length('y'), z: length('z') },
    grid: {
      known: !!grid,
      top: grid ? millimetres(grid.topUm) : '',
      count: (grid?.unitCount ?? '') as NumberInput,
      first: (grid?.firstUnit ?? '') as NumberInput,
      direction: grid?.direction ?? null,
    },
    occupancy: { known: !!known?.occupancyCoverage, ...regionOf(known?.occupancyCoverage) },
    clearance: {
      known: !!known?.clearance,
      beforeXUm: margin('beforeXUm'),
      afterXUm: margin('afterXUm'),
      beforeYUm: margin('beforeYUm'),
      afterYUm: margin('afterYUm'),
      beforeZUm: margin('beforeZUm'),
      afterZUm: margin('afterZUm'),
    },
  };
}
function regionOf(volume?: model.PhysicalVolume) {
  const extent = (axis: Axis) => {
    const known = volume?.[axis];
    return {
      start: known ? millimetres(known.startUm) : '',
      length: known ? millimetres(known.lengthUm) : '',
    };
  };
  return { x: extent('x'), y: extent('y'), z: extent('z') };
}

function enteredVolume() {
  const extent = (axis: Axis) => ({
    startUm: current.value?.volume?.[axis]?.startUm ?? 0n,
    lengthUm: micrometres(form.value.volume[axis]),
  });
  return { x: extent('x'), y: extent('y'), z: extent('z') };
}
function enteredOccupancy() {
  const extent = (axis: Axis) => ({
    startUm: signedMicrometres(form.value.occupancy[axis].start),
    lengthUm: micrometres(form.value.occupancy[axis].length),
  });
  return { x: extent('x'), y: extent('y'), z: extent('z') };
}
function enteredClearance() {
  const margin = (face: (typeof FACES)[number]) =>
    nonnegativeMicrometres(form.value.clearance[face]);
  return {
    beforeXUm: margin('beforeXUm'),
    afterXUm: margin('afterXUm'),
    beforeYUm: margin('beforeYUm'),
    afterYUm: margin('afterYUm'),
    beforeZUm: margin('beforeZUm'),
    afterZUm: margin('afterZUm'),
  };
}
function enteredGrid() {
  const { top, count, first, direction } = form.value.grid;
  const grid = model.PhysicalRackGrid.create({
    topUm: signedMicrometres(top),
    unitCount: Number(count),
    firstUnit: Number(first),
    direction: direction ?? Direction.UNSPECIFIED,
  });
  // Numbers that are valid alone may still leave the coordinate or numbering range together.
  railGrid(grid);
  return grid;
}
function copyRegion() {
  error.value = '';
  try {
    Object.assign(form.value.occupancy, regionOf(enteredVolume()));
  } catch {
    error.value = t('physicalFacts.errors.region');
  }
}

async function request(action: model.Physical['action'], refusal: string) {
  const reply = await call(
    { oneofKind: 'physical', physical: { action } },
    present({ ...props.working, expected: revision.value ?? props.working.expected }),
  );
  if (reply.oneofKind !== 'physical') throw Error(refusal);
  return reply.physical;
}
const read = () =>
  request(
    { oneofKind: 'read', read: { enclosure: props.target, occupants: false } },
    t('physicalFacts.errors.unavailable'),
  );
function show(view: model.PhysicalView) {
  revision.value = view.revision;
  adopt(view.definitions[0]);
}
function load() {
  return exclusively(async () => show(await read()));
}
function save() {
  return exclusively(async () => {
    const {
      basis,
      componentKind,
      assemblyKind,
      powerSourcesComplete,
      mounting,
      channels,
      mating,
      quantities,
      volume,
      grid,
      occupancy,
      clearance,
    } = form.value;
    const quantity = (name: (typeof QUANTITIES)[number]) =>
      quantities[name] ? BigInt(quantities[name]) : undefined;
    const definition = model.PhysicalDefinition.create(
      present({
        ...current.value,
        target: props.target,
        basis,
        componentKind,
        assemblyKind,
        powerSourcesComplete,
        mating,
        mounting: mounting || undefined,
        channels: parseChannels(channels),
        maxMassG: quantity('maxMassG'),
        demandMw: quantity('demandMw'),
        capacityMw: quantity('capacityMw'),
        coolingMw: quantity('coolingMw'),
        coolingCapacityMw: quantity('coolingCapacityMw'),
        volume: volume.known ? enteredVolume() : undefined,
        rackGrid: grid.known ? enteredGrid() : undefined,
        occupancyCoverage: occupancy.known ? enteredOccupancy() : undefined,
        clearance: clearance.known ? enteredClearance() : undefined,
      }),
    );
    const recorded = await request(
      { oneofKind: 'define', define: { definition } },
      t('physicalFacts.errors.unsaved'),
    );
    revision.value = recorded.revision;
    edit(recorded.definitions[0]);
    emit('saved');
  });
}

/** An error in a folded section would refuse the form without saying why. */
async function unfold(refused: unknown) {
  const field = refused as QInput;
  const section = (field.$el as HTMLElement).closest<HTMLElement>('[data-section]')?.dataset
    .section as keyof typeof sections | undefined;
  if (!section || sections[section]) return;
  sections[section] = true;
  await nextTick();
  field.focus();
}
async function revealPanel() {
  if (!props.reveal) return;
  opened.value = true;
  await nextTick();
  (panel.value?.$el as HTMLElement | undefined)?.querySelector<HTMLElement>('.q-item')?.focus();
}
watch(opened, (shown) => {
  if (shown && revision.value === undefined) void load();
});
useCurrentRead({
  accepted: () => props.working.expected,
  shown: () => (opened.value ? revision.value : undefined),
  busy: () => busy.value,
  read: () => quietly(read, show),
});
watch(() => props.reveal, revealPanel);
onMounted(revealPanel);
</script>

<template>
  <q-card flat bordered class="physical-facts q-my-md">
    <q-expansion-item
      ref="panel"
      v-model="opened"
      :label="$t(kind === K.POWER_FEED ? 'physicalFacts.powerTitle' : 'physicalFacts.title')"
    >
      <div v-if="opened" class="q-pa-md q-gutter-y-md text-break">
        <template v-if="equipment">
          <p class="text-grey-8">{{ $t('physicalFacts.equipmentHint') }}</p>
          <q-btn
            v-bind="secondary"
            :label="$t('physicalFacts.equipment')"
            @click="emit('equipment')"
          />
        </template>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <q-skeleton v-if="busy && revision === undefined" type="QInput" />
        <q-form
          v-if="revision !== undefined"
          class="q-gutter-y-sm"
          @submit="save"
          @validation-error="unfold"
        >
          <q-input
            v-model="form.basis"
            v-bind="control"
            maxlength="512"
            :disable="busy"
            :label="$t('physicalFacts.basis')"
            :rules="required"
          />
          <q-expansion-item
            v-if="powered"
            v-model="sections.power"
            data-section="power"
            header-class="q-px-none"
            :label="$t('physicalFacts.power.title')"
          >
            <div class="q-gutter-y-sm q-pb-md">
              <p class="text-grey-8">{{ $t('physicalFacts.power.hint') }}</p>
              <q-checkbox
                v-model="form.powerSourcesComplete"
                :disable="busy"
                :label="$t('physicalFacts.power.complete')"
              />
            </div>
          </q-expansion-item>
          <template v-if="kind !== K.POWER_FEED">
            <q-select
              v-if="equipment"
              v-model="form.componentKind"
              v-bind="selection"
              :disable="busy"
              :options="componentOptions"
              :label="$t('physicalFacts.componentKind')"
            />
            <q-checkbox
              v-model="form.volume.known"
              :disable="busy"
              :label="$t('physicalFacts.dimensions.known')"
            />
            <template v-if="form.volume.known">
              <q-input
                v-for="axis in AXES"
                :key="axis"
                v-model="form.volume[axis]"
                v-bind="control"
                inputmode="decimal"
                maxlength="20"
                :disable="busy"
                :label="$t(`physicalFacts.dimensions.${axis}`)"
                :rules="measured.length"
              />
            </template>
            <p v-else class="text-grey-8">{{ $t('physicalFacts.dimensions.unknown') }}</p>
            <q-expansion-item
              v-if="kind === K.RACK"
              v-model="sections.grid"
              data-section="grid"
              header-class="q-px-none"
              :label="$t('physicalFacts.grid.title')"
            >
              <div class="q-gutter-y-sm q-pb-md">
                <p class="text-grey-8">{{ $t('physicalFacts.grid.hint') }}</p>
                <q-checkbox
                  v-model="form.grid.known"
                  :disable="busy"
                  :label="$t('physicalFacts.grid.known')"
                />
                <template v-if="form.grid.known">
                  <q-input
                    v-model="form.grid.top"
                    v-bind="control"
                    inputmode="decimal"
                    maxlength="21"
                    :disable="busy"
                    :label="$t('physicalFacts.grid.top')"
                    :rules="measured.coordinate"
                  />
                  <q-input
                    v-model.number="form.grid.count"
                    v-bind="control"
                    type="number"
                    :disable="busy"
                    :label="$t('physicalFacts.grid.count')"
                    :rules="within(1, MAX_UINT32)"
                  />
                  <q-input
                    v-model.number="form.grid.first"
                    v-bind="control"
                    type="number"
                    :disable="busy"
                    :label="$t('physicalFacts.grid.first')"
                    :rules="within(1, MAX_UINT32)"
                  />
                  <q-select
                    v-model="form.grid.direction"
                    v-bind="selection"
                    :disable="busy"
                    :options="directionOptions"
                    :label="$t('physicalFacts.grid.direction')"
                    :rules="chosen"
                  />
                </template>
              </div>
            </q-expansion-item>
            <q-expansion-item
              v-if="kind !== K.PORT"
              v-model="sections.occupancy"
              data-section="occupancy"
              header-class="q-px-none"
              :label="$t('physicalFacts.occupancy.title')"
            >
              <div class="q-gutter-y-sm q-pb-md">
                <p class="text-grey-8">{{ $t('physicalFacts.occupancy.hint') }}</p>
                <q-checkbox
                  v-model="form.occupancy.known"
                  :disable="busy"
                  :label="$t('physicalFacts.occupancy.known')"
                />
                <template v-if="form.occupancy.known">
                  <div>
                    <q-btn
                      v-bind="secondary"
                      :disable="busy"
                      :label="$t('physicalFacts.occupancy.copy')"
                      @click="copyRegion"
                    />
                  </div>
                  <template v-for="axis in AXES" :key="axis">
                    <q-input
                      v-model="form.occupancy[axis].start"
                      v-bind="control"
                      inputmode="decimal"
                      maxlength="21"
                      :disable="busy"
                      :label="$t('physicalFacts.occupancy.start', { axis: axis.toUpperCase() })"
                      :rules="measured.coordinate"
                    />
                    <q-input
                      v-model="form.occupancy[axis].length"
                      v-bind="control"
                      inputmode="decimal"
                      maxlength="20"
                      :disable="busy"
                      :label="$t('physicalFacts.occupancy.length', { axis: axis.toUpperCase() })"
                      :rules="measured.length"
                    />
                  </template>
                </template>
              </div>
            </q-expansion-item>
            <q-expansion-item
              v-model="sections.capacity"
              data-section="capacity"
              header-class="q-px-none"
              :label="$t('physicalFacts.capacity.title')"
            >
              <div class="q-gutter-y-sm q-pb-md">
                <p class="text-grey-8">{{ $t('physicalFacts.capacity.hint') }}</p>
                <q-input
                  v-for="name in QUANTITIES"
                  :key="name"
                  v-model="form.quantities[name]"
                  v-bind="control"
                  inputmode="numeric"
                  maxlength="19"
                  :disable="busy"
                  :label="$t(`physicalFacts.capacity.${name}`)"
                  :rules="measured.quantity"
                />
                <q-input
                  v-model="form.mounting"
                  v-bind="control"
                  maxlength="128"
                  :disable="busy"
                  :label="$t('physicalFacts.capacity.mounting')"
                />
              </div>
            </q-expansion-item>
            <q-expansion-item
              v-if="equipment"
              v-model="sections.clearance"
              data-section="clearance"
              header-class="q-px-none"
              :label="$t('physicalFacts.clearance.title')"
            >
              <div class="q-gutter-y-sm q-pb-md">
                <p class="text-grey-8">{{ $t('physicalFacts.clearance.hint') }}</p>
                <q-checkbox
                  v-model="form.clearance.known"
                  :disable="busy"
                  :label="$t('physicalFacts.clearance.known')"
                />
                <template v-if="form.clearance.known">
                  <q-input
                    v-for="face in FACES"
                    :key="face"
                    v-model="form.clearance[face]"
                    v-bind="control"
                    inputmode="decimal"
                    maxlength="20"
                    :disable="busy"
                    :label="$t(`physicalFacts.clearance.${face}`)"
                    :rules="measured.margin"
                  />
                </template>
              </div>
            </q-expansion-item>
          </template>
          <q-select
            v-if="kind === K.CABLE"
            v-model="form.assemblyKind"
            v-bind="selection"
            :disable="busy"
            :options="assemblyOptions"
            :label="$t('physicalFacts.assembly')"
          />
          <template v-if="kind === K.PORT">
            <MatingEditor v-model="form.mating" :disable="busy" />
            <q-input
              v-model="form.channels"
              v-bind="control"
              maxlength="384"
              :disable="busy"
              :label="$t('physicalFacts.channels')"
              :placeholder="$t('physical.channelsExample')"
              :rules="measured.channels"
            />
          </template>
          <RecordedMeanwhile
            :conflicts="conflicts"
            :label="fieldLabel"
            :text="fieldText"
            :disable="busy"
            @take="take"
          />
          <q-btn
            type="submit"
            unelevated
            rounded
            no-caps
            color="primary"
            :disable="busy"
            :label="$t('physicalFacts.save')"
          />
        </q-form>
      </div>
    </q-expansion-item>
  </q-card>
</template>
