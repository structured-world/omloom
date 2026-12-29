<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { parsePhoneNumberWithError } from 'libphonenumber-js/max';
import { model } from './api';
import { useRules } from '@/composables/use-rules';

const props = defineProps<{
  modelValue?: string | undefined;
  kind: model.LocatorKind;
  label: string;
  allowed?: model.LocatorKind[];
  /** What the server refused about the value. */
  refusal?: string | undefined;
}>();
const emit = defineEmits<{
  'update:modelValue': [value: string];
  'update:kind': [value: model.LocatorKind];
}>();
const { t } = useI18n();
const { optional } = useRules();

const control = { outlined: true, dense: true };
const { UNSPECIFIED, EMAIL, PHONE, WEB, DOMAIN } = model.LocatorKind;

const kinds = computed(() =>
  (props.allowed ?? [UNSPECIFIED, EMAIL, PHONE, WEB, DOMAIN]).map((value) => ({
    value,
    label: t(`locatorInput.kinds.${model.LocatorKind[value]}`),
  })),
);
const phoneRules = [(value: string | null) => !value || isPhone(value) || t('locatorInput.phone')];

function isPhone(value: string) {
  try {
    const number = parsePhoneNumberWithError(value, { extract: false });
    return number.isValid() && number.number === value;
  } catch {
    // The parser reports unfinished input as an error.
    return false;
  }
}
</script>

<template>
  <div class="q-gutter-y-md">
    <q-select
      :model-value="kind"
      v-bind="control"
      emit-value
      map-options
      :options="kinds"
      :label="$t('locatorInput.kind', { label })"
      @update:model-value="emit('update:kind', $event)"
    />
    <q-input
      :model-value="modelValue ?? ''"
      v-bind="control"
      :type="kind === PHONE ? 'tel' : 'text'"
      maxlength="512"
      :label="label"
      :hint="kind === UNSPECIFIED ? undefined : $t('locatorInput.hint')"
      :rules="kind === PHONE ? phoneRules : optional"
      lazy-rules
      reactive-rules
      :error="refusal ? true : null"
      :error-message="refusal"
      @update:model-value="emit('update:modelValue', String($event ?? ''))"
    />
  </div>
</template>
