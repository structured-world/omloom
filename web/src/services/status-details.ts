import { base64decode } from '@protobuf-ts/runtime';
import type { RpcError } from '@protobuf-ts/runtime-rpc';
import type { Any } from '@/generated/google/protobuf/any';
import { Status } from '@/generated/google/rpc/status';

const STATUS_DETAILS = 'grpc-status-details-bin';

/** The typed details of a refusal; none when it has none or a proxy damaged them. */
export function statusDetails(error: RpcError): Any[] {
  const encoded = error.meta[STATUS_DETAILS];
  if (typeof encoded !== 'string') return [];
  try {
    return Status.fromBinary(base64decode(encoded)).details;
  } catch {
    // The details only refine the error, which the caller still receives.
    return [];
  }
}
