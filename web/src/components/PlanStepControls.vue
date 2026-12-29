<script setup lang="ts">
import { computed, defineAsyncComponent, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { model, enumLabel, input, type AssetKind, type AssetRef } from './api';
import RequirementsPanel from './RequirementsPanel.vue';
import BindingCheck from './BindingCheck.vue';
const PowerPathsPanel = defineAsyncComponent(() => import('./PowerPathsPanel.vue'));

const props = defineProps<{
  control?: model.PlanControl | undefined;
  index: number;
  checkRequired: boolean;
  predecessors: { title: string; hasCheck: boolean }[];
  subject?: AssetRef | undefined;
  kind?: AssetKind | undefined;
  working: model.WorkingContext;
  editable: boolean;
  readiness: model.PlanReadiness;
  checkedState?: model.RequirementState | undefined;
  checkedReason?: model.RequirementReason | undefined;
}>();
const emit = defineEmits<{ change: [control: model.PlanControl] }>();
const { t } = useI18n();

const READINESS: Record<
  model.PlanReadiness,
  'unspecified' | 'ready' | 'waiting' | 'unselected' | 'complete'
> = {
  [model.PlanReadiness.UNSPECIFIED]: 'unspecified',
  [model.PlanReadiness.READY]: 'ready',
  [model.PlanReadiness.WAITING]: 'waiting',
  [model.PlanReadiness.UNSELECTED]: 'unselected',
  [model.PlanReadiness.COMPLETE]: 'complete',
};
const TRIGGERS = [
  { value: model.PlanTrigger.REPORTED, name: 'reported' },
  { value: model.PlanTrigger.SATISFIED, name: 'satisfied' },
  { value: model.PlanTrigger.FAILED, name: 'failed' },
] as const;

const previous = ref<number | null>(null);
const when = ref(model.PlanTrigger.REPORTED);
const error = ref('');
const steps = computed(() =>
  props.predecessors.map((entry, step) => ({
    value: step,
    label: t('requirements.step.predecessor', { number: step + 1, title: entry.title }),
  })),
);
const triggers = computed(() =>
  TRIGGERS.map(({ value, name }) => ({ value, label: t(`requirements.step.triggers.${name}`) })),
);
const words = (names: Record<number, string>, value: number) =>
  enumLabel(names, value).replaceAll('_', ' ');

function current() {
  return props.control ? model.PlanControl.create(props.control) : model.PlanControl.create();
}
function add() {
  error.value = '';
  const step = previous.value;
  if (step === null || step >= props.index) return;
  if (when.value !== model.PlanTrigger.REPORTED && !props.predecessors[step]?.hasCheck) {
    error.value = t('requirements.step.needsCheck');
    return;
  }
  const control = current();
  if (control.after.some((d) => d.step === step)) {
    error.value = t('requirements.step.duplicate');
    return;
  }
  control.after.push({ step, when: when.value });
  emit('change', control);
}
function remove(index: number) {
  const control = current();
  control.after.splice(index, 1);
  emit('change', control);
}
function condition(check?: model.EvaluateRequirements) {
  const control = current();
  if (check) control.check = check;
  else delete control.check;
  emit('change', control);
}
</script>

<template>
  <section
    class="step-controls q-gutter-y-sm q-my-md text-break"
    :aria-label="$t('requirements.step.label', { number: index + 1 })"
  >
    <p>
      {{
        $t('requirements.step.readiness', {
          number: index + 1,
          state: $t(`requirements.step.states.${READINESS[readiness]}`),
        })
      }}
    </p>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
      error
    }}</q-banner>
    <p v-if="!control?.after.length">{{ $t('requirements.step.independent') }}</p>
    <q-list v-else dense>
      <q-item v-for="(edge, i) in control.after" :key="edge.step" class="q-px-none">
        <q-item-section>{{
          $t('requirements.step.after', {
            number: edge.step + 1,
            trigger: words(model.PlanTrigger, edge.when),
          })
        }}</q-item-section>
        <q-item-section v-if="editable" side>
          <q-btn
            flat
            rounded
            no-caps
            color="negative"
            :label="$t('requirements.step.removePrerequisite')"
            @click="remove(i)"
          />
        </q-item-section>
      </q-item>
    </q-list>
    <div
      v-if="editable && index > 0"
      role="group"
      class="q-gutter-y-sm"
      :aria-label="$t('requirements.step.prerequisites')"
    >
      <q-select
        v-model="previous"
        outlined
        dense
        emit-value
        map-options
        :label="$t('requirements.step.preceding')"
        :options="steps"
      />
      <q-select
        v-model="when"
        outlined
        dense
        emit-value
        map-options
        :label="$t('requirements.step.when')"
        :options="triggers"
      />
      <q-btn
        outline
        rounded
        no-caps
        color="primary"
        :disable="previous === null"
        :label="$t('requirements.step.add')"
        @click="add"
      />
    </div>
    <template v-if="control?.check">
      <p>
        {{ $t('requirements.step.configured') }}
        <template v-if="checkedState === undefined">{{ $t('requirements.step.pending') }}</template>
        <template v-else-if="checkedReason === undefined">{{
          $t('requirements.step.result', { state: words(model.RequirementState, checkedState) })
        }}</template>
        <template v-else>{{
          $t('requirements.step.reasoned', {
            state: words(model.RequirementState, checkedState),
            reason: words(model.RequirementReason, checkedReason),
          })
        }}</template>
      </p>
      <template v-if="editable">
        <q-btn
          flat
          rounded
          no-caps
          color="negative"
          :disable="checkRequired"
          :label="$t('requirements.step.remove')"
          @click="condition()"
        />
        <p v-if="checkRequired">{{ $t('requirements.step.dependent') }}</p>
      </template>
      <q-list dense :aria-label="$t('requirements.step.postcondition')">
        <q-item v-for="(node, i) in control.check.nodes" :key="i" class="q-px-none">
          <q-item-section>
            <template v-if="node.expression.oneofKind === 'field'"
              >{{ node.expression.field.expected?.name }} ·
              {{ words(model.RequirementComparison, node.expression.field.comparison) }} ·
              {{ input(node.expression.field.expected) }} ·
              {{ words(model.RequirementLayer, node.expression.field.layer) }}</template
            >
            <template v-else-if="node.expression.oneofKind === 'powerPaths'">{{
              $t('requirements.step.power', {
                inputs: node.expression.powerPaths.sources.length,
                boundaries: node.expression.powerPaths.boundaries.length,
              })
            }}</template>
            <template v-else-if="node.expression.oneofKind === 'binding'">{{
              $t('requirements.step.binding', {
                revision: node.expression.binding.revision.toString(),
              })
            }}</template>
            <template v-else>{{ $t('requirements.step.group', { number: i + 1 }) }}</template>
          </q-item-section>
        </q-item>
      </q-list>
    </template>
    <RequirementsPanel
      v-if="editable && subject && kind !== undefined"
      :target="subject"
      :kind="kind"
      :working="working"
      plan
      @configure="condition"
    />
    <PowerPathsPanel
      v-if="editable && subject"
      :target="subject"
      :working="working"
      plan
      @configure="condition"
    />
    <BindingCheck
      v-if="editable && subject"
      :target="subject"
      :working="working"
      @configure="condition"
    />
  </section>
</template>

<style scoped>
.step-controls {
  border-left: 3px solid var(--line);
  padding-left: 12px;
}
</style>
