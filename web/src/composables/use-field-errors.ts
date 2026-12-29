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
    const names = shown();
    if (error instanceof RefusedInput) {
      for (const [name, description] of error.fields)
        if (names.includes(name)) fieldErrors.value[name] = description;
    }
    return requestMessage(error, (name) => names.includes(name));
  }
  function clear(name: string) {
    delete fieldErrors.value[name];
  }
  return { fieldErrors, refuse, clear };
}
