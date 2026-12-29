<script setup lang="ts">
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import {
  EquipmentClaim,
  EquipmentReference,
  EquipmentAlternatives,
  QuantityRange,
  NullValue,
  type EquipmentAlternative,
  type Field,
} from '../generated/omloom/v1/contracts';
import { present } from '@/services/present';
import { requestMessage } from './api';
import { factName } from './equipment-fields';

const props = defineProps<{
  name: string;
  value?: Field | undefined;
  claimsOnly?: boolean;
  focused?: boolean;
  allowClear?: boolean;
  disabled?: boolean;
}>();
const emit = defineEmits<{ change: [value: Field | undefined]; valid: [value: boolean] }>();
const { t } = useI18n();

const REFERENCE_PARTS = ['issuer', 'key', 'basis'] as const;
const UNITS: Record<string, string> = {
  drive_bays: 'count',
  height: 'mm',
  width: 'mm',
  depth: 'mm',
  weight: 'g',
  power_rating: 'W',
};

const title = factName(props.name);
const unit = UNITS[props.name];
const current = props.value?.value;
const claim = current?.oneofKind === 'equipment' ? current.equipment : undefined;
const a = claim?.assertion;
const mode = ref(
  a?.oneofKind ??
    (current?.oneofKind === 'clear' && !props.focused
      ? 'clear'
      : current?.oneofKind === 'text' || current?.oneofKind === 'integer'
        ? 'known'
        : props.focused
          ? unit
            ? 'quantity'
            : 'known'
          : 'unknown'),
);
const known = ref(
  current?.oneofKind === 'text'
    ? current.text
    : current?.oneofKind === 'integer'
      ? String(current.integer)
      : '',
);
const basis = ref(claim?.basis ?? '');
const q = a?.oneofKind === 'quantity' ? a.quantity : undefined;
function decimal(n: bigint | undefined, scale: number) {
  if (n === undefined) return '';
  const s = n.toString().padStart(scale + 1, '0');
  return scale ? s.slice(0, -scale) + '.' + s.slice(-scale) : s;
}
const lower = ref(decimal(q?.lower, q?.scale ?? 0));
const upper = ref(decimal(q?.upper, q?.scale ?? 0));
const range = ref(!props.focused || (q !== undefined && q.lower !== q.upper));
const r = ref(EquipmentReference.create(a?.oneofKind === 'model' ? a.model : {}));
const alternatives = ref(
  EquipmentAlternatives.create(a?.oneofKind === 'alternatives' ? a.alternatives : {}),
);
const confidence = ref<'none' | 'score' | 'probability'>(
  alternatives.value.candidates.some((c) => c.probabilityPpm !== undefined)
    ? 'probability'
    : alternatives.value.candidates.some((c) => c.scorePpm !== undefined)
      ? 'score'
      : 'none',
);
const error = ref('');

const control = computed(() => ({ outlined: true, dense: true, disable: props.disabled }));
// Zero is an entered value: a complete set of alternatives leaves no unknown probability.
const required = [
  (value: string | number | null | undefined) =>
    (value !== '' && value !== null && value !== undefined) || t('equipmentField.required'),
];
const modes = computed(() => [
  {
    value: 'unknown',
    label: t(
      props.claimsOnly ? 'equipmentField.modes.unspecified' : 'equipmentField.modes.unknown',
    ),
  },
  ...(!props.claimsOnly && (!unit || props.name === 'drive_bays')
    ? [{ value: 'known', label: t('equipmentField.modes.known') }]
    : []),
  unit
    ? { value: 'quantity', label: t('equipmentField.modes.quantity') }
    : { value: 'alternatives', label: t('equipmentField.modes.alternatives') },
  ...(props.name === 'model' || props.name === 'variant'
    ? [{ value: 'model', label: t('equipmentField.modes.model') }]
    : []),
  ...((props.value || props.allowClear) && !props.claimsOnly
    ? [{ value: 'clear', label: t('equipmentField.modes.clear') }]
    : []),
]);
const confidences = computed(() =>
  (['none', 'score', 'probability'] as const).map((value) => ({
    value,
    label: t(`equipmentField.confidences.${value}`),
  })),
);

onMounted(() => emit('valid', true));
watch([mode, known, basis, lower, upper, range, r, alternatives, confidence], changed, {
  deep: true,
});

