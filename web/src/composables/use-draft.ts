import { ref, shallowRef, watch, type Ref } from 'vue';
import { useUnsavedInput } from './use-unsaved-input';

/** The form below a list: it records a new entry or changes the one chosen in the list. */
export function useDraft<Entry, Draft extends object>(draftOf: (entry?: Entry) => Draft) {
  const editing = shallowRef<Entry>();
  const draft = ref(draftOf()) as Ref<Draft>;
  /** A fresh form starts without the errors of the previous one. */
  const draftNumber = ref(0);
  const edited = ref(false);
  useUnsavedInput(() => edited.value);
  // Choosing an entry replaces the whole draft; the person changes it in place.
  watch(draft, (next, previous) => { edited.value = next === previous; }, { deep: true });

  function edit(entry?: Entry) {
    editing.value = entry;
    draft.value = draftOf(entry);
    draftNumber.value++;
  }
  /** Shows what the list now says about the chosen entry, unless the person has changed it here. */
  function follow(entries: Entry[], same: (entry: Entry, chosen: Entry) => boolean) {
    const chosen = editing.value;
    if (chosen === undefined || edited.value) return;
    const current = entries.find(entry => same(entry, chosen));
    if (current !== undefined) edit(current);
  }
  return { editing, draft, draftNumber, edit, follow };
}
