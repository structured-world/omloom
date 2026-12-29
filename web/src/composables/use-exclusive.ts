import { ref } from 'vue';
import { requestMessage } from '@/components/api';

/** Runs one request of a form at a time and keeps why the last one failed. */
export function useExclusive(explain: (error: unknown) => string = requestMessage) {
  const busy = ref(false);
  const error = ref('');
  let actions = 0;
  let quietError = '';

  async function exclusively(action: () => Promise<void>) {
    if (busy.value) return;
    actions++;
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

  /**
   * Reads in the background: the form stays usable, and an answer that comes after the person
   * has started a request is dropped. Returns false when it gave way to the person like that.
   */
  async function quietly<Answer>(read: () => Promise<Answer>, show: (answer: Answer) => void) {
    if (busy.value) return false;
    const before = actions;
    let failure = '';
    try {
      const answer = await read();
      if (before !== actions) return false;
      show(answer);
    } catch (e) {
      if (before !== actions) return false;
      failure = explain(e);
    }
    // Why the person's own request failed stays on the screen.
    if (error.value === quietError) error.value = failure;
    quietError = failure;
    return true;
  }
  return { busy, error, exclusively, quietly };
}
