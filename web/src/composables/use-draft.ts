import { computed, ref, shallowRef, type Ref } from 'vue';
import { mergeDraft, sameValue, type DraftConflict } from '@/services/merge-draft';

/** The object that holds the last field of a path, absent when its group was removed. */
function holderOf(draft: object, path: string) {
  const names = path.split('.');
  const field = names.pop() ?? path;
  let holder: unknown = draft;
  for (const name of names) holder = (holder as Record<string, unknown> | undefined)?.[name];
  return holder ? { holder: holder as Record<string, unknown>, field } : undefined;
}

/**
 * The form that records a new entry or changes a chosen one. What somebody else records
 * meanwhile appears in the fields that the person has not changed.
 */
export function useDraft<Entry, Draft extends object>(draftOf: (entry?: Entry) => Draft) {
  const editing = shallowRef<Entry>();
  const draft = ref(draftOf()) as Ref<Draft>;
  /** A fresh form starts without the errors of the previous one. */
  const draftNumber = ref(0);
  /** What the form would show without the person's changes. */
  let read = draftOf();
  const reported = shallowRef<DraftConflict[]>([]);
  /** Fields whose recorded value differs from the one the person has entered. */
  const conflicts = computed(() =>
    reported.value.filter(({ path, value }) => {
      const place = holderOf(draft.value, path);
      return place !== undefined && !sameValue(place.holder[place.field], value);
    }),
  );

  function edit(entry?: Entry) {
    editing.value = entry;
    draft.value = draftOf(entry);
    read = draftOf(entry);
    reported.value = [];
    draftNumber.value++;
  }
  /** Continues the same form on the newest state of its entry, absent when nothing is recorded. */
  function adopt(entry?: Entry) {
    reported.value = mergeDraft(
      draft.value,
      read,
      draftOf(entry),
      conflicts.value.map(({ path }) => path),
    );
    read = draftOf(entry);
    editing.value = entry;
  }
  /** Adopts what the list now says about the chosen entry. */
  function follow(entries: Entry[], same: (entry: Entry, chosen: Entry) => boolean) {
    const chosen = editing.value;
    if (chosen === undefined) return;
    const current = entries.find((entry) => same(entry, chosen));
    if (current !== undefined) adopt(current);
  }
  /** Replaces the person's value with the recorded one. */
  function take(path: string) {
    const conflict = reported.value.find((candidate) => candidate.path === path);
    const place = holderOf(draft.value, path);
    if (!conflict || !place) return;
    place.holder[place.field] = conflict.value;
    reported.value = reported.value.filter((candidate) => candidate !== conflict);
  }
  return { editing, draft, draftNumber, conflicts, edit, adopt, follow, take };
}
