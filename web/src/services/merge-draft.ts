/** A field that the person and somebody else have changed to different values. */
export interface DraftConflict {
  /** Names of the nested fields joined with a dot. */
  path: string;
  /** What is recorded now. */
  value: unknown;
}

type Fields = Record<string, unknown>;

function isFields(value: unknown): value is Fields {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

export function sameValue(left: unknown, right: unknown): boolean {
  if (Object.is(left, right)) return true;
  if (Array.isArray(left) && Array.isArray(right)) {
    return (
      left.length === right.length && left.every((item, index) => sameValue(item, right[index]))
    );
  }
  if (!isFields(left) || !isFields(right)) return false;
  return [...new Set([...Object.keys(left), ...Object.keys(right)])].every((key) =>
    sameValue(left[key], right[key]),
  );
}

function mergeFields(
  draft: Fields,
  read: Fields,
  current: Fields,
  undecided: ReadonlySet<string>,
  prefix: string,
): DraftConflict[] {
  return [...new Set([...Object.keys(draft), ...Object.keys(current)])].flatMap((key) => {
    const path = prefix + key;
    const entered = draft[key];
    const base = read[key];
    const recorded = current[key];
    if (isFields(entered) && isFields(base) && isFields(recorded)) {
      return mergeFields(entered, base, recorded, undecided, `${path}.`);
    }
    if (sameValue(entered, recorded)) return [];
    if (sameValue(entered, base)) {
      draft[key] = recorded;
      return [];
    }
    return undecided.has(path) || !sameValue(recorded, base) ? [{ path, value: recorded }] : [];
  });
}

/**
 * Brings what is recorded now into a form that a person is filling in.
 * Untouched fields of `draft` change in place, so its inputs keep their focus. Changed fields
 * keep the person's value; those that somebody else has changed as well are returned.
 *
 * @param read what the form showed before the person changed it
 * @param undecided paths returned by the previous merge of the same draft
 */
export function mergeDraft<Draft extends object>(
  draft: Draft,
  read: Draft,
  current: Draft,
  undecided: Iterable<string> = [],
): DraftConflict[] {
  return mergeFields(draft as Fields, read as Fields, current as Fields, new Set(undecided), '');
}
