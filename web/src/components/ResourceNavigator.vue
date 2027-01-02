<script setup lang="ts">
import type { QBtn, QInput } from 'quasar';
import { nextTick, ref, useTemplateRef, watch } from 'vue';
import type { Navigator, ResourceEntry } from '@/composables/use-resource-navigator';
import type { Distinctions } from '@/composables/use-resource-context';
import { takeKey } from '@/services/text-keys';
import ResourceLevels from './ResourceLevels.vue';

const props = defineProps<{
  navigator: Navigator;
  selected: string;
  /** The way in the tree to the row that stands for the open resource. */
  way: readonly string[] | undefined;
  phone: boolean;
  /** Selects the element beside the heading of the tree that takes its action. */
  actions: string;
}>();
const emit = defineEmits<{
  browse: [entry: ResourceEntry, words: Distinctions, found: boolean];
  open: [entry: ResourceEntry, words: Distinctions, found: boolean];
}>();
const levels = useTemplateRef<InstanceType<typeof ResourceLevels>>('levels');
const field = useTemplateRef<QInput>('field');
const opener = useTemplateRef<QBtn>('opener');
/** The field is there on request; a search that goes on brings it back with the tree. */
const finding = ref(false);
watch(
  () => props.navigator,
  (navigator) => {
    finding.value = !!navigator.term.value.trim();
  },
  { immediate: true },
);
async function startFind() {
  finding.value = true;
  await nextTick();
  field.value?.focus();
}
/** Ends the search, which brings back the tree as it was before. */
function endFind() {
  finding.value = false;
  props.navigator.find('');
  (opener.value?.$el as HTMLElement | undefined)?.focus();
}
/** The field passes on what was typed last when it goes away, which is after the search has ended. */
function search(term: string | number | null) {
  if (finding.value) props.navigator.find(String(term ?? ''));
}
/**
 * Searches at once for what has been typed. The field would do so as soon as it loses the
 * focus, and replace the rows that have just received it.
 */
function applySearch() {
  const typed = field.value?.nativeEl?.value;
  if (typed !== undefined) search(typed);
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
    <Teleport defer :to="actions">
      <q-btn
        ref="opener"
        class="tree-action"
        :class="{ phone }"
        flat
        round
        color="primary"
        icon="o_search"
        :aria-label="$t('workspace.tree.find')"
        :aria-expanded="finding"
        @click="finding ? endFind() : startFind()"
        ><q-tooltip>{{ $t('workspace.tree.find') }}</q-tooltip></q-btn
      >
    </Teleport>
    <!-- It searches the whole selection and never changes the list beside it. -->
    <q-input
      v-if="finding"
      ref="field"
      class="q-mx-sm q-mb-sm"
      outlined
      dense
      clearable
      maxlength="256"
      debounce="300"
      :label="$t('workspace.tree.find')"
      :model-value="navigator.term.value"
      @update:model-value="search"
      @keydown.down="takeKey($event, goToRows)"
      @keydown.tab="applySearch"
      @keydown.esc.stop="takeKey($event, endFind)"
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
