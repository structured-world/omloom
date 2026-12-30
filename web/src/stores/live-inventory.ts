import { acceptHMRUpdate, defineStore } from 'pinia';
import { computed, ref } from 'vue';

/** What the server last reported about the inventory, shared by all screens. */
export const useLiveInventoryStore = defineStore('live-inventory', () => {
  const revision = ref(0n);
  const readRevision = ref(0n);
  const connectionLost = ref(false);
  const openForms = ref(0);
  /** There are changes that the person has not been shown. */
  const changedSinceRead = computed(
    () => readRevision.value > 0n && revision.value > readRevision.value,
  );

  /** The newest revision that is known to exist, from a report or from the person's own read. */
  const known = computed(() =>
    revision.value > readRevision.value ? revision.value : readRevision.value,
  );

  function received(reported: bigint) {
    connectionLost.value = false;
    revision.value = reported;
  }
  /** The person now sees the inventory as of this revision, their own changes included. */
  function read(shown: bigint) {
    if (shown > readRevision.value) readRevision.value = shown;
  }
  function lost() {
    connectionLost.value = true;
  }
  return {
    revision,
    changedSinceRead,
    known,
    connectionLost,
    openForms,
    received,
    read,
    lost,
  };
});

if (import.meta.hot)
  import.meta.hot.accept(acceptHMRUpdate(useLiveInventoryStore, import.meta.hot));
