<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, useId, watch } from 'vue';
import { useLiveInventoryStore } from '@/stores/live-inventory';

withDefaults(defineProps<{ title: string; dismissible?: boolean }>(), { dismissible: true });
const emit = defineEmits<{ close: [] }>();
const dialog = ref<HTMLDialogElement>();
const titleId = useId();

const inventory = useLiveInventoryStore();
const inventoryChanged = ref(false);
let openedAt = inventory.revision;
watch(
  () => inventory.revision,
  (revision) => {
    // The first report only tells what the form was opened on.
    if (openedAt === 0n) openedAt = revision;
    else inventoryChanged.value = true;
  }
);

onMounted(() => {
  inventory.openForms++;
  dialog.value?.showModal();
});
onBeforeUnmount(() => {
  inventory.openForms--;
  dialog.value?.close();
});
</script>

<template>
  <dialog
    ref="dialog"
    :aria-labelledby="titleId"
    @cancel.prevent="dismissible !== false && emit('close')"
  >
    <header>
      <h2 :id="titleId">{{ title }}</h2>
      <button
        type="button"
        aria-label="Close dialog"
        :disabled="dismissible === false"
        @click="emit('close')"
      >
        ×
      </button>
    </header>
    <q-banner v-if="inventoryChanged" class="bg-info text-dark" role="status">
      {{ $t('live.changedDuringInput') }}
    </q-banner>
    <slot />
  </dialog>
</template>
