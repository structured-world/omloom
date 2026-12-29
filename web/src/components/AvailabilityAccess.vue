<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, model, requestMessage } from './api';
import { millimetres } from './physical-units';

const { t } = useI18n();
const AXES = ['x', 'y', 'z'] as const;
const STATES: Partial<Record<model.RequirementState, 'available' | 'notOffered'>> = {
  [model.RequirementState.SATISFIED]: 'available',
  [model.RequirementState.FAILED]: 'notOffered',
};

const id = ref('');
const busy = ref(false);
const error = ref('');
const view = ref<model.PhysicalView>();
const offer = computed(() => view.value?.offers[0]);
const required = [(value: string) => !!value || t('availability.required')];
let generation = 0;

// An answer about another profile must not stay beside the new ID.
watch(
  id,
  () => {
    generation++;
    view.value = undefined;
    error.value = '';
  },
  { flush: 'sync' },
);

async function read() {
  if (busy.value) return;
  busy.value = true;
  error.value = '';
  view.value = undefined;
  const request = generation;
  try {
    const result = await call(
      {
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'availability', availability: { id: id.value } } },
      },
      model.WorkingContext.create(),
    );
    if (request !== generation) return;
    if (result.oneofKind !== 'physical') throw Error(t('availability.unavailable'));
    view.value = result.physical;
  } catch (e) {
    if (request === generation) error.value = requestMessage(e);
  } finally {
    busy.value = false;
  }
}
</script>

<template>
  <q-card flat bordered class="availability-access q-my-md">
    <q-expansion-item :label="$t('availability.title')">
      <q-card-section class="q-gutter-y-md">
        <p>{{ $t('availability.hint') }}</p>
        <q-form class="row items-start q-col-gutter-sm" @submit="read">
          <div class="col-12 col-sm-6">
            <q-input
              v-model="id"
              outlined
              dense
              maxlength="36"
              :label="$t('availability.id')"
              :rules="required"
              lazy-rules
            />
          </div>
          <div>
            <q-btn
              type="submit"
              outline
              rounded
              no-caps
              color="primary"
              :loading="busy"
              :label="$t('availability.check')"
            />
          </div>
        </q-form>
        <p v-if="busy" role="status">{{ $t('availability.checking') }}</p>
        <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{
          error
        }}</q-banner>
        <section v-if="view && offer" class="text-break" :aria-label="$t('availability.result')">
          <h3>{{ offer.name }}</h3>
          <p role="status">{{ $t(`availability.${STATES[view.state] ?? 'unknown'}`) }}</p>
          <q-list dense>
            <template v-for="axis in AXES" :key="axis">
              <q-item v-if="offer.region?.[axis]" class="q-px-none">
                <q-item-section>
                  <q-item-label caption>{{
                    $t('availability.region', { axis: axis.toUpperCase() })
                  }}</q-item-label>
                  <q-item-label
                    >{{ millimetres(offer.region[axis].startUm) }} +
                    {{ millimetres(offer.region[axis].lengthUm) }}</q-item-label
                  >
                </q-item-section>
              </q-item>
            </template>
            <q-item class="q-px-none">
              <q-item-section>
                <q-item-label caption>{{ $t('availability.revision') }}</q-item-label>
                <q-item-label>{{ view.revision.toString() }}</q-item-label>
              </q-item-section>
            </q-item>
          </q-list>
          <p>{{ $t('availability.withheld') }}</p>
        </section>
      </q-card-section>
    </q-expansion-item>
  </q-card>
</template>
