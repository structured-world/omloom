/** Shorter beginnings stay: they cost little room and keep the text readable. */
const WORTH_CUTTING = 16;

/** Length of the whole words with which both texts begin. */
function sharedStart(a: string, b: string): number {
  let at = 0;
  while (at < a.length && a[at] === b[at]) at++;
  return at ? a.lastIndexOf(' ', at - 1) + 1 : 0;
}

/**
 * The text from the words that tell it from the others, for a place too narrow for all of
 * it. A long beginning that it shares with another one gives way to an ellipsis.
 */
export function distinctPart(text: string, others: readonly string[]): string {
  const different = others.filter((other) => other !== text);
  if (!different.length) return text;
  const shared = different.map((other) => sharedStart(text, other));
  const longest = Math.max(...shared);
  // Another beginning can lead to the same end, which then has to show the beginning too.
  const end = text.slice(longest);
  const repeated = different.some((other) => other.endsWith(end));
  const cut = repeated ? Math.min(...shared) : longest;
  return cut < WORTH_CUTTING ? text : `…${text.slice(cut)}`;
}
