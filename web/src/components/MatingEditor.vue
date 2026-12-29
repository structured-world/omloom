<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { model } from './api';
import { useRules } from '@/composables/use-rules';

const value = defineModel<model.PhysicalMating | undefined>();
defineProps<{ disable?: boolean }>();
const { t } = useI18n();
const { required, chosen } = useRules();

const { PhysicalMatingRole: Role } = model;
const control = { outlined: true, dense: true, maxlength: 160, lazyRules: true };
const sides = [Role.SIDE_A, Role.SIDE_B, Role.SELF_MATING].map((side) => ({
  value: side,
  label: t(`physical.mating.sides.${Role[side]}`),
}));

const enabled = computed({
  get: () => value.value !== undefined,
  set: (on) => {
    value.value = on
      ? model.PhysicalMating.create({ profile: { issuer: '', key: '', basis: '' } })
      : undefined;
  },
});
// An undeclared side is a missing choice, never one of the offered sides.
const side = computed({
  get: () => value.value?.role || null,
  set: (role) => {
    if (value.value) value.value.role = role ?? Role.UNSPECIFIED;
  },
});
</script>

<template>
  <q-card flat bordered role="group" :aria-label="$t('physical.mating.title')">
    <q-card-section class="q-gutter-y-sm">
      <h4 class="q-mb-none">{{ $t('physical.mating.title') }}</h4>
      <q-checkbox v-model="enabled" :disable="disable" :label="$t('physical.mating.known')" />
      <template v-if="value?.profile">
        <p class="text-grey-8">{{ $t('physical.mating.hint') }}</p>
        <q-input
          v-model="value.profile.issuer"
          v-bind="control"
          :disable="disable"
          :label="$t('physical.mating.issuer')"
          :rules="required"
        />
        <q-input
          v-model="value.profile.key"
          v-bind="control"
          :disable="disable"
          :label="$t('physical.mating.contract')"
          :rules="required"
        />
        <q-input
          v-model="value.profile.basis"
          v-bind="control"
          :disable="disable"
          :label="$t('physical.mating.basis')"
          :rules="required"
        />
        <q-select
          v-model="side"
          outlined
          dense
          emit-value
          map-options
          lazy-rules
          :disable="disable"
          :options="sides"
          :label="$t('physical.mating.side')"
          :rules="chosen"
        />
      </template>
    </q-card-section>
  </q-card>
</template>
