<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import Dialog from './FormDialog.vue';
import { display, EffectOutcome, type model } from './api';

const props = defineProps<{
  request: model.OwnerRequestState;
  resource: string;
  definitions: model.Definition[];
  busy: boolean;
  /** The account behind this request was not read again after the last change. */
  outdated: boolean;
  error: string;
  canApprove: boolean;
  canReport: boolean;
}>();
const emit = defineEmits<{
  close: [];
  refresh: [];
  approve: [];
  report: [outcome: EffectOutcome];
}>();
const { t } = useI18n();

const outcomes = [
  EffectOutcome.UNKNOWN,
  EffectOutcome.CONFIRMED,
  EffectOutcome.CONFIRMED_NO_EFFECT,
].map((value) => ({ value, label: t(`account.request.outcomes.${EffectOutcome[value]}`) }));
const outcome = ref<EffectOutcome | null>(null);
// An outcome chosen for one request must not be reported for another.
watch(
  () => props.request.operation?.operationId,
  () => {
    outcome.value = null;
  },
);

const change = computed(() =>
  props.request.change === 'change-properties'
    ? t('account.request.propertyChange')
    : props.request.change,
);
function fieldName(name: string) {
  return (
    props.definitions.find((definition) => definition.id === name)?.name ??
    (name === 'dns_name' ? t('account.request.dnsName') : name)
  );
}
</script>

<template>
  <Dialog :title="$t('account.request.title')" :dismissible="!busy" @close="emit('close')">
    <q-form @submit="outcome !== null && emit('report', outcome)">
      <q-card-section class="q-gutter-y-md text-break">
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <p>{{ $t('account.request.summary', { change, resource }) }}</p>
        <q-btn
          v-if="outdated && !busy"
          outline
          rounded
          no-caps
          color="primary"
          :label="$t('account.request.refresh')"
          @click="emit('refresh')"
        />
        <q-list separator>
          <q-item v-for="argument in request.arguments" :key="argument.name" class="q-px-none">
            <q-item-section>
              <q-item-label caption>{{ fieldName(argument.name) }}</q-item-label>
              <q-item-label>{{ display(argument) }}</q-item-label>
            </q-item-section>
          </q-item>
        </q-list>
        <p>
          {{
            $t('account.request.basis', {
              revision: request.operation?.inventoryRevision.toString(),
            })
          }}
        </p>
        <p>
          {{
            $t('account.request.validUntil', {
              time: new Date(Number(request.expiresAtMs)).toLocaleString(),
            })
          }}
        </p>
        <p v-if="!request.argumentsComplete" class="text-grey-8">
          {{ $t('account.request.incomplete') }}
        </p>
        <q-banner v-if="request.ownerReported" rounded class="bg-warning text-dark">{{
          $t('account.request.reported')
        }}</q-banner>
        <p v-else>
          {{ $t(request.approved ? 'account.request.approved' : 'account.request.waiting') }}
        </p>
        <q-select
          v-if="request.approved && canReport"
          v-model="outcome"
          outlined
          dense
          emit-value
          map-options
          :options="outcomes"
          :label="$t('account.request.outcome')"
        />
      </q-card-section>
      <q-card-actions v-if="request.approved ? canReport : canApprove" align="right">
        <q-btn
          v-if="request.approved"
          type="submit"
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || outdated || outcome === null"
          :label="$t('account.request.report')"
        />
        <q-btn
          v-else
          unelevated
          rounded
          no-caps
          color="primary"
          :disable="busy || outdated"
          :label="$t('account.request.approve')"
          @click="emit('approve')"
        />
      </q-card-actions>
    </q-form>
  </Dialog>
</template>
