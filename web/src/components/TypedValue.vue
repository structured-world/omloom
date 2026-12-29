<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { model, requestMessage, typedField } from './api';
import { softwareChoiceLabel } from './software-fields';
import { useRules } from '@/composables/use-rules';

const props = defineProps<{
  field: { id: string; type: model.FieldType; choices?: readonly string[] };
  label: string;
  required?: boolean;
  refused?: string | undefined;
}>();
const value = defineModel<string>({ required: true });
const { t } = useI18n();
const { chosen } = useRules();

const options = computed(() =>
  props.field.type === model.FieldType.BOOLEAN
    ? [
        { value: 'true', label: t('typedValue.true') },
        { value: 'false', label: t('typedValue.false') },
      ]
    : (props.field.choices ?? []).map((choice) => ({
        value: choice,
        label: softwareChoiceLabel(props.field.id, choice),
      })),
);

function typed(entered: string): true | string {
  if (props.required && !entered) return t('rules.required');
  try {
    typedField(props.field.id, props.field.type, entered);
    return true;
  } catch (e) {
    return requestMessage(e);
  }
}
</script>

<template>
  <q-select
    v-if="options.length"
    v-model="value"
    outlined
    dense
    emit-value
    map-options
    lazy-rules
    :label="label"
    :options="options"
    :rules="chosen"
    :error="refused ? true : null"
    :error-message="refused"
  />
  <!-- Integer text goes directly to BigInt; number inputs round valid int64 values. -->
  <q-input
    v-else
    v-model="value"
    outlined
    dense
    lazy-rules
    maxlength="2048"
    :label="label"
    :stack-label="field.type === model.FieldType.DATE"
    :type="field.type === model.FieldType.DATE ? 'date' : 'text'"
    :inputmode="field.type === model.FieldType.INTEGER ? 'numeric' : undefined"
    :rules="[typed]"
    :error="refused ? true : null"
    :error-message="refused"
  />
</template>
