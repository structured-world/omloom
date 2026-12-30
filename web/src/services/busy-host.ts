import { RpcError } from '@protobuf-ts/runtime-rpc';
import { Any } from '@/generated/google/protobuf/any';
import { ErrorInfo } from '@/generated/google/rpc/error_details';
import { statusDetails } from '@/services/status-details';

/** Pauses between attempts; a host that is busy for longer is reported to the person. */
const PAUSES_MS = [100, 200, 400, 800, 1600];

/** The host had no free place and refused the command before it began. */
function refusedAsBusy(error: unknown): boolean {
  if (!(error instanceof RpcError)) return false;
  try {
    return statusDetails(error).some(
      (detail) =>
        Any.contains(detail, ErrorInfo) && Any.unpack(detail, ErrorInfo).reason === 'BUSY',
    );
  } catch {
    return false;
  }
}

/** Ends early when the caller gives up; the next attempt then reports that as usual. */
function pause(milliseconds: number, abort?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    if (abort?.aborted) return resolve();
    const done = () => {
      clearTimeout(timer);
      abort?.removeEventListener('abort', done);
      resolve();
    };
    const timer = setTimeout(done, milliseconds);
    abort?.addEventListener('abort', done);
  });
}

/**
 * Repeats a command that found the host busy. Reads that a closed page gave up still take
 * places for a moment, so the first reads of the next one can meet this. A busy host has
 * changed nothing, which makes the repetition safe for a write as well.
 */
export async function whenHostIsFree<T>(
  attempt: () => Promise<T>,
  abort?: AbortSignal,
  pauses: readonly number[] = PAUSES_MS,
): Promise<T> {
  for (const milliseconds of pauses) {
    try {
      return await attempt();
    } catch (error) {
      if (!refusedAsBusy(error)) throw error;
      // Commands refused together must not return together.
      await pause(milliseconds * (0.5 + Math.random() / 2), abort);
    }
  }
  return attempt();
}
