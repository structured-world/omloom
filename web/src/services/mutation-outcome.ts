import { RpcError } from '@protobuf-ts/runtime-rpc';

/** The server stated that the refused request changed nothing, so its draft can be edited. */
export function provenNotCommitted(error: unknown): boolean {
  return error instanceof RpcError && error.meta['omloom-mutation-outcome'] === 'not-committed';
}
