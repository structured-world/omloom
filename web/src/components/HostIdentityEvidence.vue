<script setup lang="ts">
import { enumLabel, model } from './api';

defineProps<{ observations: model.HostIdentityObservation[] }>();

const words = (names: Record<number, string>, value: number) =>
  enumLabel(names, value).replaceAll('_', ' ');
</script>

<template>
  <section v-if="observations.length" :aria-label="$t('identityEvidence.title')">
    <h3>{{ $t('identityEvidence.title') }}</h3>
    <p>{{ $t('identityEvidence.hint') }}</p>
    <q-list bordered separator class="rounded-borders">
      <q-item v-for="(value, index) in observations" :key="index">
        <q-item-section class="text-break">
          <template v-if="value.claim">
            <q-item-label caption>{{
              words(model.HostIdentityKind, value.claim.kind)
            }}</q-item-label>
            <q-item-label
              >{{ value.claim.namespace }} ·
              {{ words(model.HostIdentityQuality, value.claim.quality) }}</q-item-label
            >
            <q-item-label caption>{{ $t('identityEvidence.digest') }}</q-item-label>
            <q-item-label class="mono">{{ value.claim.digest }}</q-item-label>
          </template>
          <q-item-label caption>{{ $t('identityEvidence.source') }}</q-item-label>
          <q-item-label>{{ value.source }}</q-item-label>
          <q-item-label caption>{{ $t('identityEvidence.observed') }}</q-item-label>
          <q-item-label>{{ new Date(Number(value.observedAt)).toISOString() }}</q-item-label>
        </q-item-section>
      </q-item>
    </q-list>
  </section>
</template>
