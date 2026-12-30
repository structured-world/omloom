import assert from 'node:assert/strict';
import { resolve } from 'node:path';
import test from 'node:test';
import { pathToFileURL } from 'node:url';
import { build } from 'esbuild';
import type * as runtime from '@protobuf-ts/runtime-rpc';
import type * as any from '../src/generated/google/protobuf/any';
import type * as details from '../src/generated/google/rpc/error_details';
import type * as status from '../src/generated/google/rpc/status';
import type * as busyHost from '../src/services/busy-host';

/** What the bundle below exports. */
type Bundle = typeof busyHost &
  Pick<typeof runtime, 'RpcError'> &
  Pick<typeof any, 'Any'> &
  Pick<typeof details, 'ErrorInfo'> &
  Pick<typeof status, 'Status'>;

// The generated protocol uses extensionless imports, so one bundle serves the module and its types.
const outfile = resolve('dist/presentation/busy-host.mjs');
await build({
  stdin: {
    contents: `export * from './web/src/services/busy-host';
      export { RpcError } from '@protobuf-ts/runtime-rpc';
      export { Status } from './web/src/generated/google/rpc/status';
      export { ErrorInfo } from './web/src/generated/google/rpc/error_details';
      export { Any } from './web/src/generated/google/protobuf/any';`,
    resolveDir: process.cwd(),
  },
  alias: { '@': './web/src' },
  bundle: true,
  platform: 'node',
  format: 'esm',
  packages: 'external',
  outfile,
});
const { whenHostIsFree, RpcError, Status, ErrorInfo, Any } = (await import(
  pathToFileURL(outfile).href
)) as Bundle;

function refusal(reason: string) {
  const info = Any.pack(ErrorInfo.create({ reason, domain: 'omloom.com' }), ErrorInfo);
  return new RpcError('Refused', 'RESOURCE_EXHAUSTED', {
    'grpc-status-details-bin': Buffer.from(
      Status.toBinary(Status.create({ code: 8, details: [info] })),
    ).toString('base64'),
  });
}
/** Fails with each error in turn, then answers. */
function answersAfter(...errors: unknown[]) {
  const calls = { count: 0 };
  const attempt = () => {
    const error = errors[calls.count++];
    return error ? Promise.reject(error as Error) : Promise.resolve('answer');
  };
  return { calls, attempt };
}

// The first reads of a page met a busy host and left it without its session.
test('a command that found the host busy is repeated until it is answered', async () => {
  const { calls, attempt } = answersAfter(refusal('BUSY'), refusal('BUSY'));
  assert.equal(await whenHostIsFree(attempt, undefined, [1, 1, 1]), 'answer');
  assert.equal(calls.count, 3);
});

test('a host that stays busy is reported after the last attempt', async () => {
  const busy = refusal('BUSY');
  const { calls, attempt } = answersAfter(busy, busy, busy, busy);
  await assert.rejects(whenHostIsFree(attempt, undefined, [1, 1]), (error) => error === busy);
  assert.equal(calls.count, 3);
});

// Any other failure may have had an effect, or would be the same again.
test('no other failure is repeated', async () => {
  for (const error of [
    refusal('RESOURCE_LIMIT'),
    new RpcError('Lost', 'UNAVAILABLE'),
    new TypeError('Failed to fetch'),
  ]) {
    const { calls, attempt } = answersAfter(error);
    await assert.rejects(whenHostIsFree(attempt, undefined, [1]), (thrown) => thrown === error);
    assert.equal(calls.count, 1);
  }
});

for (const moment of ['before the pause', 'during the pause'] as const)
  test(`a caller that gives up ${moment} does not wait for the next attempt`, async (t) => {
    // This clock never moves, so only the abort can end the pause.
    t.mock.timers.enable({ apis: ['setTimeout'] });
    const cancelled = new RpcError('Cancelled', 'CANCELLED');
    const { calls, attempt } = answersAfter(refusal('BUSY'), cancelled);
    const abort = new AbortController();
    const answer = whenHostIsFree(attempt, abort.signal, [1]);
    const reported = assert.rejects(answer, (error) => error === cancelled);
    // Everything that does not wait for the clock is done by the next turn of the event loop.
    const turn = () => new Promise((resolve) => setImmediate(resolve));
    if (moment === 'during the pause') await turn();
    assert.equal(calls.count, 1);
    abort.abort();
    await turn();
    assert.equal(calls.count, 2);
    await reported;
  });
