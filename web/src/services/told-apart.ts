export interface Listed {
  assetId: string;
  /** What people know it by, such as its place or description; empty while there is nothing. */
  words: string;
}
/** What tells a listed resource from its namesakes, and whether its own words do. */
export interface Mark {
  by: 'words' | 'identity';
  words: string;
}

/** As much of an identity as people compare. */
const SHORT = 8;

/** The end of each identity, with more of it where another listed one ends alike. */
export function identityEnds(assetIds: readonly string[]): string[] {
  const alike = new Map<string, Set<string>>();
  for (const id of assetIds) {
    const end = id.slice(-SHORT);
    alike.set(end, (alike.get(end) ?? new Set()).add(id));
  }
  return assetIds.map((id) => {
    const others = [...(alike.get(id.slice(-SHORT)) ?? [])].filter((other) => other !== id);
    let length = SHORT;
    while (length < id.length && others.some((other) => other.endsWith(id.slice(-length))))
      length++;
    return id.slice(-length);
  });
}

/** Whether `words` are the end of this identity as `identityEnds` gives it. */
export function isIdentityEnd(assetId: string, words: string): boolean {
  return words.length >= SHORT && assetId.endsWith(words);
}

/**
 * Finds for each listed resource what tells it from those that are `alike`, a symmetric
 * relation; nothing when there are none. Its own words say more than an identity and are used
 * unless another one has them too. They can also read like the end of an identity that marks
 * another resource: then both are marked by their identities, so no two marks are equal.
 */
export function tellApart<T extends Listed>(
  listed: readonly T[],
  alike: (one: T, other: T) => boolean = () => true,
): (Mark | undefined)[] {
  const ends = identityEnds(listed.map(({ assetId }) => assetId));
  const entries = listed.map((one, at) => ({ one, end: ends[at] ?? '' }));
  type Entry = (typeof entries)[number];
  const byWords = new Map<string, Entry[]>();
  for (const entry of entries) {
    const same = byWords.get(entry.one.words);
    if (same) same.push(entry);
    else byWords.set(entry.one.words, [entry]);
  }
  const hasAlike = ({ one }: Entry, among: readonly Entry[]) =>
    among.some(({ one: other }) => other !== one && alike(one, other));
  const identified = new Set(
    entries.filter(
      (entry) => !entry.one.words || hasAlike(entry, byWords.get(entry.one.words) ?? []),
    ),
  );
  // A resource that gives up its words shows its identity, which can be the words of a third.
  // The loop also visits those that it adds.
  for (const { one: marked, end } of identified)
    for (const entry of byWords.get(end) ?? [])
      if (entry.one !== marked && alike(entry.one, marked)) identified.add(entry);
  return entries.map((entry) => {
    if (!hasAlike(entry, entries)) return undefined;
    return identified.has(entry)
      ? { by: 'identity', words: entry.end }
      : { by: 'words', words: entry.one.words };
  });
}
