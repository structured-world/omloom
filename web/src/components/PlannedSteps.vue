<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { AssetKind as K, enumLabel, key, model, type AssetRef } from './api';
import EndpointMappings from './EndpointMappings.vue';
import PlanStepControls from './PlanStepControls.vue';
import ReplacementReview from './ReplacementReview.vue';
import { outstanding, placementTarget, stepSubject } from './physical-plan';
import { millimetres } from './physical-units';

const props = defineProps<{
  plan: model.PhysicalPlan;
  items: model.Item[];
  hypotheses: Map<number, model.PhysicalReplacementHypothesis>;
  working: model.WorkingContext;
  /** Names of the equipment a person may see; `title` adds the requested unit to them. */
  name: (target: AssetRef | undefined) => string | undefined;
  title: (placement: model.PhysicalPlacement) => string;
  busy: boolean;
  saved: boolean;
  editable: boolean;
  receivable: boolean;
  installable: boolean;
  /** Work done outside a reservation needs no satisfied prerequisites. */
  actual: boolean;
}>();
const emit = defineEmits<{
  receive: [unit: model.PhysicalMaterialUnit];
  remove: [index: number];
  selected: [item: model.Item];
  endpoints: [replacement: model.PhysicalReplacement, pairs: model.PhysicalEndpointMapping[]];
  control: [step: model.PhysicalStep, control: model.PlanControl];
  review: [
    index: number,
    decision?: model.PhysicalReplacementDecision,
    reason?: model.PhysicalReplacementReason,
    basis?: string,
  ];
}>();
const performed = defineModel<number[]>('performed', { required: true });
const notPerformed = defineModel<number[]>('notPerformed', { required: true });
const { t } = useI18n();

const AXES = ['x', 'y', 'z'] as const;
const MAX_ENDPOINTS = 64;
const { PhysicalStepState: State, PlanTrigger, PlanReadiness } = model;
const words = (names: Record<number, string>, value: number) =>
  enumLabel(names, value).replaceAll('_', ' ');

const mappings = computed(() =>
  props.plan.steps.reduce(
    (count, { action }) =>
      count + (action.oneofKind === 'replacement' ? action.replacement.endpoints.length : 0),
    0,
  ),
);
/** Steps whose postcondition decides whether another step may follow. */
const checked = computed(
  () =>
    new Set(
      props.plan.steps.flatMap((step) =>
        (step.control?.after ?? [])
          .filter(({ when }) => when === PlanTrigger.SATISFIED || when === PlanTrigger.FAILED)
          .map((link) => link.step),
      ),
    ),
);
const subjects = computed(() => props.plan.steps.map((step) => stepSubject(props.plan, step)));
const predecessors = computed(() =>
  props.plan.steps.map((step, index) => ({
    title: props.name(subjects.value[index]) ?? t('physicalPlanner.nameUnavailable'),
    hasCheck: step.control?.check !== undefined,
  })),
);

const kindOf = (target: AssetRef | undefined) =>
  props.items.find((item) => key(item.target) === key(target))?.kind;
const part = (target: AssetRef | undefined) =>
  props.name(target) ?? t('physicalPlanner.componentUnavailable');
const reportable = (step: model.PhysicalStep) => props.installable && outstanding(step.state);
const blocked = (step: model.PhysicalStep, index: number) =>
  notPerformed.value.includes(index) || (!props.actual && step.readiness !== PlanReadiness.READY);

function requested({ material }: model.PhysicalPlacement) {
  return material && props.plan.materials[material.material]?.kind === K.DEVICE
    ? material
    : undefined;
}
function extents({ volume }: model.PhysicalPlacement) {
  return AXES.flatMap((axis) => {
    const extent = volume?.[axis];
    return extent
      ? [
          t('physicalPlanner.steps.allocation', {
            axis: axis.toUpperCase(),
            start: millimetres(extent.startUm),
            length: millimetres(extent.lengthUm),
          }),
        ]
      : [];
  });
}
function wiring({ endKey: end, intent, after }: model.PhysicalWiring) {
  const known = { end, intent: words(model.PhysicalWiringIntent, intent) };
  if (after.oneofKind === 'port')
    return t('physicalPlanner.steps.connect', {
      ...known,
      port: props.name(after.port) ?? t('physicalPlanner.steps.selectedPort'),
    });
  return t(`physicalPlanner.steps.${after.oneofKind === 'loose' ? 'loose' : 'unknown'}`, known);
}
</script>

