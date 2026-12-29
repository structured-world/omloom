<script setup lang="ts">
import { ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { call, display, key, label, model, type AssetRef } from './api';
import { useExclusive } from '@/composables/use-exclusive';

/** Looks for other records of the opened resource when the person asks. */
const props = defineProps<{ target: AssetRef; working: model.WorkingContext; reloading: boolean }>();
const emit = defineEmits<{ compare: [target: AssetRef] }>();
const { t } = useI18n();
const { busy, error, exclusively } = useExclusive();

const candidates = ref<model.Item[]>();
let reads = 0;

// The answer belongs to the read that was on the screen.
watch(() => props.reloading, reloading => {
  if (!reloading) return;
  reads++;
  candidates.value = undefined;
  error.value = '';
});
const find = () => exclusively(async () => {
  const read = reads;
  candidates.value = undefined;
  try {
    const reply = await call({ oneofKind: 'findIdentityCandidates', findIdentityCandidates: model.FindIdentityCandidates.create({ target: props.target }) }, props.working);
    if (reply.oneofKind !== 'identityCandidates') throw Error(t('resourceDetails.candidates.unavailable'));
    if (read === reads) candidates.value = reply.identityCandidates.items;
  } catch (failure) {
    if (read === reads) throw failure;
  }
});
</script>

<template>
  <section class="q-gutter-y-sm q-mt-md" :aria-label="$t('resourceDetails.candidates.label')">
    <div><q-btn outline rounded no-caps color="primary" :disable="busy" :label="$t('resourceDetails.candidates.find')" @click="find" /></div>
    <p v-if="busy" role="status">{{ $t('resourceDetails.candidates.checking') }}</p>
    <q-banner v-if="error" role="alert" rounded class="bg-negative text-white">{{ error }}</q-banner>
    <p v-if="candidates && !candidates.length">{{ $t('resourceDetails.candidates.none') }}</p>
    <q-list v-else-if="candidates" separator>
      <q-item v-for="candidate in candidates" :key="key(candidate.target)" class="q-px-none">
        <q-item-section class="items-start text-break">
          <q-item-label>{{ display(candidate.fields.find(field => field.name === 'name')) }}</q-item-label>
          <q-item-label caption>{{ label(candidate.kind) }}</q-item-label>
          <q-btn v-if="candidate.target" flat dense no-caps color="primary" :label="$t('resourceDetails.candidates.compare')" @click="emit('compare', candidate.target)" />
        </q-item-section>
      </q-item>
    </q-list>
  </section>
</template>
