export const MAX_CHANNELS = 64;
export const LAST_CHANNEL = 4096;

/** Reads comma-separated channel numbers. Empty text is an unknown set; `undefined` says the text is not a list. */
export function parseChannels(text: string): number[] | undefined {
  if (!text.trim()) return [];
  const channels = text.split(',').map((part) => part.trim());
  if (
    channels.length > MAX_CHANNELS ||
    !channels.every((part) => /^[1-9]\d{0,3}$/.test(part) && Number(part) <= LAST_CHANNEL)
  )
    return undefined;
  const numbers = channels.map(Number);
  return new Set(numbers).size === numbers.length ? numbers : undefined;
}