<template>
  <q-list tag="ol" separator class="planned-items q-pa-none q-my-md">
    <q-item v-for="(step, index) in plan.steps" :key="index" tag="li" class="q-px-none">
      <q-item-section class="text-break">
        <template v-if="step.action.oneofKind === 'placement'">
          <q-checkbox
            v-if="reportable(step)"
            v-model="performed"
            :val="index"
            :disable="!placementTarget(plan, step.action.placement) || blocked(step, index)"
            :label="$t('physicalPlanner.steps.installed', { name: title(step.action.placement) })"
          />
          <div v-else>{{ title(step.action.placement) }}</div>
          <template
            v-if="step.action.placement.material && !placementTarget(plan, step.action.placement)"
          >
            <p>{{ $t('physicalPlanner.steps.needsUnit') }}</p>
            <div v-if="receivable && requested(step.action.placement)">
              <q-btn
                outline
                rounded
                no-caps
                color="primary"
                :disable="busy"
                :label="$t('physicalPlanner.steps.receive', { number: index + 1 })"
                @click="emit('receive', step.action.placement.material)"
              />
            </div>
          </template>
          <div v-for="extent in extents(step.action.placement)" :key="extent" class="text-caption">
            {{ extent }}
          </div>
        </template>
        <template v-else-if="step.action.oneofKind === 'replacement'">
          <EndpointMappings
            :replacement="step.action.replacement"
            :editable="editable && !busy"
            :remaining="MAX_ENDPOINTS - mappings"
            :items="items"
            @change="emit('endpoints', step.action.replacement, $event)"
            @selected="emit('selected', $event)"
          />
          <ReplacementReview
            :hypothesis="hypotheses.get(index)"
            :feedback="step.action.replacement.feedback"
            :disabled="busy"
            :saved="!!plan.id && saved"
            @inspect="emit('review', index)"
            @judge="(decision, reason, basis) => emit('review', index, decision, reason, basis)"
          />
          <p>
            {{
              step.action.replacement.previous
                ? $t('physicalPlanner.steps.previous', {
                    name: part(step.action.replacement.previous),
                  })
                : $t('physicalPlanner.steps.predecessorUnresolved')
            }}
            {{
              step.action.replacement.replacement
                ? $t('physicalPlanner.steps.incoming', {
                    name: part(step.action.replacement.replacement),
                  })
                : $t('physicalPlanner.steps.removal')
            }}
          </p>
          <q-checkbox
            v-if="reportable(step)"
            v-model="performed"
            :val="index"
            :disable="blocked(step, index)"
            :label="$t('physicalPlanner.steps.performed')"
          />
        </template>
        <template v-else-if="step.action.oneofKind === 'wiring'">
          <p>{{ wiring(step.action.wiring) }}</p>
          <q-checkbox
            v-if="reportable(step)"
            v-model="performed"
            :val="index"
            :disable="blocked(step, index)"
            :label="$t('physicalPlanner.steps.endReported')"
          />
        </template>
        <div class="text-caption">{{ words(State, step.state) }}</div>
        <PlanStepControls
          :control="step.control"
          :index="index"
          :check-required="checked.has(index)"
          :predecessors="predecessors.slice(0, index)"
          :subject="subjects[index]"
          :kind="kindOf(subjects[index])"
          :working="working"
          :editable="editable && !busy"
          :readiness="step.readiness"
          :checked-state="step.checkedState"
          :checked-reason="step.checkedReason"
          @change="emit('control', step, $event)"
        />
        <q-checkbox
          v-if="reportable(step)"
          v-model="notPerformed"
          :val="index"
          :disable="performed.includes(index)"
          :label="$t('physicalPlanner.steps.notPerformed')"
        />
        <div v-if="editable">
          <q-btn
            flat
            rounded
            no-caps
            color="negative"
            :disable="busy"
            :label="$t('physicalPlanner.steps.remove')"
            @click="emit('remove', index)"
          />
        </div>
      </q-item-section>
    </q-item>
  </q-list>
</template>
