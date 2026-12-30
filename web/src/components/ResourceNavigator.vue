<script setup lang="ts">
import type { QInput } from 'quasar';
import { nextTick, useTemplateRef, watch } from 'vue';
import type { Navigator, ResourceEntry } from '@/composables/use-resource-navigator';
import type { Distinctions } from '@/composables/use-resource-context';
import ResourceLevels from './ResourceLevels.vue';

const props = defineProps<{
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
const field = useTemplateRef<QInput>('field');
/**
 * Searches at once for what has been typed. The field would do so as soon as it loses the
 * focus, and replace the rows that have just received it.
 */
function applySearch() {
  const typed = field.value?.nativeEl?.value;
  if (typed !== undefined) props.navigator.find(typed);
}
async function goToRows() {
  applySearch();
  await nextTick();
  levels.value?.focus();
}
// A click on a row takes the focus from the field too, and its rows go away with the focus.
watch(
  [() => props.navigator, () => props.navigator.matches.value],
  async ([navigator], [former]) => {
    if (navigator !== former || !levels.value?.holdsFocus()) return;
    await nextTick();
    levels.value?.focus();
  },
);
defineExpose({
  focus: (options?: FocusOptions) => levels.value?.focus(options),
  applySearch,
  /** Goes on in the search while there is one, and tells whether it could. */
  focusSearch() {
    if (!props.navigator.matches.value || !field.value) return false;
    field.value.focus();
    return true;
  },
});
</script>

<template>
  <nav class="col column no-wrap" :aria-label="$t('workspace.tree.label')">
    <!-- It searches the whole selection and never changes the list beside it. -->
    <q-input
      ref="field"
      class="q-mx-sm q-mb-sm"
      outlined
      dense
      clearable
      maxlength="256"
      debounce="300"
      :label="$t('workspace.tree.find')"
      :model-value="navigator.term.value"
      @update:model-value="(term) => navigator.find(String(term ?? ''))"
      @keydown.down.prevent="goToRows"
      @keydown.tab="applySearch"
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
