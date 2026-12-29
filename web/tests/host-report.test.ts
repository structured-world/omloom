import { test } from 'node:test';
import assert from 'node:assert/strict';
import { buildSync } from 'esbuild';
import type { PartialMessage } from '@protobuf-ts/runtime';
import type * as report from '../src/components/host-report';
import type * as contracts from '../src/generated/omloom/v1/contracts';
import type * as workspace from '../src/generated/omloom/v1/workspace';

const { outputFiles } = buildSync({
  stdin: {
    contents:
      'export { readHostReport } from "./web/src/components/host-report.ts"; export { Request, HostReport, HostImport } from "./web/src/generated/omloom/v1/workspace.ts"; export { AssetKind } from "./web/src/generated/omloom/v1/contracts.ts";',
    resolveDir: process.cwd(),
  },
  bundle: true,
  platform: 'node',
  format: 'esm',
  write: false,
});
const m = (await import(
  `data:text/javascript;base64,${Buffer.from(outputFiles[0].contents).toString('base64')}`
)) as typeof report & typeof workspace & typeof contracts;
function frame(findings: PartialMessage<workspace.HostFinding>[]) {
  return m.Request.toBinary(
    m.Request.create({
      command: {
        oneofKind: 'hostImport',
        hostImport: m.HostImport.create({
          report: m.HostReport.create({
            version: 1,
            platform: 'macos',
            observedAt: 100n,
            findings,
          }),
        }),
      },
    }),
  );
}

test('host file field amplification is refused before generated allocation', (t) => {
  // A small file can contain thousands of empty messages. The actual reflection
  // reader must not allocate those messages before the structural limit fires.
  const bytes = frame(Array.from({ length: 4097 }, () => ({})));
  assert.ok(bytes.byteLength < 262144);
  const decode = t.mock.method(m.Request, 'fromBinary');
  assert.throws(() => m.readHostReport(bytes), { message: 'Limit' });
  assert.equal(decode.mock.callCount(), 0);
});

test('native host file keeps its source time and selected candidate facts', () => {
  // File parsing cannot invent receiver freshness or adopt an identity.
  const value = m.readHostReport(
    frame([
      {
        key: 'hardware',
        kind: m.AssetKind.DEVICE,
        fields: [{ name: 'name', value: { oneofKind: 'text', text: 'Native machine' } }],
      },
    ]),
  );
  assert.equal(value.observedAt, 100n);
  assert.equal(value.findings[0]?.key, 'hardware');
});