function addCandidate() {
  if (alternatives.value.candidates.length < 16) alternatives.value.candidates.push({ value: '' });
}
function addExclusion() {
  if (alternatives.value.excluded.length < 16)
    alternatives.value.excluded.push({ value: '', reason: '', coverage: '' });
}
function integer(value: string): bigint | undefined {
  if (value === '') return undefined;
  if (!/^\d+$/.test(value)) throw Error(t('equipmentField.errors.whole'));
  return boundedInteger(value);
}
function boundedInteger(value: string): bigint {
  const normalized = value.replace(/^0+(?=\d)/, '');
  if (normalized.length > 19) throw Error(t('equipmentField.errors.tooLarge'));
  const result = BigInt(normalized);
  if (result > 9223372036854775807n) throw Error(t('equipmentField.errors.tooLarge'));
  return result;
}
function quantity() {
  const values = [lower.value, range.value ? upper.value : lower.value];
  if (values.every((v) => v === '') || values.some((v) => v !== '' && !/^\d+(\.\d{1,6})?$/.test(v)))
    throw Error(t('equipmentField.errors.bound'));
  const scale = Math.max(
    ...values.map((v) => (v.includes('.') ? v.length - v.indexOf('.') - 1 : 0)),
  );
  if (unit === 'count' && scale) throw Error(t('equipmentField.errors.wholeBays'));
  const fixed = (s: string) =>
    s === ''
      ? undefined
      : boundedInteger(
          (s.includes('.') ? s : s + '.')
            .replace('.', '')
            .padEnd((s.split('.')[0]?.length ?? 0) + scale, '0'),
        );
  return QuantityRange.create(
    present({ lower: fixed(values[0]!), upper: fixed(values[1]!), unit, scale }),
  );
}
/** Reads decimal text into parts per million; `places` moves the decimal point. */
function numeric(
  input: string | number | null,
  places: number,
  set: (value: number | undefined) => void,
) {
  const text = String(input ?? '');
  const max = 10 ** (6 - places);
  if (
    text !== '' &&
    (!new RegExp(`^\\d+(\\.\\d{1,${places}})?$`).test(text) || Number(text) > max)
  ) {
    error.value = t('equipmentField.errors.decimal', { max });
    emit('valid', false);
    return;
  }
  const [whole, fraction = ''] = text.split('.');
  set(text === '' ? undefined : Number(whole + fraction.padEnd(places, '0')));
  // Returning to the last accepted value changes nothing, yet the refusal must go.
  changed();
}
function setProbability(value: string | number | null, candidate: EquipmentAlternative) {
  numeric(value, 4, (ppm) => {
    if (ppm === undefined) delete candidate.probabilityPpm;
    else candidate.probabilityPpm = ppm;
  });
}
function setScore(value: string | number | null, candidate: EquipmentAlternative) {
  numeric(value, 6, (ppm) => {
    if (ppm === undefined) delete candidate.scorePpm;
    else candidate.scorePpm = ppm;
  });
}
function setResidual(value: string | number | null) {
  numeric(value, 4, (ppm) => {
    if (ppm === undefined) delete alternatives.value.residualPpm;
    else alternatives.value.residualPpm = ppm;
  });
}
/**
 * A number, never its text: an input stays silent about typed text that equals its value,
 * and typing the accepted value again must clear the refusal of what stood there in between.
 */
const shown = (ppm: number | undefined, places: number) =>
  ppm === undefined ? '' : ppm / 10 ** places;
function validateValueBytes(value: EquipmentAlternatives) {
  const encoder = new TextEncoder();
  const scratch = new Uint8Array(160);
  for (const { value: text } of [...value.candidates, ...value.excluded]) {
    if (encoder.encodeInto(text, scratch).read !== text.length)
      throw Error(t('equipmentField.errors.bytes'));
  }
}
function changed() {
  error.value = '';
  emit('valid', true);
  try {
    if (mode.value === 'unknown') {
      emit('change', undefined);
      return;
    }
    if (mode.value === 'clear') {
      emit('change', {
        name: props.name,
        value: { oneofKind: 'clear', clear: NullValue.NULL_VALUE },
      });
      return;
    }
    if (mode.value === 'known') {
      if (known.value.trim() === '') throw Error(t('equipmentField.errors.known'));
      if (props.name === 'drive_bays') {
        const count = integer(known.value);
        if (count === undefined) throw Error(t('equipmentField.errors.count'));
        emit('change', { name: props.name, value: { oneofKind: 'integer', integer: count } });
      } else emit('change', { name: props.name, value: { oneofKind: 'text', text: known.value } });
      return;
    }
    let assertion: EquipmentClaim['assertion'];
    if (mode.value === 'quantity') assertion = { oneofKind: 'quantity', quantity: quantity() };
    else if (mode.value === 'model') assertion = { oneofKind: 'model', model: r.value };
    else {
      validateValueBytes(alternatives.value);
      const set = EquipmentAlternatives.clone(alternatives.value);
      for (const c of set.candidates) {
        if (confidence.value !== 'probability') delete c.probabilityPpm;
        if (confidence.value !== 'score') delete c.scorePpm;
      }
      if (confidence.value !== 'probability') {
        delete set.calibrationBasis;
        delete set.residualPpm;
      }
      assertion = { oneofKind: 'alternatives', alternatives: set };
    }
    emit('change', {
      name: props.name,
      value: {
        oneofKind: 'equipment',
        equipment: EquipmentClaim.create({ basis: basis.value, assertion }),
      },
    });
  } catch (e) {
    error.value = requestMessage(e);
    emit('valid', false);
  }
}
</script>

