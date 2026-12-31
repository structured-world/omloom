import { nearestPlaces } from './nearest-places';
import { tellApart } from './told-apart';

/** A row of the tree among the rows of its name. */
export interface Sibling {
  assetId: string;
  kind: string;
  description: string;
  /** What its name alone calls for, when that reads like the label of another resource. */
  mark: string;
  /** Where it is, from the outermost place; empty while that is not known. */
  places: readonly string[];
}
export interface Told {
  /** The place that tells it from equal names elsewhere; empty when all are in one place. */
  before: string;
  /** What tells it from equal names in its place; empty when it is alone there. */
  words: string;
  /** The words of its neighbours, beside which its own can be shortened. */
  beside: readonly string[];
}

/** The place and the words after it, as they are shown together. */
export const withPlace = (before: string, words: string) =>
  [before, words].filter(Boolean).join(' · ');

/**
 * Tells rows of one name apart: by their places, unless those are `placesShown` anyway, and in
 * one place by the kind that only one of them has, by the description, or by the identity. All
 * of them are told at once, so the cost of a long run does not grow with each row on the screen.
 */
export function tellSiblings<T extends Sibling>(
  siblings: readonly T[],
  placesShown: boolean,
): ReadonlyMap<T, Told> {
  const groups = new Map<string, T[]>();
  for (const sibling of siblings) {
    const here = sibling.places.join('/');
    const group = groups.get(here);
    if (group) group.push(sibling);
    else groups.set(here, [sibling]);
  }
  const apart = !placesShown && groups.size > 1;
  const everywhere = apart ? [...groups.values()].map(([first]) => first?.places ?? []) : [];
  const result = new Map<T, Told>();
  for (const members of groups.values()) {
    const before = apart ? nearestPlaces(members[0]?.places ?? [], everywhere, 1).join(' / ') : '';
    // A row whose place is not known can only be told by itself, even from rows elsewhere.
    const peers = apart && !before ? siblings : members;
    const kinds = new Map<string, number>();
    for (const { kind } of peers) kinds.set(kind, (kinds.get(kind) ?? 0) + 1);
    const listed = members.map(({ assetId, kind, description, mark }) => {
      const only = kinds.get(kind) === 1;
      return { assetId, words: only ? mark || (peers.length > 1 ? kind : '') : description };
    });
    const marks = tellApart(listed);
    const beside = listed.map(({ words }) => words);
    for (const [at, member] of members.entries()) {
      const told = marks[at];
      const words = told?.words ?? beside[at] ?? '';
      result.set(member, { before, words, beside: told?.by === 'words' ? beside : [] });
    }
  }
  if (!apart) return result;
  // A place can be called like the words of a row elsewhere, or like the end of its identity.
  const shown = [...result];
  const marks = tellApart(
    shown.map(([{ assetId }, { before, words }]) => ({ assetId, words: withPlace(before, words) })),
  );
  for (const [at, [sibling]] of shown.entries()) {
    const mark = marks[at];
    if (mark?.by === 'identity') result.set(sibling, { before: '', words: mark.words, beside: [] });
  }
  return result;
}
