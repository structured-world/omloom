import { useQuasar } from 'quasar';
import { onScopeDispose, watch } from 'vue';
import { followInventory } from '@/services/live-inventory';
import { watchRevisions } from '@/services/workspace-client';
import { useLiveInventoryStore } from '@/stores/live-inventory';

/** Holds one connection while the page is visible; a hidden page needs no updates. */
export function useLiveInventory() {
  const $q = useQuasar();
  const inventory = useLiveInventoryStore();
  let connection: AbortController | undefined;

  function disconnect() {
    connection?.abort();
    connection = undefined;
  }
  watch(
    () => $q.appVisible,
    (visible) => {
      disconnect();
      if (!visible) return;
      connection = new AbortController();
      void followInventory(watchRevisions, inventory, connection.signal);
    },
    { immediate: true },
  );
  onScopeDispose(disconnect);
}
