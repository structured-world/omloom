/**
 * The nearest places of a path that is written from the outermost one: at least `least` of
 * them, and as many more as it takes to differ from every other path. A path that cannot
 * differ, because another one is the same, does not become longer for it.
 */
export function nearestPlaces(
  path: readonly string[],
  others: readonly (readonly string[])[],
  least: number,
): readonly string[] {
  const alike = (a: readonly string[], b: readonly string[]) =>
    a.length === b.length && a.every((place, index) => place === b[index]);
  const different = others.filter((other) => !alike(other, path));
  for (let count = least; count < path.length; count++) {
    const nearest = path.slice(-count);
    if (!different.some((other) => alike(other.slice(-count), nearest))) return nearest;
  }
  return path;
}
