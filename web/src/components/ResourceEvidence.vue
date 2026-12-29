<script setup lang="ts">
import { computed } from 'vue';
import { display, type model } from './api';
import { factName } from './equipment-fields';

/** What sources reported, kept apart from the accepted values. */
const props = defineProps<{ detail: model.Detail }>();

const sections = computed(() => [
  {
    name: 'observed',
    items: props.detail.observed,
    none: props.detail.hostNetwork.length ? 'noneBesideNetwork' : 'none',
  },
  { name: 'imported', items: props.detail.imported, none: 'none' },
]);
</script>

<template>
  <section v-for="{ name, items, none } in sections" :key="name">
    <h3>{{ $t(`resourceDetails.evidence.${name}`) }}</h3>
    <p v-if="!items.length" class="text-grey-8">{{ $t(`resourceDetails.evidence.${none}`) }}</p>
    <div v-for="{ evidence } in items" :key="evidence?.sourceId ?? ''">
      <p class="mono text-break">
        {{ $t('resourceDetails.evidence.source', { id: evidence?.sourceId }) }}
      </p>
      <dl>
        <template v-for="field in evidence?.fields" :key="field.name">
          <dt>{{ factName(field.name) }}</dt>
          <dd>{{ display(field) }}</dd>
        </template>
      </dl>
    </div>
  </section>
</template>
