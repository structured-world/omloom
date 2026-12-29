import { defineStore } from 'pinia';
import { ref } from 'vue';

/** What the server last reported about the inventory, shared by all screens. */
export const useLiveInventoryStore = defineStore('live-inventory', () => {
  const revision = ref(0n);
  const connectionLost = ref(false);
  const openForms = ref(0);

  function received(reported: bigint) {
    connectionLost.value = false;
    revision.value = reported;
  }
  function lost() {
    connectionLost.value = true;
  }
  return { revision, connectionLost, openForms, received, lost };
});
