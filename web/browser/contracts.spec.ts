import { test, expect } from '@playwright/test';
import { readFileSync } from 'node:fs';

type Contract = { bytes: number[]; state: string | null; json: string };
type Checked = { contract?: Contract; error?: string };
type Evidence = Record<'sourceId' | 'observedAtMs' | 'validUntilMs', string> & {
  fields: { name: string }[];
};
/** What the test reads of a record's JSON form. */
type Body = {
  operation: { revision: string };
  asset: Record<'imported' | 'observed', { evidence: Evidence }[]> & {
    intended: { field: { text: string } }[];
  };
  scan: Record<'connectionId' | 'scanId', string> & { candidates: unknown[] };
};

test('generated contracts preserve Rust values in a real browser', async ({ page }) => {
  // This harness runs the shipped codec in Chromium, including TextDecoder and
  // BigInt; it does not substitute a fake product UI for installation acceptance.
  await page.goto('about:blank');
  await page.addScriptTag({ path: 'dist/browser-corpus.js' });
  const root = new URL('../../dist/corpus/', import.meta.url);
  const rows = readFileSync(new URL('manifest.tsv', root), 'utf8').trim().split('\n');
  for (const row of rows) {
    const [name, expected] = row.split('\t') as [string, string];
    const bytes = Array.from(readFileSync(new URL(`${name}.bin`, root)));
    const checked = await page.evaluate((input): Checked => {
      const { checkContract } = globalThis as unknown as {
        checkContract: (bytes: number[]) => Contract;
      };
      try {
        return { contract: checkContract(input) };
      } catch (error) {
        return { error: (error as Error).message };
      }
    }, bytes);
    if (['Wire', 'UnknownField', 'DuplicateField', 'Limit'].includes(expected)) {
      expect(checked.error, name).toBe(expected);
    } else {
      expect(checked.contract?.bytes, name).toEqual(bytes);
      const contract = checked.contract!;
      const body = JSON.parse(contract.json) as Body;
      if (name === 'operation') {
        expect(contract.state).toBe('RECONCILING');
        expect(body.operation.revision).toBe('18446744073709551615');
      }
      if (name === 'partial_refresh' || name === 'partial_import') {
        // Chromium must preserve mixed freshness and explicit presence; a UI
        // must not receive one new timestamp that implicitly freshens old A.
        const { asset } = body;
        const groups = name === 'partial_import' ? asset.imported : asset.observed;
        expect(groups).toHaveLength(2);
        const [old, fresh] = groups.map((group) => group.evidence) as [Evidence, Evidence];
        expect(old.sourceId).toBe(fresh.sourceId);
        expect([
          old.observedAtMs,
          old.validUntilMs,
          fresh.observedAtMs,
          fresh.validUntilMs,
        ]).toEqual(['100', '200', '300', '400']);
        expect(old.fields.map((field) => field.name)).toEqual(['name', 'delta']);
        expect(fresh.fields).toEqual([
          { name: 'description', clear: 'NULL_VALUE' },
          { name: 'enabled', flag: false },
        ]);
        expect(asset.intended[0]?.field.text).toBe('accepted intent');
      }
      if (name === 'scan_full_page') {
        // The browser receives every row but each batch UUID appears only once
        // on the wire. Empty/missing per-row context cannot override the header.
        const { scan } = body;
        expect(scan.candidates).toHaveLength(128);
        for (const context of [scan.connectionId, scan.scanId]) {
          expect(
            Buffer.from(contract.bytes).toString('hex').split(Buffer.from(context).toString('hex'))
              .length - 1,
          ).toBe(1);
        }
      }
    }
  }
});