<template>
  <q-card flat bordered role="group" class="q-my-md" :aria-label="title">
    <q-card-section class="q-gutter-y-sm">
      <div class="text-subtitle2">{{ title }}</div>
      <q-select
        v-model="mode"
        v-bind="control"
        emit-value
        map-options
        :label="$t('equipmentField.knowledge', { title })"
        :options="modes"
      />
      <q-input
        v-if="mode === 'known'"
        v-model="known"
        v-bind="control"
        data-fact-value
        :label="$t('equipmentField.known', { title })"
        :maxlength="name === 'model' ? 512 : 160"
        :rules="required"
        lazy-rules
      />
      <template v-if="!['known', 'unknown', 'clear'].includes(mode)">
        <template v-if="mode === 'quantity'">
          <p>{{ $t('equipmentField.quantityHint', { unit }) }}</p>
          <q-checkbox
            v-if="focused"
            v-model="range"
            :disable="disabled"
            :label="$t('equipmentField.range')"
          />
          <q-input
            v-model="lower"
            v-bind="control"
            data-fact-value
            inputmode="decimal"
            :label="$t(range ? 'equipmentField.minimum' : 'equipmentField.exact', { title })"
          />
          <q-input
            v-if="range"
            v-model="upper"
            v-bind="control"
            inputmode="decimal"
            :label="$t('equipmentField.maximum', { title })"
          />
        </template>
        <q-input
          v-model="basis"
          v-bind="control"
          maxlength="512"
          :label="$t('equipmentField.basis', { title })"
          :rules="required"
          lazy-rules
        />
        <template v-if="mode === 'model'">
          <q-input
            v-model="r.issuer"
            v-bind="control"
            maxlength="160"
            :label="$t('equipmentField.modelIssuer')"
            :rules="required"
            lazy-rules
          />
          <q-input
            v-model="r.key"
            v-bind="control"
            maxlength="160"
            :label="$t('equipmentField.modelKey')"
            :rules="required"
            lazy-rules
          />
          <q-input
            v-model="r.basis"
            v-bind="control"
            maxlength="160"
            :label="$t('equipmentField.modelBasis')"
            :rules="required"
            lazy-rules
          />
          <p>{{ $t('equipmentField.modelHint') }}</p>
        </template>
        <template v-if="mode === 'alternatives'">
          <p>{{ $t('equipmentField.alternativesHint') }}</p>
          <q-select
            v-model="confidence"
            v-bind="control"
            emit-value
            map-options
            :label="$t('equipmentField.confidence', { title })"
            :options="confidences"
          />
          <q-input
            v-model="alternatives.domain"
            v-bind="control"
            maxlength="256"
            :label="$t('equipmentField.domain', { title })"
            :rules="confidence === 'none' ? [] : required"
            reactive-rules
            lazy-rules
          />
          <q-checkbox
            v-model="alternatives.exhaustive"
            :disable="disabled"
            :label="$t('equipmentField.exhaustive', { title })"
          />
          <q-card v-for="(c, i) in alternatives.candidates" :key="'candidate/' + i" flat bordered>
            <q-card-section class="q-gutter-y-sm">
              <q-input
                v-model="c.value"
                v-bind="control"
                maxlength="160"
                :label="$t('equipmentField.possible', { title, number: i + 1 })"
                :rules="required"
                lazy-rules
              />
              <q-input
                v-if="confidence === 'probability'"
                v-bind="control"
                inputmode="decimal"
                :model-value="shown(c.probabilityPpm, 4)"
                :label="$t('equipmentField.probability', { number: i + 1 })"
                :rules="required"
                lazy-rules
                @update:model-value="setProbability($event, c)"
              />
              <q-input
                v-if="confidence === 'score'"
                v-bind="control"
                inputmode="decimal"
                :model-value="shown(c.scorePpm, 6)"
                :label="$t('equipmentField.score', { number: i + 1 })"
                :rules="required"
                lazy-rules
                @update:model-value="setScore($event, c)"
              />
              <q-expansion-item
                v-if="c.reference"
                :label="$t('equipmentField.candidate.title')"
                header-class="q-px-none"
              >
                <q-input
                  v-for="part in REFERENCE_PARTS"
                  :key="part"
                  v-model="c.reference[part]"
                  v-bind="control"
                  maxlength="160"
                  :label="$t(`equipmentField.candidate.${part}`, { number: i + 1 })"
                  :rules="required"
                  lazy-rules
                />
                <q-btn
                  flat
                  no-caps
                  color="primary"
                  :disable="disabled"
                  :label="$t('equipmentField.candidate.remove', { number: i + 1 })"
                  @click="delete c.reference"
                />
              </q-expansion-item>
            </q-card-section>
            <q-card-actions>
              <q-btn
                v-if="!c.reference"
                flat
                no-caps
                color="primary"
                :disable="disabled"
                :label="$t('equipmentField.candidate.add', { number: i + 1 })"
                @click="c.reference = EquipmentReference.create()"
              />
              <q-btn
                flat
                no-caps
                color="negative"
                :disable="disabled"
                :label="$t('equipmentField.removeCandidate', { number: i + 1 })"
                @click="alternatives.candidates.splice(i, 1)"
              />
            </q-card-actions>
          </q-card>
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            icon="add"
            :label="$t('equipmentField.addPossible', { title })"
            :disable="disabled || alternatives.candidates.length >= 16"
            @click="addCandidate"
          />
          <template v-if="confidence === 'probability'">
            <q-input
              v-model="alternatives.calibrationBasis"
              v-bind="control"
              maxlength="256"
              :label="$t('equipmentField.calibration', { title })"
              :rules="required"
              lazy-rules
            />
            <q-input
              v-bind="control"
              inputmode="decimal"
              :model-value="shown(alternatives.residualPpm, 4)"
              :label="$t('equipmentField.residual', { title })"
              :rules="required"
              lazy-rules
              @update:model-value="setResidual"
            />
            <p>{{ $t('equipmentField.probabilityHint') }}</p>
          </template>
          <q-card v-for="(e, i) in alternatives.excluded" :key="'excluded/' + i" flat bordered>
            <q-card-section class="q-gutter-y-sm">
              <q-input
                v-model="e.value"
                v-bind="control"
                maxlength="160"
                :label="$t('equipmentField.excluded', { title, number: i + 1 })"
                :rules="required"
                lazy-rules
              />
              <q-input
                v-model="e.reason"
                v-bind="control"
                maxlength="512"
                :label="$t('equipmentField.reason', { number: i + 1 })"
                :rules="required"
                lazy-rules
              />
              <q-input
                v-model="e.coverage"
                v-bind="control"
                maxlength="256"
                :label="$t('equipmentField.coverage', { number: i + 1 })"
                :rules="required"
                lazy-rules
              />
              <q-expansion-item
                v-if="e.reference"
                :label="$t('equipmentField.exclusion.title')"
                header-class="q-px-none"
              >
                <q-input
                  v-for="part in REFERENCE_PARTS"
                  :key="part"
                  v-model="e.reference[part]"
                  v-bind="control"
                  maxlength="160"
                  :label="$t(`equipmentField.exclusion.${part}`, { number: i + 1 })"
                  :rules="required"
                  lazy-rules
                />
                <q-btn
                  flat
                  no-caps
                  color="primary"
                  :disable="disabled"
                  :label="$t('equipmentField.exclusion.remove', { number: i + 1 })"
                  @click="delete e.reference"
                />
              </q-expansion-item>
            </q-card-section>
            <q-card-actions>
              <q-btn
                v-if="!e.reference"
                flat
                no-caps
                color="primary"
                :disable="disabled"
                :label="$t('equipmentField.exclusion.add', { number: i + 1 })"
                @click="e.reference = EquipmentReference.create()"
              />
              <q-btn
                flat
                no-caps
                color="negative"
                :disable="disabled"
                :label="$t('equipmentField.removeExclusion', { number: i + 1 })"
                @click="alternatives.excluded.splice(i, 1)"
              />
            </q-card-actions>
          </q-card>
          <q-btn
            outline
            rounded
            no-caps
            color="primary"
            icon="add"
            :label="$t('equipmentField.addExcluded', { title })"
            :disable="disabled || alternatives.excluded.length >= 16"
            @click="addExclusion"
          />
        </template>
      </template>
      <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
        error
      }}</q-banner>
    </q-card-section>
  </q-card>
</template>
