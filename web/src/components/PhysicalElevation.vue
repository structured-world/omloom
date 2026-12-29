<script setup lang="ts">
import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { key, type model } from './api';
import { depthOrder, frameSize, projectElevation, type Face } from './physical-elevation';
import { placementKey } from './physical-plan';
import { millimetres } from './physical-units';

/** A place on the drawing, in millimetres, where the dragged equipment was dropped. */
export type Drop = { equipment: string; x: number; y: number; width: number; top: number };

const props = defineProps<{
  view: model.PhysicalView;
  planned: model.PhysicalPlacement[];
  title: (placement: model.PhysicalPlacement) => string;
  busy: boolean;
}>();
const emit = defineEmits<{
  page: [after?: string];
  dropped: [drop: Drop];
  navigate: [event: KeyboardEvent];
}>();
const side = defineModel<Face>('side', { required: true });
const { t } = useI18n();

const AXES = ['x', 'y', 'z'] as const;
const button = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const sides = computed(() => [
  { value: 'front', label: t('physicalPlanner.elevation.front') },
  { value: 'rear', label: t('physicalPlanner.elevation.rear') },
]);

const drawing = ref<SVGSVGElement>();
const coordinatesOpen = ref(false);
const envelope = computed(() => props.view.definitions[0]?.volume);
const frame = computed(() => frameSize(envelope.value));

function projections(placements: Iterable<model.PhysicalPlacement>) {
  const enclosure = envelope.value;
  const result: {
    placement: model.PhysicalPlacement;
    rect: { x: number; y: number; width: number; height: number };
    depth: bigint;
  }[] = [];
  if (!enclosure) return result;
  for (const placement of placements) {
    const projection =
      placement.volume && projectElevation(enclosure, placement.volume, side.value);
    if (projection) result.push({ placement, ...projection });
  }
  return result.sort(depthOrder);
}
function* recorded() {
  for (const { placement } of props.view.occupancy) if (placement) yield placement;
}
const reported = computed(() => projections(recorded()));
const proposed = computed(() => projections(props.planned));

function coordinate(extent: model.PhysicalExtent | undefined) {
  return extent
    ? t('physicalPlanner.elevation.extent', {
        start: millimetres(extent.startUm),
        length: millimetres(extent.lengthUm),
      })
    : t('physicalPlanner.elevation.unavailable');
}
function drop(event: DragEvent) {
  const transform = drawing.value?.getScreenCTM();
  const equipment = event.dataTransfer?.getData('application/x-omloom-equipment');
  if (!transform || !frame.value || !equipment) return;
  const { x, y } = new DOMPoint(event.clientX, event.clientY).matrixTransform(transform.inverse());
  emit('dropped', { equipment, x, y, width: frame.value.width, top: frame.value.y });
}
</script>

<template>
  <section class="q-gutter-y-md" :aria-label="$t('physicalPlanner.elevation.region')">
    <template v-if="frame">
      <h3 class="text-subtitle1 text-weight-medium q-my-none">
        {{ $t('physicalPlanner.elevation.title') }}
      </h3>
      <p class="text-grey-8">{{ $t('physicalPlanner.elevation.hint') }}</p>
      <q-btn-toggle
        v-model="side"
        spread
        rounded
        unelevated
        no-caps
        color="white"
        text-color="primary"
        toggle-color="primary"
        class="plan-toggle"
        :options="sides"
      />
      <p class="text-grey-8">{{ $t(`physicalPlanner.elevation.${side}Context`) }}</p>
      <!-- What is dragged onto the drawing stays beside it, so that both are on the screen. -->
      <slot name="draggable" />
      <svg
        ref="drawing"
        role="group"
        tabindex="0"
        :aria-label="$t('physicalPlanner.elevation.drawing')"
        :viewBox="`${frame.x} ${frame.y} ${frame.width} ${frame.height}`"
        @dragover.prevent
        @drop.prevent="drop"
        @keydown="emit('navigate', $event)"
      >
        <rect :x="frame.x" :y="frame.y" :width="frame.width" :height="frame.height" class="rack" />
        <rect
          v-for="{ placement, rect } in reported"
          :key="key(placement.item)"
          v-bind="rect"
          class="installed"
        >
          <title>{{ $t('physicalPlanner.elevation.reported', { name: title(placement) }) }}</title>
        </rect>
        <rect
          v-for="{ placement, rect } in proposed"
          :key="placementKey(placement)"
          v-bind="rect"
          class="proposed"
        >
          <title>{{ $t('physicalPlanner.elevation.planned', { name: title(placement) }) }}</title>
        </rect>
      </svg>
    </template>
    <p v-else>{{ $t('physicalPlanner.elevation.unknown') }}</p>
    <p class="text-grey-8">{{ $t('physicalPlanner.elevation.paged') }}</p>
    <div class="row q-gutter-sm">
      <q-btn
        v-bind="button"
        :disable="busy"
        :label="$t('physicalPlanner.elevation.firstPage')"
        @click="emit('page')"
      />
      <q-btn
        v-if="view.next"
        v-bind="button"
        :disable="busy"
        :label="$t('physicalPlanner.elevation.nextPage')"
        @click="emit('page', view.next)"
      />
    </div>
    <p v-if="reported.length < view.occupancy.length">
      {{ $t('physicalPlanner.elevation.notDrawn') }}
    </p>
    <q-card v-if="view.occupancy.length" flat bordered>
      <q-expansion-item
        v-model="coordinatesOpen"
        :label="$t('physicalPlanner.elevation.coordinates')"
      >
        <div v-if="coordinatesOpen" class="q-pa-md">
          <p class="text-grey-8">{{ $t('physicalPlanner.elevation.coordinatesHint') }}</p>
          <q-markup-table
            flat
            dense
            wrap-cells
            tabindex="0"
            role="region"
            :aria-label="$t('physicalPlanner.elevation.table')"
          >
            <thead>
              <tr>
                <th class="text-left">{{ $t('physicalPlanner.elevation.equipment') }}</th>
                <th v-for="axis in AXES" :key="axis" class="text-left">
                  {{ $t('physicalPlanner.elevation.axis', { axis: axis.toUpperCase() }) }}
                </th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="(entry, index) in view.occupancy" :key="index">
                <th scope="row" class="text-left">
                  {{
                    entry.placement ? title(entry.placement) : $t('physicalPlanner.nameUnavailable')
                  }}
                </th>
                <td v-for="axis in AXES" :key="axis">
                  {{ coordinate(entry.placement?.volume?.[axis]) }}
                </td>
              </tr>
            </tbody>
          </q-markup-table>
        </div>
      </q-expansion-item>
    </q-card>
  </section>
</template>

<style scoped>
svg {
  display: block;
  width: 100%;
  max-height: 660px;
  background: #eef3f3;
}
rect {
  stroke-width: 2;
  vector-effect: non-scaling-stroke;
}
.rack {
  fill: #fff;
  stroke: #365c65;
}
.installed {
  fill: #a6c6ce;
  stroke: #244c58;
}
.proposed {
  fill: #d9e5be66;
  stroke: #586b28;
  stroke-dasharray: 5 4;
}
@media (max-width: 700px) {
  svg {
    max-height: 420px;
  }
}
</style>
