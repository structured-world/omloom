import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import { build } from 'esbuild';

type Refusal = typeof import('../src/services/refused-input');
type RpcErrorClass = typeof import('@protobuf-ts/runtime-rpc').RpcError;
type StatusType = typeof import('../src/generated/google/rpc/status').Status;
type Details = typeof import('../src/generated/google/rpc/error_details');
type AnyType = typeof import('../src/generated/google/protobuf/any').Any;

// The generated protocol uses extensionless imports, so one bundle serves the module and its types.
const outfile = resolve('dist/presentation/refused-input.mjs');
await build({
  stdin: {
    contents: `export * from './web/src/services/refused-input';
      export { RpcError } from '@protobuf-ts/runtime-rpc';
      export { Status } from './web/src/generated/google/rpc/status';
      export { BadRequest, ErrorInfo } from './web/src/generated/google/rpc/error_details';
      export { Any } from './web/src/generated/google/protobuf/any';`,
    resolveDir: process.cwd()
  },
  alias: { '@': './web/src' },
  bundle: true,
  platform: 'node',
  format: 'esm',
  packages: 'external',
  outfile
});
const { refusedInput, RefusedInput, RpcError, Status, BadRequest, ErrorInfo, Any } = (await import(
  pathToFileURL(outfile).href
)) as Refusal & { RpcError: RpcErrorClass; Status: StatusType; Any: AnyType } & Pick<
    Details,
    'BadRequest' | 'ErrorInfo'
  >;

function refusal(...fields: [path: string, description: string][]) {
  const details = [
    Any.pack(ErrorInfo.create({ reason: 'INVALID_INPUT', domain: 'omloom.com' }), ErrorInfo),
    Any.pack(
      BadRequest.create({
        fieldViolations: fields.map(([field, description]) => ({ field, description }))
      }),
      BadRequest
    )
  ];
  // Unpadded, as gRPC servers send binary metadata.
  const encoded = Buffer.from(Status.toBinary(Status.create({ code: 3, details })))
    .toString('base64')
    .replaceAll('=', '');
  return new RpcError('Check%20the%20values.', 'INVALID_ARGUMENT', {
    'grpc-status-details-bin': encoded,
    'omloom-mutation-outcome': 'not-committed'
  });
}
const text = (name: string) => ({ name, value: { oneofKind: 'text' as const, text: '' } });
const write = {
  oneofKind: 'write' as const,
  write: { kind: 1, changes: [text('name'), text('serial')] }
};

function fieldsOf(error: unknown) {
  assert.ok(error instanceof RefusedInput);
  return Object.fromEntries(error.fields);
}

// The position in the request means nothing to a form; the changed field's name does.
test('a refused change is known by the name of its field', () => {
  assert.deepEqual(fieldsOf(refusedInput(write, refusal(['write.changes[1].value', 'Shorten it.']))), {
    serial: 'Shorten it.'
  });
});

test('other values keep their place inside the command', () => {
  const address = { oneofKind: 'address' as const, address: { changes: [], createPrefix: false } };
  assert.deepEqual(
    fieldsOf(
      refusedInput(
        address,
        refusal(['address.prefix_length', 'Too long.'], ['address.allocation.name', 'Enter a value.'])
      )
    ),
    { prefix_length: 'Too long.', 'allocation.name': 'Enter a value.' }
  );
});

test('several problems of one field are shown together', () => {
  assert.deepEqual(
    fieldsOf(
      refusedInput(
        write,
        refusal(['write.changes[0].value', 'Shorten it.'], ['write.changes[0].value', 'Remove line breaks.'])
      )
    ),
    { name: 'Shorten it. Remove line breaks.' }
  );
});

// Callers decide about retries from the code and the outcome, so both must survive.
test('the code, message and outcome of the refusal are kept', () => {
  const original = refusal(['write.changes[0].value', 'Shorten it.']);
  const error = refusedInput(write, original);
  assert.ok(error instanceof RpcError);
  assert.equal(error.code, 'INVALID_ARGUMENT');
  assert.equal(error.message, original.message);
  assert.equal(error.meta['omloom-mutation-outcome'], 'not-committed');
});

// A place that the request does not contain must not mark some other field.
test('a path outside the request stays unnamed', () => {
  assert.deepEqual(
    fieldsOf(refusedInput(write, refusal(['write.changes[7].value', 'Shorten it.']))),
    { 'changes[7].value': 'Shorten it.' }
  );
  assert.deepEqual(fieldsOf(refusedInput(write, refusal(['bulk.changes[0].value', 'Shorten it.']))), {
    'bulk.changes[0].value': 'Shorten it.'
  });
});

test('errors without field details pass through unchanged', () => {
  const network = new TypeError('Failed to fetch');
  assert.equal(refusedInput(write, network), network);
  const plain = new RpcError('Denied', 'PERMISSION_DENIED');
  assert.equal(refusedInput(write, plain), plain);
  const general = refusal();
  assert.equal(refusedInput(write, general), general);
});

// A proxy may cut or replace the trailer; the original error must still reach the user.
test('unreadable details do not hide the error', () => {
  for (const damaged of ['***', 'CAMS', 'AAAA', '']) {
    const error = new RpcError('Refused', 'INVALID_ARGUMENT', { 'grpc-status-details-bin': damaged });
    assert.equal(refusedInput(write, error), error, damaged);
  }
});
