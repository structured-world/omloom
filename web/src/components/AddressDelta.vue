<script setup lang="ts">
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { enumLabel, model } from './api';

const props = defineProps<{ value: model.AddressDelta }>();
const { t } = useI18n();

function format(value: model.CurrentAddress): string {
  const network =
    value.prefixLength === undefined ? value.address : `${value.address}/${value.prefixLength}`;
  return `${network} (${enumLabel(model.AddressStability, value.stability)} · ${enumLabel(model.AddressState, value.state)})`;
}
const changes = computed(() => [
  ...props.value.added.map((address) => ({
    id: `added/${address.address}`,
    text: t('addressDelta.add', { address: format(address) }),
  })),
  ...props.value.removed.map((address) => ({
    id: `removed/${address.address}`,
    text: t('addressDelta.remove', { address: format(address) }),
  })),
  ...props.value.updated.flatMap(({ before, after }) =>
    before && after
      ? [
          {
            id: `updated/${after.address}`,
            text: t('addressDelta.update', { before: format(before), after: format(after) }),
          },
        ]
      : [],
  ),
]);
</script>

<template>
  <section class="text-break q-gutter-y-sm" :aria-label="$t('addressDelta.label')">
    <h4>{{ $t('addressDelta.title') }}</h4>
    <p>
      {{
        $t(value.complete ? 'addressDelta.complete' : 'addressDelta.partial', {
          source: value.source,
        })
      }}
    </p>
    <q-list v-if="changes.length" dense>
      <q-item v-for="change in changes" :key="change.id" class="q-px-none">
        <q-item-section>{{ change.text }}</q-item-section>
      </q-item>
    </q-list>
    <p v-else>{{ $t('addressDelta.none') }}</p>
    <p class="text-grey-8">{{ $t('addressDelta.hint') }}</p>
  </section>
</template>
