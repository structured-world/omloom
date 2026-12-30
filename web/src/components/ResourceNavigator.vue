<script setup lang="ts">
import { useTemplateRef } from 'vue';
import type { Navigator, ResourceEntry } from '@/composables/use-resource-navigator';
import type { Distinctions } from '@/composables/use-resource-context';
import ResourceLevels from './ResourceLevels.vue';

defineProps<{
  navigator: Navigator;
  selected: string;
  /** The way in the tree to the row that stands for the open resource. */
  way: readonly string[] | undefined;
  phone: boolean;
}>();
const emit = defineEmits<{
  browse: [entry: ResourceEntry, words: Distinctions, found: boolean];
  open: [entry: ResourceEntry, words: Distinctions, found: boolean];
}>();
const levels = useTemplateRef<InstanceType<typeof ResourceLevels>>('levels');
defineExpose({ focus: () => levels.value?.focus() });
</script>

<template>
  <nav class="col column no-wrap" :aria-label="$t('workspace.tree.label')">
    <!-- It searches the whole selection and never changes the list beside it. -->
    <q-input
      class="q-mx-sm q-mb-sm"
      outlined
      dense
      clearable
      maxlength="256"
      debounce="300"
      :label="$t('workspace.tree.find')"
      :model-value="navigator.term.value"
      @update:model-value="(term) => navigator.find(String(term ?? ''))"
      @keydown.down.prevent="levels?.focus()"
    />
    <ResourceLevels
      v-if="navigator.matches.value"
      ref="levels"
      :key="navigator.matches.value.id"
      :view="navigator.matches.value"
      :caption="$t('workspace.tree.matches')"
      :selected="selected"
      :phone="phone"
      matches
      @browse="(entry, words) => emit('browse', entry, words, true)"
      @open="(entry, words) => emit('open', entry, words, true)"
    />
    <ResourceLevels
      v-else
      ref="levels"
      :key="navigator.levels.id"
      :view="navigator.levels"
      :caption="$t('workspace.tree.label')"
      :selected="selected"
      :way="way"
      :phone="phone"
      :matches="false"
      @browse="(entry, words) => emit('browse', entry, words, false)"
      @open="(entry, words) => emit('open', entry, words, false)"
    />
  </nav>
</template>
