import { onBeforeUnmount, watch } from 'vue';
import { useLiveInventoryStore } from '@/stores/live-inventory';

/**
 * Keeps a live refresh from replacing a panel while the person's input in it is unsaved.
 * The panel has to say so itself: lists, checkboxes and buttons send no input event.
 */
export function useUnsavedInput(unsaved: () => boolean) {
  const inventory = useLiveInventoryStore();
  let held = false;
  function hold(next: boolean) {
    if (next === held) return;
    held = next;
    inventory.unsavedInputs += next ? 1 : -1;
  }
  watch(unsaved, hold);
  onBeforeUnmount(() => hold(false));
}
