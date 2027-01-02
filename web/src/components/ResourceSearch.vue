<script setup lang="ts">
import type { QBtn, QInput } from 'quasar';
import { computed, nextTick, useTemplateRef, watch } from 'vue';
import { useBackCloses } from '@/composables/use-back-closes';
import type { Distinctions } from '@/composables/use-resource-context';
import {
  useResourceSearch,
  type ResourceEntry,
  type Scope,
} from '@/composables/use-resource-navigator';
import { giveFocus } from '@/services/given-focus';
import { searchText } from '@/services/search-text';
import { takeKey } from '@/services/text-keys';
import ResourceLevels from './ResourceLevels.vue';

/** Finds any permitted record from one field, whatever is on the screen behind it. */
const props = defineProps<{
  /** What the person works in now: a result that is not there says so before it is opened. */
  scope: Scope | undefined;
  /** A button that opens a screen of its own, instead of a field with its results below. */
  phone: boolean;
}>();
const term = defineModel<string>('term', { required: true });
const emit = defineEmits<{ open: [entry: ResourceEntry, words: Distinctions] }>();
const { open, view } = useResourceSearch(term, () => props.scope);
const levels = useTemplateRef<InstanceType<typeof ResourceLevels>>('levels');
const field = useTemplateRef<QInput>('field');
const button = useTemplateRef<QBtn>('button');
/**
 * The results open and close here. Closing takes what has been typed without waiting for the
 * field: passed on later, it would open the results again.
 */
const shown = computed({
  get: () => open.value,
  set(on) {
    if (open.value && !on) term.value = field.value?.nativeEl?.value ?? term.value;
    open.value = on;
  },
});
useBackCloses(computed({ get: () => props.phone && open.value, set: (on) => (shown.value = on) }));

const MOST_ROWS = 9;
/** As high as the results are, so that a few of them leave the page behind in sight. */
const height = computed(() => {
  const rows = Math.min(MOST_ROWS, Math.max(1, view.value?.tree.value.size ?? 1));
  return `${rows * 48}px`;
});
/** The keyboard is waiting for results that are not on the screen yet. */
let goingToRows = false;
function search(entered: string | number | null) {
  goingToRows = false;
  const text = String(entered ?? '');
  // The model itself changes only together with its owner.
  term.value = text;
  // On a phone the screen stays for the next term.
  if (!props.phone) open.value = !!searchText(text);
}
/** Takes what has been typed without waiting for the field to pass it on. */
async function goToRows() {
  search(field.value?.nativeEl?.value ?? '');
  // The owner of the term passes it back, and the results follow it.
  await nextTick();
  goingToRows = !!view.value;
  enterRows();
}
/** The rows take the focus once they are there and their menu is no longer hidden. */
function enterRows() {
  if (!goingToRows || !levels.value) return;
  levels.value.focus();
  goingToRows = !levels.value.holdsFocus();
}
watch(levels, enterRows, { flush: 'post' });
function showAgain() {
  if (searchText(term.value)) open.value = true;
}
/** The rows go away with the results, and the focus with the rows. */
function leaveRows() {
  if (levels.value?.holdsFocus()) field.value?.focus();
}
/** What a person who comes back from a result goes on from. */
const control = () =>
  props.phone
    ? (button.value?.$el as HTMLElement | undefined)
    : (field.value?.nativeEl ?? undefined);
defineExpose({ control });
function choose(entry: ResourceEntry, words: Distinctions) {
  if (!props.phone) leaveRows();
  shown.value = false;
  emit('open', entry, words);
}
async function screenClosed() {
  await nextTick();
  // The card that has been chosen can have the focus already.
  if (document.activeElement === document.body) giveFocus(control());
}
</script>

<template>
  <template v-if="phone">
    <q-btn
      ref="button"
      flat
      round
      icon="o_search"
      :aria-label="$t('workspace.search.label')"
      aria-haspopup="dialog"
      @click="open = true"
    />
    <!-- Closing after a choice must not take the focus from the card, so it is moved here. -->
    <q-dialog
      v-model="shown"
      maximized
      no-refocus
      :transition-duration="0"
      :aria-label="$t('workspace.search.label')"
      @hide="screenClosed"
    >
      <q-card class="column no-wrap">
        <q-btn
          flat
          no-caps
          align="left"
          icon="o_arrow_back"
          :label="$t('workspace.search.close')"
          @click="shown = false"
        />
        <q-input
          ref="field"
          class="q-mx-sm q-mb-sm"
          autofocus
          outlined
          dense
          clearable
          maxlength="256"
          debounce="300"
          :label="$t('workspace.search.label')"
          :model-value="term"
          @update:model-value="search"
          @keydown.enter="takeKey($event, goToRows)"
          @keydown.down="takeKey($event, goToRows)"
        />
        <ResourceLevels
          v-if="view"
          :key="view.id"
          ref="levels"
          :view="view"
          :caption="$t('workspace.search.results')"
          selected=""
          matches
          everything
          phone
          @open="choose"
        />
      </q-card>
    </q-dialog>
  </template>
  <q-input
    v-else
    ref="field"
    class="resource-search"
    outlined
    rounded
    dense
    clearable
    maxlength="256"
    debounce="300"
    :placeholder="$t('workspace.search.label')"
    :aria-label="$t('workspace.search.label')"
    :aria-expanded="!!view"
    :model-value="term"
    @update:model-value="search"
    @click="showAgain"
    @keydown.enter="takeKey($event, goToRows)"
    @keydown.down="takeKey($event, goToRows)"
  >
    <template #prepend><q-icon name="o_search" aria-hidden="true" /></template>
    <!-- The field keeps the focus: the results come and go while the person types. -->
    <q-menu
      :model-value="!!view"
      fit
      no-focus
      no-refocus
      no-parent-event
      :offset="[0, 4]"
      :transition-duration="0"
      max-height="none"
      @show="enterRows"
      @escape-key="leaveRows"
      @update:model-value="(on) => (shown = on)"
    >
      <div v-if="view" class="column no-wrap q-py-xs resource-search-results">
        <ResourceLevels
          :key="view.id"
          ref="levels"
          :view="view"
          :caption="$t('workspace.search.results')"
          selected=""
          matches
          everything
          :phone="false"
          :style="{ flexBasis: height }"
          @open="choose"
        />
      </div>
    </q-menu>
  </q-input>
</template>
