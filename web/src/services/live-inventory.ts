export interface LiveInventoryEvents {
  /** The current server revision; it can repeat an earlier one. */
  received(revision: bigint): void;
  /** Nothing newer is known until the next `received`. */
  lost(): void;
}

export interface LiveInventoryTiming {
  /** Longest silence of a healthy connection; the server repeats itself every 10 s. */
  silenceMs: number;
  firstRetryMs: number;
  longestRetryMs: number;
}

const TIMING: LiveInventoryTiming = {
  silenceMs: 20_000,
  firstRetryMs: 1_000,
  longestRetryMs: 30_000,
};

type OpenRevisions = (abort: AbortSignal) => AsyncIterable<{ revision: bigint }>;

/**
 * Keeps one revision stream open until `stopped` aborts. It only reads: a
 * reconnect never repeats a change that the user submitted.
 */
export async function followInventory(
  open: OpenRevisions,
  events: LiveInventoryEvents,
  stopped: AbortSignal,
  timing: LiveInventoryTiming = TIMING,
): Promise<void> {
  let retryMs = timing.firstRetryMs;
  while (!stopped.aborted) {
    const connection = new AbortController();
    const close = () => connection.abort();
    stopped.addEventListener('abort', close, { once: true });
    let silence = setTimeout(close, timing.silenceMs);
    try {
      for await (const { revision } of open(connection.signal)) {
        if (stopped.aborted) return;
        clearTimeout(silence);
        silence = setTimeout(close, timing.silenceMs);
        retryMs = timing.firstRetryMs;
        events.received(revision);
      }
    } catch {
      // A failure, a silent connection and a stopped host all lead to a new connection.
    } finally {
      clearTimeout(silence);
      stopped.removeEventListener('abort', close);
      close();
    }
    if (stopped.aborted) return;
    events.lost();
    await pause(retryMs, stopped);
    retryMs = Math.min(retryMs * 2, timing.longestRetryMs);
  }
}

function pause(ms: number, stopped: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (stopped.aborted) return resolve();
    const finish = () => {
      clearTimeout(timer);
      stopped.removeEventListener('abort', finish);
      resolve();
    };
    const timer = setTimeout(finish, ms);
    stopped.addEventListener('abort', finish, { once: true });
  });
}
