import { base64decode } from '@protobuf-ts/runtime';
import { RpcError } from '@protobuf-ts/runtime-rpc';
import { Any } from '@/generated/google/protobuf/any';
import { BadRequest, type BadRequest_FieldViolation } from '@/generated/google/rpc/error_details';
import { Status } from '@/generated/google/rpc/status';
import type { Request } from '@/generated/omloom/v1/workspace';

const STATUS_DETAILS = 'grpc-status-details-bin';

/** The server refused values of the request. Keeps everything the RPC error had. */
export class RefusedInput extends RpcError {
  /** What to correct, by field name or, for other values, by their place in the command. */
  readonly fields: ReadonlyMap<string, string>;

  constructor(refusal: RpcError, fields: ReadonlyMap<string, string>) {
    super(refusal.message, refusal.code, refusal.meta);
    this.fields = fields;
  }
}

function violations(error: RpcError): BadRequest_FieldViolation[] {
  const encoded = error.meta[STATUS_DETAILS];
  if (typeof encoded !== 'string') return [];
  try {
    return Status.fromBinary(base64decode(encoded))
      .details.filter((detail) => Any.contains(detail, BadRequest))
      .flatMap((detail) => Any.unpack(detail, BadRequest).fieldViolations);
  } catch {
    // The details only refine the error, which the caller still receives.
    return [];
  }
}

function submittedFields(command: Request['command']): Record<string, { name: string }[]> {
  switch (command.oneofKind) {
    case 'write':
      return { 'write.changes': command.write.changes };
    case 'create':
      return { 'create.changes': command.create.changes };
    case 'bulk':
      return { 'bulk.changes': command.bulk.changes };
    case 'address':
      return { 'address.changes': command.address.changes };
    case 'previewAddress':
      return { 'preview_address.changes': command.previewAddress.changes };
    case 'ownerRequest':
      return { 'owner_request.arguments': command.ownerRequest.arguments };
    case 'prepareContainerRecording':
      return { 'prepare_container_recording.fields': command.prepareContainerRecording.fields };
    case 'recordContainer':
      return { 'record_container.fields': command.recordContainer.fields };
    default:
      return {};
  }
}

/** Protobuf spells the command `preview_address`; its generated name is `previewAddress`. */
function commandName(command: Request['command']): string {
  return (command.oneofKind ?? '').replace(/[A-Z]/g, (letter) => `_${letter.toLowerCase()}`);
}

function fieldName(command: Request['command'], path: string): string {
  const change = /^(.+)\[(\d+)\]\.value$/.exec(path);
  const name = change && submittedFields(command)[change[1]!]?.[Number(change[2])]?.name;
  if (name) return name;
  const prefix = `${commandName(command)}.`;
  return path.startsWith(prefix) ? path.slice(prefix.length) : path;
}

/** Names the refused values when the server located them; returns any other error as is. */
export function refusedInput(command: Request['command'], error: unknown): unknown {
  if (!(error instanceof RpcError)) return error;
  const fields = new Map<string, string>();
  for (const { field, description } of violations(error)) {
    const name = fieldName(command, field);
    const earlier = fields.get(name);
    fields.set(name, earlier === undefined ? description : `${earlier} ${description}`);
  }
  return fields.size ? new RefusedInput(error, fields) : error;
}
