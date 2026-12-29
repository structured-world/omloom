<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useQuasar } from 'quasar';
import { useI18n } from 'vue-i18n';
import { enumLabel, model } from './api';

const props = defineProps<{
  hypothesis?: model.PhysicalReplacementHypothesis | undefined;
  feedback?: model.PhysicalReplacementFeedback | undefined;
  disabled: boolean;
  saved: boolean;
}>();
const emit = defineEmits<{
  inspect: [];
  judge: [
    decision: model.PhysicalReplacementDecision,
    reason: model.PhysicalReplacementReason,
    basis: string,
  ];
}>();
const $q = useQuasar();
const { t } = useI18n();
const {
  PhysicalReplacementReason: Reason,
  PhysicalReplacementDecision: Decision,
  PhysicalReplacementStrength: Strength,
} = model;

const PHONE_WIDTH = 700;
const DECISIONS = [
  { value: Decision.CONFIRMED, name: 'confirm' },
  { value: Decision.REJECTED, name: 'reject' },
  { value: Decision.DEFERRED, name: 'defer' },
] as const;
const button = { rounded: true, noCaps: true, color: 'primary' };

const opened = ref(false);
const reason = ref(Reason.UNSPECIFIED);
const reasons = computed(() =>
  Object.values(Reason)
    .filter((value) => typeof value === 'number')
    .map((value) => ({
      value,
      label:
        value === Reason.UNSPECIFIED
          ? t('replacementReview.noReason')
          : enumLabel(Reason, value).replaceAll('_', ' '),
    })),
);
const until = computed(
  () => props.feedback && new Date(Number(props.feedback.untilMs)).toLocaleString(),
);

type Screen = 'evidence' | 'decision' | 'result';
const screen = ref<Screen>('evidence');
// A phone shows one screen at a time, a wider page all of them.
const phone = computed(() => $q.screen.width <= PHONE_WIDTH);
const shows = (name: Screen) => !phone.value || screen.value === name;
watch(
  [
    () =>
      props.feedback &&
      `${props.feedback.decision}/${props.feedback.reason}/${props.feedback.basis}`,
    () => props.hypothesis !== undefined,
  ],
  ([judged, evidence], previous) => {
    if (judged !== previous[0] || !evidence)
      screen.value = judged === undefined ? 'evidence' : 'result';
  },
  { immediate: true },
);
</script>

<template>
  <q-card flat bordered class="replacement-review q-my-md" :data-screen="screen">
    <q-expansion-item v-model="opened" :label="$t('replacementReview.title')">
      <div v-if="opened" class="q-pa-md q-gutter-y-md text-break">
        <section v-if="shows('evidence')" class="q-gutter-y-sm">
          <p class="text-grey-8">{{ $t('replacementReview.hint') }}</p>
          <q-btn
            v-bind="button"
            outline
            :disable="disabled || !saved"
            :label="$t('replacementReview.explain')"
            @click="emit('inspect')"
          />
          <p v-if="!saved">{{ $t('replacementReview.saveFirst') }}</p>
          <template v-if="hypothesis">
            <h4 class="text-subtitle1 text-weight-medium q-my-sm">
              {{ $t(`replacementReview.strengths.${Strength[hypothesis.strength]}`) }}
            </h4>
            <p>{{ hypothesis.explanation }}</p>
            <div class="text-caption">
              {{ $t('replacementReview.rule', { rule: hypothesis.rule }) }}
            </div>
            <q-btn
              v-if="phone"
              v-bind="button"
              flat
              :label="$t('replacementReview.toDecision')"
              @click="screen = 'decision'"
            />
          </template>
        </section>
        <section v-if="hypothesis && shows('decision')" class="q-gutter-y-sm">
          <q-btn
            v-if="phone"
            v-bind="button"
            flat
            :label="$t('replacementReview.toEvidence')"
            @click="screen = 'evidence'"
          />
          <q-select
            v-model="reason"
            outlined
            dense
            emit-value
            map-options
            :options="reasons"
            :label="$t('replacementReview.reason')"
          />
          <div class="row q-gutter-sm">
            <q-btn
              v-for="{ value, name } in DECISIONS"
              :key="value"
              v-bind="button"
              outline
              :disable="disabled || !saved"
              :label="$t(`replacementReview.${name}`)"
              @click="emit('judge', value, reason, hypothesis.basis)"
            />
          </div>
        </section>
        <section v-if="feedback && shows('result')" class="q-gutter-y-sm">
          <p>
            {{
              $t('replacementReview.judgment', {
                decision: enumLabel(Decision, feedback.decision),
                until,
              })
            }}
            <template v-if="hypothesis && hypothesis.basis !== feedback.basis">{{
              $t('replacementReview.outdated')
            }}</template>
          </p>
          <q-btn
            v-if="phone"
            v-bind="button"
            flat
            :label="$t('replacementReview.toJudgment')"
            @click="screen = hypothesis ? 'decision' : 'evidence'"
          />
        </section>
      </div>
    </q-expansion-item>
  </q-card>
</template>
