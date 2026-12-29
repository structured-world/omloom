import { ref } from 'vue';
import { requestMessage } from '@/components/api';
import { RefusedInput } from '@/services/refused-input';

/**
 * Places what the server refused at the fields of a form.
 *
 * `shown` names the fields the form can mark now. Whatever was refused outside
 * them stays in the general message, so no correction is left unsaid.
 */
export function useFieldErrors(shown: () => readonly string[]) {
  const fieldErrors = ref<Record<string, string>>({});

  /** Marks the refused fields and returns the message for the whole form. */
  function refuse(error: unknown): string {
    fieldErrors.value = {};
    if (!(error instanceof RefusedInput)) return requestMessage(error);
    const names = shown();
    const message = [requestMessage(error)];
    for (const [name, description] of error.fields) {
      if (names.includes(name)) fieldErrors.value[name] = description;
      else message.push(description);
    }
    return message.join(' ');
  }
  function clear(name: string) {
    delete fieldErrors.value[name];
  }
  return { fieldErrors, refuse, clear };
}
