<script setup lang="ts">
import { computed } from 'vue';
import { enumLabel, model } from './api';

const props = defineProps<{ value: model.InterfaceAddressView }>();

const time = (at: bigint) => new Date(Number(at)).toLocaleString();
const facts = computed(() =>
  props.value.observations.flatMap(({ value: fact, observedAt }) =>
    fact
      ? [
          {
            address:
              fact.prefixLength === undefined
                ? fact.address
                : `${fact.address}/${fact.prefixLength}`,
            stability: enumLabel(model.AddressStability, fact.stability),
            state: enumLabel(model.AddressState, fact.state),
            observedAt,
          },
        ]
      : [],
  ),
);
</script>

<template>
  <section v-if="value.coverage" :aria-label="$t('resourceDetails.addresses.title')">
    <h3>{{ $t('resourceDetails.addresses.title') }}</h3>
    <p v-if="value.bindingUnresolved" class="text-grey-8">
      {{ $t('resourceDetails.addresses.unresolved') }}
    </p>
    <p class="text-grey-8">
      {{
        $t(
          value.coverage.complete
            ? 'resourceDetails.addresses.complete'
            : 'resourceDetails.addresses.partial',
          { source: value.coverage.source, time: time(value.coverage.observedAt) },
        )
      }}
    </p>
    <p v-if="!facts.length" class="text-grey-8">{{ $t('resourceDetails.addresses.none') }}</p>
    <q-list v-else separator>
      <q-item v-for="fact in facts" :key="fact.address" class="q-px-none">
        <q-item-section class="text-break">
          <q-item-label class="mono">{{ fact.address }}</q-item-label>
          <q-item-label caption>
            <i18n-t
              v-if="fact.observedAt !== undefined"
              keypath="resourceDetails.addresses.observed"
              scope="global"
            >
              <template #stability>{{ fact.stability }}</template>
              <template #state>{{ fact.state }}</template>
              <template #time
                ><time :datetime="new Date(Number(fact.observedAt)).toISOString()">{{
                  time(fact.observedAt)
                }}</time></template
              >
            </i18n-t>
            <template v-else>{{
              $t('resourceDetails.addresses.undated', {
                stability: fact.stability,
                state: fact.state,
              })
            }}</template>
          </q-item-label>
        </q-item-section>
      </q-item>
    </q-list>
  </section>
</template>
