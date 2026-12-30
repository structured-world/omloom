import { GrpcWebFetchTransport } from '@protobuf-ts/grpcweb-transport';
import { Request, WatchRequest } from '@/generated/omloom/v1/workspace';
import type { InventoryRevision, Reply, WorkingContext } from '@/generated/omloom/v1/workspace';
import { WorkspaceClient } from '@/generated/omloom/v1/workspace.client';
import { whenHostIsFree } from '@/services/busy-host';
import { refusedInput } from '@/services/refused-input';

const REQUEST_TIMEOUT_MS = 15_000;
const client = new WorkspaceClient(
  new GrpcWebFetchTransport({ baseUrl: location.origin, format: 'binary' }),
);

export async function send(
  command: Request['command'],
  working?: WorkingContext,
  abort?: AbortSignal,
): Promise<Reply['result']> {
  try {
    const request = Request.create({ command, ...(working && { working }) });
    const { response } = await whenHostIsFree(
      async () =>
        await client.call(request, { timeout: REQUEST_TIMEOUT_MS, ...(abort && { abort }) }),
      abort,
    );
    return response.result;
  } catch (error) {
    throw refusedInput(command, error);
  }
}

/** Has no deadline: the server repeats the last revision, so silence is judged
 * between messages by the caller. */
export function watchRevisions(abort: AbortSignal): AsyncIterable<InventoryRevision> {
  return client.watch(WatchRequest.create(), { abort }).responses;
}
