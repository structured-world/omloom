<script setup lang="ts">
import { useTemplateRef } from 'vue';
import type { Navigator, ResourceEntry } from '@/composables/use-resource-navigator';
import ResourceLevels from './ResourceLevels.vue';

defineProps<{ navigator: Navigator; selected: string; phone: boolean }>();
const emit = defineEmits<{
  browse: [entry: ResourceEntry, found: boolean];
  open: [entry: ResourceEntry, found: boolean];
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
      @browse="emit('browse', $event, true)"
      @open="emit('open', $event, true)"
    />
    <ResourceLevels
      v-else
      ref="levels"
      :key="navigator.levels.id"
      :view="navigator.levels"
      :caption="$t('workspace.tree.label')"
      :selected="selected"
      :phone="phone"
      :matches="false"
      @browse="emit('browse', $event, false)"
      @open="emit('open', $event, false)"
    />
  </nav>
</template>
