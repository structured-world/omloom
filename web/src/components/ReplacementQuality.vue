<script setup lang="ts">
import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { enumLabel, model } from './api';

defineProps<{
  buckets?: model.PhysicalReplacementQuality[] | undefined;
  next?: string | undefined;
  disabled: boolean;
}>();
const emit = defineEmits<{ load: [after?: string] }>();
const { t } = useI18n();

const button = { outline: true, rounded: true, noCaps: true, color: 'primary' };
const words = (names: Record<number, string>, value: number) =>
  enumLabel(names, value).replaceAll('_', ' ');
const opened = ref(false);

function describe(bucket: model.PhysicalReplacementQuality) {
  return t('replacementReview.quality.bucket', {
    component: t(`physical.components.${model.PhysicalComponentKind[bucket.componentKind]}`),
    rule: bucket.rule,
    strength: bucket.strength,
    decision: words(model.PhysicalReplacementDecision, bucket.decision),
    reason: words(model.PhysicalReplacementReason, bucket.reason),
    count: bucket.count.toString(),
    until: new Date(Number(bucket.untilMs)).toLocaleString(),
  });
}
</script>

<template>
  <q-card flat bordered class="q-my-md">
    <q-expansion-item v-model="opened" :label="$t('replacementReview.quality.title')">
      <div v-if="opened" class="q-pa-md q-gutter-y-md text-break">
        <p class="text-grey-8">{{ $t('replacementReview.quality.hint') }}</p>
        <q-btn
          v-bind="button"
          :disable="disabled"
          :label="$t('replacementReview.quality.load')"
          @click="emit('load')"
        />
        <p v-if="buckets?.length === 0">{{ $t('replacementReview.quality.empty') }}</p>
        <q-list v-if="buckets?.length" separator>
          <q-item v-for="(bucket, index) in buckets" :key="index" class="q-px-none"
            ><q-item-section>{{ describe(bucket) }}</q-item-section></q-item
          >
        </q-list>
        <q-btn
          v-if="next"
          v-bind="button"
          :disable="disabled"
          :label="$t('replacementReview.quality.next')"
          @click="emit('load', next)"
        />
      </div>
    </q-expansion-item>
  </q-card>
</template>
