import { ref } from 'vue';
import { requestMessage } from '@/components/api';

/** Runs one request of a form at a time and keeps why the last one failed. */
export function useExclusive(explain: (error: unknown) => string = requestMessage) {
  const busy = ref(false);
  const error = ref('');

  async function exclusively(action: () => Promise<void>) {
    if (busy.value) return;
    busy.value = true;
    error.value = '';
    try {
      await action();
    } catch (e) {
      error.value = explain(e);
    } finally {
      busy.value = false;
    }
  }
  return { busy, error, exclusively };
}
