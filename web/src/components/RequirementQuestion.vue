<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import type { QBtn } from 'quasar';
import { model, AssetKind } from './api';
import { equipmentFields, factName } from './equipment-fields';
import type { Field } from '../generated/omloom/v1/contracts';

const props = defineProps<{
  kind: AssetKind;
  busy: boolean;
  disabled?: boolean;
  plan?: boolean;
  initial?: model.FieldRequirement | undefined;
}>();
const emit = defineEmits<{
  check: [condition: Omit<model.FieldRequirement, 'target'>, label: string];
  change: [];
}>();
const { t } = useI18n();

const UNITS: Record<string, string> = {
  drive_bays: 'count',
  height: 'mm',
  width: 'mm',
  depth: 'mm',
  weight: 'g',
  power_rating: 'W',
};
const MAX_INTEGER = 9223372036854775807n;
const LAYERS = [
  { value: model.RequirementLayer.ACCEPTED, name: 'accepted' },
  { value: model.RequirementLayer.OBSERVED, name: 'observed' },
] as const;
const COMPARISONS = [
  { value: model.RequirementComparison.EQUAL, name: 'equal' },
  { value: model.RequirementComparison.MINIMUM, name: 'minimum' },
  { value: model.RequirementComparison.MAXIMUM, name: 'maximum' },
] as const;

const field = ref<string | null>(props.initial?.expected?.name ?? null);
const value = ref(initialValue());
/** Nothing is chosen while a measurement still needs a direction. */
const comparison = ref<model.RequirementComparison | null>(
  props.initial?.comparison ?? model.RequirementComparison.EQUAL,
);
const layer = ref(props.initial?.layer ?? model.RequirementLayer.ACCEPTED);
const checkButton = ref<QBtn>();
defineExpose({
  focusCheck() {
    const element: unknown = checkButton.value?.$el;
    if (element instanceof HTMLElement) element.focus();
  },
});

const unit = computed(() => (field.value === null ? undefined : UNITS[field.value]));
const numeric = computed(() => unit.value !== undefined);
const whole = computed(() => field.value === 'drive_bays');
const needsValue = computed(() => field.value !== 'description');
const control = computed(() => ({
  outlined: true,
  dense: true,
  disable: props.busy || props.disabled,
}));
const valueLabel = computed(() =>
  unit.value === undefined
    ? t('requirements.question.value')
    : t('requirements.question.measured', { unit: unit.value }),
);
const facts = computed(() =>
  (props.kind === AssetKind.PROVIDER_ACCOUNT
    ? ['delegation']
    : [...equipmentFields, 'description']
  ).map((name) => ({ value: name, label: factName(name) })),
);
const layers = computed(() =>
  LAYERS.map(({ value, name }) => ({ value, label: t(`requirements.question.layers.${name}`) })),
);
const comparisons = computed(() =>
  COMPARISONS.filter(({ name }) =>
    name === 'equal' ? !numeric.value || whole.value : numeric.value,
  ).map(({ value, name }) => ({ value, label: t(`requirements.question.comparisons.${name}`) })),
);
const delegations = computed(() => [
  { value: 'ACCOUNT_DELEGATION_SCOPED', label: t('requirements.question.delegations.scoped') },
  {
    value: 'ACCOUNT_DELEGATION_OWNER_ONLY',
    label: t('requirements.question.delegations.ownerOnly'),
  },
]);
const complete = computed(
  () => field.value !== null && (!needsValue.value || !!value.value) && comparison.value !== null,
);
const rules = [(text: string) => measurementProblem(text) ?? true];

function initialValue() {
  const initial = props.initial?.expected?.value;
  if (initial?.oneofKind === 'integer') return String(initial.integer);
  if (initial?.oneofKind === 'text') return initial.text;
  if (initial?.oneofKind !== 'equipment' || initial.equipment.assertion.oneofKind !== 'quantity')
    return '';
  const { lower, scale } = initial.equipment.assertion.quantity;
  if (lower === undefined) return '';
  const digits = lower.toString().padStart(scale + 1, '0');
  return scale ? digits.slice(0, -scale) + '.' + digits.slice(-scale) : digits;
}
watch([field, value, comparison, layer], () => {
  emit('change');
  if (!numeric.value) comparison.value = model.RequirementComparison.EQUAL;
  else if (!whole.value && comparison.value === model.RequirementComparison.EQUAL)
    comparison.value = null;
});

/** Says why the text is not a measurement; an empty field only keeps the check unavailable. */
function measurementProblem(text: string): string | undefined {
  if (!numeric.value || !text) return undefined;
  if (!/^\d+(\.\d{1,6})?$/.test(text)) return t('requirements.question.errors.measurement');
  if (whole.value && text.includes('.')) return t('requirements.question.errors.whole');
  if (BigInt(text.replace('.', '')) > MAX_INTEGER)
    return t('requirements.question.errors.tooLarge');
  return undefined;
}
function expectedValue(name: string): Field['value'] {
  if (unit.value === undefined) return { oneofKind: 'text', text: value.value };
  const fixed = BigInt(value.value.replace('.', ''));
  if (name === 'drive_bays') return { oneofKind: 'integer', integer: fixed };
  const scale = value.value.includes('.') ? value.value.length - value.value.indexOf('.') - 1 : 0;
  return {
    oneofKind: 'equipment',
    equipment: {
      basis: 'Requested constraint',
      assertion: {
        oneofKind: 'quantity',
        quantity: { lower: fixed, upper: fixed, unit: unit.value, scale },
      },
    },
  };
}
function check() {
  const name = field.value;
  const asked = COMPARISONS.find((entry) => entry.value === comparison.value);
  const evidence = LAYERS.find((entry) => entry.value === layer.value);
  if (!complete.value || name === null || !asked || !evidence || measurementProblem(value.value))
    return;
  const shown = value.value === '' ? t('requirements.question.empty') : value.value;
  const label = t('requirements.question.asked', {
    fact: factName(name),
    comparison: t(`requirements.question.askedComparisons.${asked.name}`),
    value: unit.value === undefined ? shown : `${shown} ${unit.value}`,
    layer: t(`requirements.question.askedLayers.${evidence.name}`),
  });
  emit(
    'check',
    {
      expected: { name, value: expectedValue(name) },
      comparison: asked.value,
      layer: evidence.value,
    },
    label,
  );
}
</script>

<template>
  <q-form class="requirement-question q-gutter-y-sm" @submit="check">
    <q-select
      v-model="field"
      v-bind="control"
      emit-value
      map-options
      :label="$t('requirements.question.fact')"
      :options="facts"
    />
    <q-select
      v-model="layer"
      v-bind="control"
      emit-value
      map-options
      :label="$t('requirements.question.layer')"
      :options="layers"
    />
    <q-select
      v-model="comparison"
      v-bind="control"
      emit-value
      map-options
      :label="$t('requirements.question.comparison')"
      :options="comparisons"
    />
    <q-select
      v-if="field === 'delegation'"
      v-model="value"
      v-bind="control"
      emit-value
      map-options
      :label="valueLabel"
      :options="delegations"
    />
    <q-input
      v-else
      v-model="value"
      v-bind="control"
      maxlength="160"
      :inputmode="numeric ? 'decimal' : 'text'"
      :label="valueLabel"
      :rules="rules"
      lazy-rules
      reactive-rules
    />
    <q-btn
      ref="checkButton"
      type="submit"
      outline
      rounded
      no-caps
      color="primary"
      :disable="busy || disabled || !complete"
      :label="$t(`requirements.question.${busy ? 'checking' : plan ? 'use' : 'check'}`)"
    />
  </q-form>
</template>
