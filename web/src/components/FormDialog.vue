<script setup lang="ts">
import { ref, onMounted, onBeforeUnmount, onUnmounted, useId, watch } from 'vue';
import { useQuasar } from 'quasar';
import { useLiveInventoryStore } from '@/stores/live-inventory';

withDefaults(defineProps<{ title: string; dismissible?: boolean }>(), { dismissible: true });
const emit = defineEmits<{ close: [] }>();
const $q = useQuasar();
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

// A pointer leaves the focus on an unnamed part inside a button; the button itself takes it back.
const opener = document.activeElement?.closest('[tabindex]:not([tabindex^="-"])') ?? document.activeElement;
onMounted(() => {
  inventory.openForms++;
});
onBeforeUnmount(() => {
  inventory.openForms--;
});
onUnmounted(() => {
  // QDialog returns the focus when it hides; the owner removes it while it is shown.
  if (document.activeElement === document.body && opener instanceof HTMLElement) opener.focus();
});
</script>

<template>
  <!-- The page keeps its selection in the address, so a route change does not end the input. -->
  <q-dialog
    :model-value="true"
    :persistent="!dismissible"
    :maximized="$q.screen.width <= 700"
    no-backdrop-dismiss
    no-route-dismiss
    :aria-labelledby="titleId"
    @update:model-value="emit('close')"
  >
    <q-card class="form-dialog">
      <q-card-section tag="header" class="row items-center justify-between no-wrap">
        <h2 :id="titleId" class="q-ma-none">{{ title }}</h2>
        <q-btn
          flat
          round
          icon="close"
          :aria-label="$t('dialog.close')"
          :disable="!dismissible"
          @click="emit('close')"
        />
      </q-card-section>
      <q-separator />
      <q-banner v-if="inventoryChanged" class="bg-info text-dark" role="status">
        {{ $t('live.changedDuringInput') }}
      </q-banner>
      <slot />
    </q-card>
  </q-dialog>
</template>
