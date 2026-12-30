import { test, expect, type Locator, type Page, type Request, type Route } from '@playwright/test';
import type { PartialMessage } from '@protobuf-ts/runtime';
import { spawn, execFile } from 'node:child_process';
import { promisify } from 'node:util';
import { mkdtemp, rm, writeFile, readFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { createServer } from 'node:http';
import type { AddressInfo } from 'node:net';
import { choose, openOptions, optionTexts, search } from './choose.ts';
import { openSavedView, savedViewRead, savedViews, toggleSection } from './navigation.ts';
import * as m from './messages.ts';
import type {
  AssetKind,
  AssetRef,
  Detail,
  Field,
  Item,
  PhysicalCableEnd,
  PhysicalEndpointMapping,
  PhysicalReplacement,
  PhysicalReplacementReview,
  PhysicalStep,
  Query,
  Relation,
} from './messages.ts';
import {
  extent,
  sentRequest,
  sizeFields,
  textField,
  textOf,
  workspaceClient,
  type Received,
} from './workspace-client.ts';

for (const width of [1440, 390])
  test(`segment rejection preserves the draft and uncertain retries at ${width}px`, async ({
    page,
  }) => {
    // Host-side revocation distinguishes a rejected first save from an uncertain prior attempt.
    const dir = await mkdtemp(join(tmpdir(), 'omloom-segment-rejection-'));
    let server = await host(dir);
    try {
      const { m, rpc } = workspaceClient(server.url);
      const vm = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.VIRTUAL_MACHINE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Revoked VM' } }],
          }),
        })
      ).mutation.targets[0];
      const port = Number(new URL(server.url).port);
      const denied = join(dir, 'denied.json');
      const hidden = join(dir, 'hidden.json');
      await writeFile(
        denied,
        JSON.stringify([
          {
            selection: { scope: 'all' },
            read: { mode: 'all' },
            write: { mode: 'selected', fields: ['name'] },
            writable: true,
          },
        ]),
      );
      await writeFile(
        hidden,
        JSON.stringify([
          {
            selection: { scope: 'kinds', kinds: ['ASSET_KIND_DEVICE'] },
            read: { mode: 'all' },
            write: { mode: 'all' },
            writable: true,
          },
        ]),
      );
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?asset=${vm.assetId}&incarnation=${vm.incarnation}`);
      await page.getByRole('button', { name: 'Record shared segment', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Shared L2 segment', exact: true });
      await dialog.getByLabel('Name (optional)', { exact: true }).fill('Revoked draft');
      await dialog.getByRole('button', { name: 'Review participation', exact: true }).click();
      await expect(dialog.getByRole('region', { name: 'Membership summary' })).toBeVisible();
      await server.stop();
      server = await host(dir, 'operator', denied, port);
      const rejected = page.waitForResponse((response) =>
        response.url().endsWith('/omloom.workspace.v1.Workspace/Call'),
      );
      await dialog
        .getByRole('button', { name: 'Save reviewed participation', exact: true })
        .click();
      const rejection = await rejected;
      await expect(dialog.getByLabel('Name (optional)', { exact: true })).toBeVisible();
      await expect(dialog.getByLabel('Name (optional)', { exact: true })).toHaveValue(
        'Revoked draft',
      );
      expect(rejection.headers()['omloom-mutation-outcome']).toBe('not-committed');
      await expect(
        dialog.getByRole('button', { name: 'Retry reviewed command', exact: true }),
      ).toHaveCount(0);
      await server.stop();
      server = await host(dir, 'operator', undefined, port);
      await dialog.getByRole('button', { name: 'Review participation', exact: true }).click();
      await expect(dialog.getByRole('region', { name: 'Membership summary' })).toBeVisible();
      const lose = async (route: Route) => {
        if (sentRequest(route).command.oneofKind === 'segment') {
          if (width === 1440) await route.fetch();
          await route.abort('failed');
        } else await route.continue();
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', lose);
      await dialog
        .getByRole('button', { name: 'Save reviewed participation', exact: true })
        .click();
      await expect(dialog.getByRole('alert')).toContainText('reviewed command is retained');
      await page.unroute('**/omloom.workspace.v1.Workspace/Call', lose);
      await server.stop();
      server = await host(dir, 'operator', width === 1440 ? hidden : denied, port);
      const retried = page.waitForResponse((response) =>
        response.url().endsWith('/omloom.workspace.v1.Workspace/Call'),
      );
      await dialog.getByRole('button', { name: 'Retry reviewed command', exact: true }).click();
      expect((await retried).headers()['omloom-mutation-outcome']).toBe(
        width === 1440 ? undefined : 'not-committed',
      );
      await expect(dialog.getByRole('alert')).toContainText('reviewed command is retained');
      await expect(
        dialog.getByRole('button', { name: 'Retry reviewed command', exact: true }),
      ).toBeVisible();
      await expect(
        dialog.getByRole('button', { name: 'Review participation', exact: true }),
      ).toHaveCount(0);
      await server.stop();
      server = await host(dir, 'operator', undefined, port);
      await dialog.getByRole('button', { name: 'Retry reviewed command', exact: true }).click();
      await expect(dialog).toBeHidden();
      const segments = (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.L2_DOMAIN], columns: ['name'], limit: 25 }),
        })
      ).page;
      expect(segments.total).toBe(1n);
      expect(segments.items[0].fields).toEqual([
        { name: 'name', value: { oneofKind: 'text', text: 'Revoked draft' } },
      ]);
    } finally {
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  });

test('segment panels use relation permissions on desktop and phone', async ({ page }) => {
  // Writable metadata alone cannot authorize relationship edits on the same disk inventory.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-segment-viewer-'));
  let server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const vm = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.VIRTUAL_MACHINE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Viewer VM' } }],
        }),
      })
    ).mutation.targets[0];
    const segment = (
      await rpc({
        oneofKind: 'segment',
        segment: m.Segment.create({ name: 'Viewer segment', participants: [{ subject: vm }] }),
      })
    ).mutation.targets.at(-1)!;
    const nameOnly = join(dir, 'name-only.json');
    await writeFile(
      nameOnly,
      JSON.stringify([
        {
          selection: { scope: 'all' },
          read: { mode: 'all' },
          write: { mode: 'selected', fields: ['name'] },
          writable: true,
        },
      ]),
    );
    for (const fixture of ['operator', 'viewer', 'name-only']) {
      if (fixture !== 'operator') {
        await server.stop();
        server = await host(
          dir,
          fixture === 'viewer' ? 'viewer' : 'operator',
          fixture === 'name-only' ? nameOnly : undefined,
        );
      }
      for (const width of [1440, 390]) {
        await page.setViewportSize({ width, height: 900 });
        for (const target of [vm, segment]) {
          await page.goto(
            `${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`,
          );
          const panel = page.getByRole('region', { name: 'L2 participation', exact: true });
          await expect(panel).toBeVisible();
          await expect(
            panel.getByRole('button', { name: 'Record shared segment', exact: true }),
          ).toHaveCount(fixture === 'operator' && target === vm ? 1 : 0);
          await panel.getByRole('button', { name: 'Show memberships', exact: true }).click();
          await expect(
            panel.getByRole('list', { name: 'Selected network projection', exact: true }),
          ).toContainText('Viewer segment');
          await expect(
            panel.getByRole('list', { name: 'Selected network projection', exact: true }),
          ).toContainText('interface unknown');
          await expect(
            panel.getByRole('button', { name: 'Refine participation', exact: true }),
          ).toHaveCount(fixture === 'operator' ? 1 : 0);
          expect(
            await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
          ).toBe(true);
        }
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('CSV keeps the selected prefix among multiple import contexts on desktop and phone', async ({
  browser,
}) => {
  // Choosing a network context creates membership, never ownership or an unscoped address.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-import-prefix-choice-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const prefixes = [];
      for (const [index, cidr] of ['192.0.2.0/24', '198.51.100.0/24'].entries())
        prefixes.push(
          (
            await rpc({
              oneofKind: 'network',
              network: m.Network.create({
                kind: m.AssetKind.PREFIX,
                name: `Import choice ${width}-${index}`,
                cidr,
                sharing: m.SharedUse.EXCLUSIVE,
              }),
            })
          ).mutation.targets[0],
        );
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        const scope = new URLSearchParams({ view: String(m.View.NETWORK) });
        for (const prefix of prefixes) {
          scope.append('scope', prefix.assetId);
          scope.append('scopeInc', prefix.incarnation);
        }
        await page.goto(`${server.url}/#/?${scope}`);
        if (width < 600) await page.getByRole('button', { name: 'More', exact: true }).click();
        await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Import inventory', exact: true });
        await expect(dialog).toBeVisible();
        await choose(
          dialog.getByRole('combobox', { name: 'Import context', exact: true }),
          `Import choice ${width}-1`,
        );
        await choose(
          dialog.getByRole('combobox', { name: 'New resource kind', exact: true }),
          'address reference',
        );
        await dialog
          .getByLabel('Source name', { exact: true })
          .fill(`Multiple prefix source ${width}`);
        const address = width === 1440 ? '198.51.100.9' : '198.51.100.10';
        await dialog
          .getByLabel('CSV', { exact: true })
          .fill(`external_id,address\nendpoint,${address}`);
        await dialog.getByLabel('CSV column', { exact: true }).fill('address');
        // The field mapped before the kind was chosen does not exist for an address.
        await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
        await expect(
          dialog.getByText('This field does not apply in this context.', { exact: true }),
        ).toBeVisible();
        await expect(
          dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
        ).toHaveCount(0);
        await choose(
          dialog.getByRole('combobox', { name: 'Inventory field', exact: true }),
          'IP address',
        );
        await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
        await expect(
          dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
        ).toBeVisible();
        await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
        await expect(dialog).toBeHidden();
        const items = (
          await rpc({
            oneofKind: 'query',
            query: m.Query.create({
              kinds: [m.AssetKind.ADDRESS_REFERENCE],
              search: address,
              columns: ['address'],
              limit: 10,
            }),
          })
        ).page.items;
        expect(items).toHaveLength(1);
        const relations = (
          await rpc({ oneofKind: 'read', read: m.Read.create({ target: items[0].target }) })
        ).detail.relations;
        expect(
          relations.filter((r) => r.kind === m.RelationKind.MEMBER_OF).map((r) => r.to),
        ).toEqual([prefixes[1]]);
        expect(relations.some((r) => r.kind === m.RelationKind.CONTAINS)).toBe(false);
        const selected = (
          await rpc({
            oneofKind: 'query',
            query: m.Query.create({
              roots: [prefixes[1]],
              kinds: [m.AssetKind.ADDRESS_REFERENCE],
              columns: ['address'],
              limit: 10,
            }),
          })
        ).page;
        expect(selected.items.map((item) => item.target)).toEqual([items[0].target]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('sparse address edits review explicit unspecified meaning and create a prefix on desktop and phone', async ({
  browser,
}) => {
  // Preserving an IP must still permit prefix creation, and explicit unknown meaning must be visible.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-sparse-address-review-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const target = (
        await rpc({
          oneofKind: 'address',
          address: m.Address.create({
            address: '192.0.2.9',
            meaning: m.AddressMeaning.DESTINATION,
          }),
        })
      ).mutation.targets[0];
      expect(
        (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item.fields.find(
          (f) => f.name === 'meaning',
        )?.value.text,
      ).toBe('ADDRESS_MEANING_DESTINATION');
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Edit resource', exact: true });
        // A mask-only edit must preserve the existing meaning through the UI request path.
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await expect(
          dialog.getByRole('combobox', { name: 'Address meaning change', exact: true }),
        ).toHaveValue('Preserve');
        await choose(
          dialog.getByRole('combobox', { name: 'Known prefix length change', exact: true }),
          'Set',
        );
        await dialog.getByLabel('Known prefix length', { exact: true }).fill('24');
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        expect(
          (
            await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })
          ).detail.item.fields.find((f) => f.name === 'meaning')?.value.text,
        ).toBe('ADDRESS_MEANING_DESTINATION');
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        await expect(
          dialog.getByRole('combobox', { name: 'IP address change', exact: true }),
        ).toHaveValue('Preserve');
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await choose(
          dialog.getByRole('combobox', { name: 'Known prefix length change', exact: true }),
          'Set',
        );
        await dialog.getByLabel('Known prefix length', { exact: true }).fill('24');
        await choose(
          dialog.getByRole('combobox', { name: 'Address meaning change', exact: true }),
          'Set',
        );
        await choose(
          dialog.getByRole('combobox', { name: 'Address meaning', exact: true }),
          'unspecified',
        );
        await choose(
          dialog.getByRole('combobox', { name: 'Prefix relationship', exact: true }),
          'New prefix, namespace unknown',
        );
        await dialog
          .getByLabel('Prefix name (optional)', { exact: true })
          .fill(`Sparse edit subnet ${width}`);
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        const review = dialog.getByRole('region', { name: 'Review known address', exact: true });
        await expect(review).toContainText('192.0.2.0/24');
        await expect(review.locator('dt').filter({ hasText: /^Address meaning$/ })).toBeVisible();
        await expect(review.locator('dd').filter({ hasText: /^unspecified$/ })).toBeVisible();
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
        expect(detail.item.target).toEqual(target);
        expect(detail.item.fields.find((f) => f.name === 'address')?.value.text).toBe('192.0.2.9');
        // Unknown meaning removes the previous assertion instead of persisting a redundant default.
        expect(detail.item.fields.find((f) => f.name === 'meaning')).toBeUndefined();
        const membership = detail.relations.filter((r) => r.kind === m.RelationKind.MEMBER_OF);
        expect(membership).toHaveLength(1);
        expect(
          (
            await rpc({ oneofKind: 'read', read: m.Read.create({ target: membership[0].to }) })
          ).detail.item.fields.find((f) => f.name === 'cidr')?.value.text,
        ).toBe('192.0.2.0/24');
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('retained assignment masks create prefixes without resetting meaning on desktop and phone', async ({
  browser,
}) => {
  // A retained mask must reach the relationship editor without resubmitting it as a change.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-retained-prefix-mask-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const target = (
        await rpc({
          oneofKind: 'address',
          address: m.Address.create({
            address: '192.0.2.9/24',
            meaning: m.AddressMeaning.DESTINATION,
          }),
        })
      ).mutation.targets[0];
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Edit resource', exact: true });
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await expect(
          dialog.getByRole('combobox', { name: 'Known prefix length change', exact: true }),
        ).toHaveValue('Preserve');
        await expect(
          dialog.getByRole('combobox', { name: 'Address meaning change', exact: true }),
        ).toHaveValue('Preserve');
        await choose(
          dialog.getByRole('combobox', { name: 'Prefix relationship', exact: true }),
          'New prefix, namespace unknown',
        );
        await dialog
          .getByLabel('Prefix name (optional)', { exact: true })
          .fill(`Retained subnet ${width}`);
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await expect(
          dialog.getByRole('region', { name: 'Review known address', exact: true }),
        ).toContainText('192.0.2.0/24');
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
        expect(detail.item.fields.find((f) => f.name === 'meaning')?.value.text).toBe(
          'ADDRESS_MEANING_DESTINATION',
        );
        expect(detail.relations.filter((r) => r.kind === m.RelationKind.MEMBER_OF)).toHaveLength(1);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('network options retain earlier pages and reset unselected search results on desktop and phone', async ({
  browser,
}) => {
  // Loading another page must not lose choices; a new search retains only explicit selections.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-option-pages-'));
  const server = await host(dir);
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    const spaces: AssetRef[] = [];
    for (let i = 0; i < 32; i++)
      spaces.push(
        await record(m.AssetKind.ADDRESS_SPACE, `Paged scope ${String(i).padStart(2, '0')}`),
      );
    for (const width of [1440, 390]) {
      const target = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: `Paged prefix ${width}`,
            cidr: width === 1440 ? '192.0.2.0/24' : '198.51.100.0/24',
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
        const dialog = page.getByRole('dialog', { name: 'Review network settings', exact: true });
        const options = dialog.getByRole('combobox', { name: 'Address space', exact: true });
        const shown = (index: number) =>
          `Paged scope ${String(index).padStart(2, '0')} · ${spaces[index].assetId.slice(-8)}`;
        await expect(
          dialog.getByRole('button', { name: 'More scope options', exact: true }),
        ).toBeVisible();
        await expect.poll(() => optionTexts(options)).toHaveLength(25);
        await dialog.getByRole('button', { name: 'More scope options', exact: true }).click();
        await expect(
          dialog.getByRole('button', { name: 'More scope options', exact: true }),
        ).toBeHidden();
        expect((await optionTexts(options)).sort()).toEqual(spaces.map((_, index) => shown(index)));
        await choose(options, shown(0));
        await dialog.getByLabel('Find scopes and groups', { exact: true }).fill('Paged scope 31');
        await dialog.getByRole('button', { name: 'Find matching options', exact: true }).click();
        await expect
          .poll(async () => (await optionTexts(options)).sort())
          .toEqual([shown(0), shown(31)]);
        await expect(options).toHaveValue(shown(0));
        const broader = dialog.getByRole('button', {
          name: 'Review broader network context',
          exact: true,
        });
        if (await broader.isVisible()) {
          await broader.click();
          await expect(dialog.getByRole('status')).toContainText('Context reviewed');
        }
        await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
        await expect(dialog).toBeHidden();
        expect(
          (
            await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })
          ).detail.item.fields.find((f) => f.name === 'address_space')?.value.text,
        ).toBe(`${spaces[0].assetId}/${spaces[0].incarnation}`);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('allocation form creates a canonical prefix without an optional label on desktop and phone', async ({
  browser,
}) => {
  // The allocation form itself must accept an empty label, not just import or known-address paths.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-unnamed-prefix-allocation-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const space = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.ADDRESS_SPACE,
            changes: [
              { name: 'name', value: { oneofKind: 'text', text: `Allocation namespace ${width}` } },
            ],
          }),
        })
      ).mutation.targets[0];
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        await page.goto(
          `${server.url}/#/?view=1&scope=${space.assetId}&scopeInc=${space.incarnation}`,
        );
        await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
        const dialog = page.getByRole('dialog');
        // An address needs a name; the same empty field is accepted once a prefix is chosen.
        await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
        await expect(dialog.getByRole('alert')).toHaveText('Enter a value.');
        await choose(dialog.getByLabel('Kind', { exact: true }), 'Prefix');
        await expect(dialog.getByLabel('Name (optional)', { exact: true })).toHaveValue('');
        await expect(dialog.getByRole('alert')).toHaveCount(0);
        await dialog.getByLabel('Address / prefix', { exact: true }).fill('192.0.2.1.5');
        await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
        // The server names the refused value, and the form shows it at that field.
        await expect(
          dialog
            .locator('.q-field')
            .filter({ has: page.getByLabel('Address / prefix', { exact: true }) })
            .getByRole('alert'),
        ).toHaveText('Enter a network in CIDR form, such as 192.0.2.0/24.');
        await dialog.getByLabel('Address / prefix', { exact: true }).fill('2001:db8:1::/64');
        await expect(dialog.locator('.q-field').getByRole('alert')).toHaveCount(0);
        await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(
          page.getByRole('button', { name: '2001:db8:1::/64, prefix', exact: true }),
        ).toBeVisible();
        const items = (
          await rpc({
            oneofKind: 'query',
            query: m.Query.create({
              view: m.View.NETWORK,
              roots: [space],
              kinds: [m.AssetKind.PREFIX],
              columns: ['name', 'cidr', 'address_space'],
              limit: 10,
            }),
          })
        ).page.items;
        expect(items).toHaveLength(1);
        expect(items[0].fields.find((f) => f.name === 'cidr')?.value.text).toBe('2001:db8:1::/64');
        expect(items[0].fields.find((f) => f.name === 'address_space')?.value.text).toBe(
          `${space.assetId}/${space.incarnation}`,
        );
        expect(items[0].fields.some((f) => f.name === 'name' && f.value.oneofKind === 'text')).toBe(
          false,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('prefix correction reviews domain changes and allocation ownership before acceptance', async ({
  browser,
}) => {
  // The confirmation must show canonical facts filled into an unresolved survivor, not internal keys.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-domain-review-'));
  const server = await host(dir);
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const scopes: AssetRef[] = [];
      for (const [kind, name] of [
        [m.AssetKind.ADDRESS_SPACE, 'Address space'],
        [m.AssetKind.L2_DOMAIN, 'L2 domain'],
        [m.AssetKind.VRF, 'Routing context'],
      ] as const)
        scopes.push(await record(kind, `${name} ${width}`));
      const canonical = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: `Allocated subnet ${width}`,
            cidr: '192.0.2.0/24',
            addressSpace: scopes[0],
            link: scopes[1],
            routing: scopes[2],
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const retained = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: `Unresolved subnet ${width}`,
            cidr: '192.0.2.0/24',
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const comparison = (
        await rpc({
          oneofKind: 'compareHostIdentity',
          compareHostIdentity: m.CompareHostIdentity.create({ left: canonical, right: retained }),
        })
      ).hostIdentityComparison;
      expect(comparison.left.domainLabels.find((f) => f.name === 'address_space')?.value.text).toBe(
        `Address space ${width}`,
      );
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        await page.goto(`${server.url}/#/?view=1&kind=${m.AssetKind.PREFIX}`);
        await page.getByRole('button', { name: 'Table', exact: true }).click();
        if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
        for (const name of [`Allocated subnet ${width}`, `Unresolved subnet ${width}`])
          await page.getByRole('checkbox', { name: `Select ${name}`, exact: true }).check();
        await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await dialog.getByRole('button', { name: 'Plan identity correction', exact: true }).click();
        await dialog.getByRole('radio', { name: /^Duplicate records of the same prefix/ }).check();
        await dialog.getByRole('button', { name: 'Continue', exact: true }).click();
        await choose(
          dialog.getByRole('combobox', { name: 'Retained identity', exact: true }),
          `Unresolved subnet ${width}`,
        );
        await dialog
          .getByRole('button', { name: 'Keep all retained field values', exact: true })
          .click();
        await dialog
          .getByRole('button', { name: 'Prepare correction preview', exact: true })
          .click();
        const review = dialog.getByRole('region', { name: 'Prefix domain changes', exact: true });
        for (const [index, label] of ['Address space', 'L2 domain', 'Routing context'].entries()) {
          const row = review
            .getByRole('listitem')
            .filter({ has: page.getByText(label, { exact: true }) });
          await expect(row).toContainText('Before: Unknown');
          await expect(row).toContainText(`After: ${label} ${width}`);
          await row.getByRole('button', { name: /Exact reference/ }).click();
          await expect(
            row.getByText(`After: ${scopes[index].assetId}/${scopes[index].incarnation}`, {
              exact: true,
            }),
          ).toBeVisible();
        }
        await expect(review).toContainText('Canonical allocation ownership moves');
        await expect(dialog).not.toContainText('allocation/');
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        await page.screenshot({
          path: `test-results/prefix-domain-review-${width}.png`,
          fullPage: true,
        });
        await dialog
          .getByRole('button', { name: 'Accept identity correction', exact: true })
          .click();
        await expect(
          dialog.getByRole('heading', { name: 'Correction applied', exact: true }),
        ).toBeVisible();
        const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: retained }) }))
          .detail.item;
        for (const [index, field] of ['address_space', 'link_scope', 'routing_context'].entries())
          expect(item.fields.find((f) => f.name === field)?.value.text).toBe(
            `${scopes[index].assetId}/${scopes[index].incarnation}`,
          );
        // The public conditional update checks the exact allocation owner before accepting a no-op.
        const basis = (
          await rpc({ oneofKind: 'query', query: m.Query.create({ columns: ['name'], limit: 1 }) })
        ).page.revision;
        const ownership = (
          await rpc({
            oneofKind: 'network',
            network: m.Network.create({
              target: retained,
              expected: item.revision,
              kind: m.AssetKind.PREFIX,
              cidr: '192.0.2.0/24',
              addressSpace: scopes[0],
              link: scopes[1],
              routing: scopes[2],
              sharing: m.SharedUse.EXCLUSIVE,
            }),
          })
        ).mutation;
        expect(ownership.targets).toEqual([retained]);
        expect(ownership.revision).toBe(basis);
        await dialog.getByRole('button', { name: 'Reverse this correction', exact: true }).click();
        await expect(
          dialog.getByRole('heading', { name: 'Correction reversed', exact: true }),
        ).toBeVisible();
        const original = (
          await rpc({ oneofKind: 'read', read: m.Read.create({ target: canonical }) })
        ).detail.item;
        const restored = (
          await rpc({
            oneofKind: 'network',
            network: m.Network.create({
              target: canonical,
              expected: original.revision,
              kind: m.AssetKind.PREFIX,
              cidr: '192.0.2.0/24',
              addressSpace: scopes[0],
              link: scopes[1],
              routing: scopes[2],
              sharing: m.SharedUse.EXCLUSIVE,
            }),
          })
        ).mutation;
        expect(restored.targets).toEqual([canonical]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

for (const width of [1440, 390])
  test(`prefix correction opens and accepts with more than 128 retained members at ${width}px`, async ({
    browser,
  }) => {
    // Retained memberships need server validation, not an unused full attachment list in the form.
    const dir = await mkdtemp(join(tmpdir(), 'omloom-large-prefix-review-'));
    const server = await host(dir);
    try {
      const { m, rpc } = workspaceClient(server.url);
      {
        const targets: AssetRef[] = [];
        for (const name of [`Retained ${width}`, `Duplicate ${width}`])
          targets.push(
            (
              await rpc({
                oneofKind: 'network',
                network: m.Network.create({
                  kind: m.AssetKind.PREFIX,
                  name,
                  cidr: '192.0.2.0/24',
                  sharing: m.SharedUse.EXCLUSIVE,
                }),
              })
            ).mutation.targets[0],
          );
        for (let index = 1; index <= 129; index++)
          await rpc({
            oneofKind: 'address',
            address: m.Address.create({ address: `192.0.2.${index}/24`, prefix: targets[0] }),
          });
        await rpc({
          oneofKind: 'address',
          address: m.Address.create({ address: '192.0.2.240/24', prefix: targets[1] }),
        });
        const page = await browser.newPage({ viewport: { width, height: 900 } });
        try {
          await page.goto(`${server.url}/#/?view=1&kind=${m.AssetKind.PREFIX}`);
          await page.getByRole('button', { name: 'Table', exact: true }).click();
          if (width === 390)
            await page.getByRole('button', { name: 'Select', exact: true }).click();
          for (const name of [`Retained ${width}`, `Duplicate ${width}`])
            await page.getByRole('checkbox', { name: `Select ${name}`, exact: true }).check();
          await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
          const dialog = page.getByRole('dialog');
          await dialog
            .getByRole('button', { name: 'Plan identity correction', exact: true })
            .click();
          await dialog
            .getByRole('radio', { name: /^Duplicate records of the same prefix/ })
            .check();
          await dialog.getByRole('button', { name: 'Continue', exact: true }).click();
          await choose(
            dialog.getByRole('combobox', { name: 'Retained identity', exact: true }),
            `Retained ${width}`,
          );
          await dialog
            .getByRole('button', { name: 'Keep all retained field values', exact: true })
            .click();
          await dialog
            .getByRole('button', { name: 'Prepare correction preview', exact: true })
            .click();
          await dialog
            .getByRole('button', { name: 'Accept identity correction', exact: true })
            .click();
          await expect(
            dialog.getByRole('heading', { name: 'Correction applied', exact: true }),
          ).toBeVisible();
          let next = '';
          const relations: Relation[] = [];
          do {
            const detail: Detail = (
              await rpc({
                oneofKind: 'read',
                read: m.Read.create({ target: targets[0], ...(next && { relationsCursor: next }) }),
              })
            ).detail;
            relations.push(...detail.relations);
            next = detail.relationsNext ?? '';
          } while (next);
          expect(relations).toHaveLength(130);
          expect(
            relations.every(
              (r) => r.kind === m.RelationKind.MEMBER_OF && r.to?.assetId === targets[0].assetId,
            ),
          ).toBe(true);
          expect(
            await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
          ).toBe(true);
        } finally {
          await page.close();
        }
      }
    } finally {
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  });

test('separately entered assignment masks create the reviewed prefix including slash zero', async ({
  browser,
}) => {
  // A submitted zero mask is known, and must behave exactly like a mask in the IP/CIDR input.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-mask-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const [width, mask, cidr] of [
      [1440, 24, '192.0.2.0/24'],
      [390, 0, '0.0.0.0/0'],
    ] as const) {
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        await page.goto(`${server.url}/#/?view=1`);
        await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
        await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.42');
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await choose(
          dialog.getByRole('combobox', { name: 'Known prefix length change', exact: true }),
          'Set',
        );
        await dialog.getByLabel('Known prefix length', { exact: true }).fill(String(mask));
        await expect(dialog.getByLabel('Prefix name (optional)', { exact: true })).toBeVisible();
        await dialog
          .getByLabel('Prefix name (optional)', { exact: true })
          .fill(`Separate mask ${mask}`);
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await expect(dialog.getByRole('region', { name: 'Review known address' })).toContainText(
          cidr,
        );
        await dialog.getByRole('button', { name: 'Back to input', exact: true }).click();
        await expect(dialog.getByLabel('Known prefix length', { exact: true })).toHaveValue(
          String(mask),
        );
        await expect(dialog.getByLabel('Prefix name (optional)', { exact: true })).toHaveValue(
          `Separate mask ${mask}`,
        );
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        const detail = (
          await rpc({
            oneofKind: 'read',
            read: m.Read.create({ target: await openedTarget(page) }),
          })
        ).detail;
        const membership = detail.relations.find(
          (relation) => relation.kind === m.RelationKind.MEMBER_OF,
        )!;
        expect(membership).toBeDefined();
        const prefix = (
          await rpc({ oneofKind: 'read', read: m.Read.create({ target: membership.to }) })
        ).detail.item;
        expect(prefix.fields.find((f) => f.name === 'cidr')?.value.text).toBe(cidr);
        expect(prefix.fields.find((f) => f.name === 'name')?.value.text).toBe(
          `Separate mask ${mask}`,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('changing the creation owner resets prefix choices without losing the address draft', async ({
  page,
}) => {
  // A prefix selected for one owner must not silently accompany a different creation context.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-owner-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const owners = [];
    for (const name of ['First server', 'Second server'])
      owners.push(
        (
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              kind: m.AssetKind.DEVICE,
              changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
            }),
          })
        ).mutation.targets[0],
      );
    const prefix = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          name: 'Previously selected subnet',
          cidr: '192.0.2.0/24',
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const scope =
      owners.map((owner) => `scope=${owner.assetId}`).join('&') +
      '&' +
      owners.map((owner) => `scopeInc=${owner.incarnation}`).join('&');
    await page.goto(`${server.url}/#/?view=1&${scope}`);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Create inside', { exact: true }), 'First server · device');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
    await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.42/24');
    await choose(
      dialog.getByLabel('Prefix relationship', { exact: true }),
      'Choose an existing prefix',
    );
    await choose(
      dialog.getByLabel('Existing prefix', { exact: true }),
      /Previously selected subnet$/,
    );
    await choose(dialog.getByLabel('Create inside', { exact: true }), 'Second server · device');
    await expect(dialog.getByLabel('IP address', { exact: true })).toHaveValue('192.0.2.42/24');
    await expect(dialog.getByLabel('Prefix relationship', { exact: true })).toHaveValue(
      'New prefix, namespace unknown',
    );
    await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
    await expect(dialog.getByRole('region', { name: 'Review known address' })).toContainText(
      'New prefix, namespace unknown',
    );
    await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
    await expect(dialog).toBeHidden();
    const detail = (
      await rpc({ oneofKind: 'read', read: m.Read.create({ target: await openedTarget(page) }) })
    ).detail;
    const memberships = detail.relations.filter(
      (relation) => relation.kind === m.RelationKind.MEMBER_OF,
    );
    expect(memberships).toHaveLength(1);
    expect(memberships[0].to.assetId).not.toBe(prefix.assetId);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('an allocation waits for the revision it is based on', async ({ page }) => {
  // Without that revision the server refuses the only person working as a conflict.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-allocation-basis-'));
  const server = await host(dir);
  const held = Promise.withResolvers<void>();
  try {
    const { m, rpc } = workspaceClient(server.url);
    const parent = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.L2_DOMAIN,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'LAN' } }],
        }),
      })
    ).mutation.targets[0];
    await page.route(`**/${m.Workspace.typeName}/*`, async (route) => {
      const bytes = route.request().postDataBuffer();
      const request = bytes && m.Request.fromBinary(bytes.subarray(5, 5 + bytes.readUInt32BE(1)));
      if (
        request?.command.oneofKind === 'query' &&
        request.command.query.kinds.includes(m.AssetKind.ADDRESS_GROUP)
      )
        await held.promise;
      await route.continue();
    });
    await page.goto(
      `${server.url}/#/?asset=${parent.assetId}&incarnation=${parent.incarnation}&view=${m.View.NETWORK}`,
    );
    await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name', { exact: true }).fill('Early VLAN');
    await dialog.getByLabel('VLAN ID', { exact: true }).fill('10');
    await expect(dialog.getByRole('button', { name: 'Allocate', exact: true })).toBeDisabled();
    held.resolve();
    await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('button', { name: 'Early VLAN', exact: true })).toBeVisible();
  } finally {
    held.resolve();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('network option searches cannot restore stale reference reads or cursors', async ({
  page,
}) => {
  // Hold a real selected-reference read while a later search acquires a newer inventory revision.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-option-race-'));
  const server = await host(dir);
  let release;
  try {
    const { m, rpc } = workspaceClient(server.url);
    const space = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.ADDRESS_SPACE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Z retained namespace' } }],
        }),
      })
    ).mutation.targets[0];
    const csv =
      'external_id,name\n' +
      Array.from({ length: 26 }, (_, i) => `${i},Alpha scope ${String(i).padStart(2, '0')}`).join(
        '\n',
      );
    const preview = (
      await rpc({
        oneofKind: 'import',
        import: m.Import.create({
          source: 'option-race',
          kind: m.AssetKind.VRF,
          csv,
          mappings: [{ source: 'name', field: 'name' }],
        }),
      })
    ).preview;
    await rpc({ oneofKind: 'import', import: m.Import.create({ preview: preview.id }) });
    const target = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Scoped address',
          cidr: '192.0.2.10/32',
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const waiting = Promise.withResolvers<void>();
    const held = Promise.withResolvers<void>();
    const delivered = Promise.withResolvers<void>();
    let first = true;
    release = () => held.resolve();
    await page.route(`**/${m.Workspace.typeName}/Call`, async (route) => {
      const { command } = sentRequest(route);
      if (!first || command.oneofKind !== 'read' || command.read.target?.assetId !== space.assetId)
        return route.continue();
      first = false;
      const response = await route.fetch();
      waiting.resolve();
      await held.promise;
      await route.fulfill({ response });
      delivered.resolve();
    });
    await page.goto(
      `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
    );
    await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await waiting.promise;
    await dialog.getByLabel('Find scopes and groups', { exact: true }).fill('Beta');
    await expect(
      dialog.getByRole('button', { name: 'More scope options', exact: true }),
    ).toBeHidden();
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.VRF,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Beta latest scope' } }],
      }),
    });
    await dialog.getByRole('button', { name: 'Find matching options', exact: true }).click();
    const routing = dialog.getByLabel('Routing context', { exact: true });
    await expect
      .poll(() => optionTexts(routing))
      .toEqual([expect.stringMatching(/^Beta latest scope · /)]);
    release();
    await delivered.promise;
    await page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    expect(await optionTexts(routing)).toEqual([expect.stringMatching(/^Beta latest scope · /)]);
    await expect(
      dialog.getByRole('button', { name: 'More scope options', exact: true }),
    ).toBeHidden();
    await expect(dialog.getByLabel('Address space', { exact: true })).toHaveValue(
      `Z retained namespace · ${space.assetId.slice(-8)}`,
    );
    await dialog.getByLabel('Find scopes and groups', { exact: true }).fill('');
    await dialog.getByRole('button', { name: 'Find matching options', exact: true }).click();
    await expect(
      dialog.getByRole('button', { name: 'More scope options', exact: true }),
    ).toBeVisible();
    await dialog.getByLabel('Find scopes and groups', { exact: true }).fill('Beta');
    await expect(
      dialog.getByRole('button', { name: 'More scope options', exact: true }),
    ).toBeHidden();
    await dialog.getByLabel('Name', { exact: true }).fill('Latest revision edit');
    await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
    await expect(dialog).toBeHidden();
    const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
    expect(item.fields.find((f) => f.name === 'name')?.value.text).toBe('Latest revision edit');
  } finally {
    release?.();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('known address final review includes every submitted fact on desktop and phone', async ({
  browser,
}) => {
  // Reviewing an address must not silently conceal the meaning or accompanying accepted fields.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-address-review-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const definition = (
      await rpc({
        oneofKind: 'definition',
        definition: m.Definition.create({
          name: 'Purpose',
          type: m.FieldType.TEXT,
          kinds: [m.AssetKind.ADDRESS_REFERENCE],
        }),
      })
    ).definitions.items[0];
    for (const width of [1440, 390]) {
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        await page.goto(`${server.url}/#/?view=1`);
        await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
        await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.42');
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await choose(
          dialog.getByRole('combobox', { name: 'Known local VLAN tag change', exact: true }),
          'Set',
        );
        await dialog.getByLabel('Known local VLAN tag', { exact: true }).fill('101');
        await choose(
          dialog.getByRole('combobox', { name: 'Address meaning change', exact: true }),
          'Set',
        );
        await choose(dialog.getByLabel('Address meaning', { exact: true }), 'destination');
        await dialog
          .getByLabel('Description', { exact: true })
          .fill('Printer management destination');
        await choose(dialog.getByRole('combobox', { name: 'Purpose change', exact: true }), 'Set');
        await dialog.getByLabel('Purpose', { exact: true }).fill('Family printer');
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        const review = dialog.getByRole('region', { name: 'Review known address', exact: true });
        for (const value of [
          'destination',
          'Known local VLAN tag',
          '101',
          'Description',
          'Printer management destination',
          'Purpose',
          'Family printer',
        ])
          await expect(review).toContainText(value);
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        const target = await openedTarget(page);
        const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail
          .item;
        expect(item.fields.find((f) => f.name === 'meaning')?.value.text).toBe(
          'ADDRESS_MEANING_DESTINATION',
        );
        expect(item.fields.find((f) => f.name === 'vlan_tag')?.value.integer).toBe(101n);
        expect(item.fields.find((f) => f.name === 'description')?.value.text).toBe(
          'Printer management destination',
        );
        expect(item.fields.find((f) => f.name === definition.id)?.value.text).toBe(
          'Family printer',
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('phone local resources identify unnamed prefixes by CIDR', async ({ page }) => {
  // The local navigation must describe a subnet, not substitute an opaque ID suffix.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-phone-prefix-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const space = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.ADDRESS_SPACE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Home namespace' } }],
        }),
      })
    ).mutation.targets[0];
    await rpc({
      oneofKind: 'network',
      network: m.Network.create({
        kind: m.AssetKind.PREFIX,
        cidr: '192.0.2.0/24',
        addressSpace: space,
        sharing: m.SharedUse.EXCLUSIVE,
      }),
    });
    await page.setViewportSize({ width: 390, height: 900 });
    await page.goto(
      `${server.url}/#/?view=1&asset=${space.assetId}&incarnation=${space.incarnation}`,
    );
    const local = page.getByRole('region', { name: 'Local resources', exact: true });
    await local.getByRole('button', { name: '192.0.2.0/24', exact: true }).click();
    await expect(
      page.getByRole('region', { name: 'Resource details' }).getByRole('heading', { level: 2 }),
    ).toHaveText('192.0.2.0/24');
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

for (const width of [1440, 390])
  test(`inventory CSV exports retain the visible unnamed prefix CIDR at ${width}px`, async ({
    browser,
  }) => {
    // Export must use the displayed projection rather than silently dropping its fallback identity.
    const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-export-'));
    const server = await host(dir);
    try {
      const { m, rpc } = workspaceClient(server.url);
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          cidr: '192.0.2.0/24',
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      });
      const columns = ['name'];
      for (let index = 0; index < 31; index++) {
        const result = await rpc({
          oneofKind: 'definition',
          definition: m.Definition.create({
            name: `Selected field ${index}`,
            type: m.FieldType.TEXT,
            kinds: [m.AssetKind.PREFIX],
          }),
        });
        columns.push(result.definitions.items[0].id);
      }
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        for (const view of [m.View.OVERVIEW, m.View.NETWORK]) {
          await page.goto(
            `${server.url}/#/?view=${view}&kind=${m.AssetKind.PREFIX}&columns=${encodeURIComponent(columns.join(','))}`,
          );
          const name = view === m.View.NETWORK ? '192.0.2.0/24, prefix' : '192.0.2.0/24';
          const resource = page.getByRole('button', { name, exact: true });
          await expect(resource).toBeVisible();
          await expect(resource).toHaveAttribute('title', '192.0.2.0/24');
          expect(
            await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth),
          ).toBe(true);
          if (
            width < 600 &&
            (await page
              .getByRole('button', { name: 'More', exact: true })
              .getAttribute('aria-expanded')) !== 'true'
          )
            await page.getByRole('button', { name: 'More', exact: true }).click();
          const pending = page.waitForEvent('download');
          await page.getByRole('button', { name: 'Export matching results', exact: true }).click();
          const csv = await readFile(await (await pending).path(), 'utf8');
          expect(csv.split('\n')[0].split(',')).toContain('cidr');
          for (const column of columns) expect(csv.split('\n')[0].split(',')).toContain(column);
          expect(csv).toContain('192.0.2.0/24');
          if (
            width < 600 &&
            (await page
              .getByRole('button', { name: 'More', exact: true })
              .getAttribute('aria-expanded')) === 'true'
          )
            await page.getByRole('button', { name: 'More', exact: true }).click();
          if (view === m.View.NETWORK)
            await page.getByRole('button', { name: 'Table', exact: true }).click();
          await expect(page.getByText('1 resource', { exact: true })).toBeVisible();
          if (width < 600) await page.getByRole('button', { name: 'Select', exact: true }).click();
          await page.getByRole('checkbox', { name: /^Select 192\.0\.2\.0\/24/ }).check();
          await expect(page.getByText('1 selected', { exact: true })).toBeVisible();
          const selected = page.waitForEvent('download');
          await page.getByRole('button', { name: 'Download selected (1)', exact: true }).click();
          expect(await readFile(await (await selected).path(), 'utf8')).toBe(csv);
          await page.getByRole('button', { name: 'Fields and preview', exact: true }).click();
          const dialog = page.getByRole('dialog', { name: 'Fields and preview' });
          const title = dialog.getByRole('checkbox', { name: 'Include prefix CIDR with Name' });
          await expect(title).toBeChecked();
          await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
          await expect(dialog.getByLabel('CSV preview')).toHaveText(csv.trimEnd());
          await title.uncheck();
          await expect(
            dialog.getByRole('button', { name: 'Download CSV', exact: true }),
          ).toBeDisabled();
          await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
          await expect(dialog.getByLabel('CSV preview')).toBeVisible();
          expect(
            (await dialog.getByLabel('CSV preview').innerText()).split('\n')[0].split(','),
          ).not.toContain('cidr');
          await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
          if (width < 600)
            await page.getByRole('button', { name: 'Cancel selection', exact: true }).click();
        }
      } finally {
        await page.close();
      }
    } finally {
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  });

test('prefix searches invalidate old cursors and ignore late real responses', async ({ page }) => {
  // Reordered transport delivery must not replace the current search or restore its old cursor.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-search-race-'));
  const server = await host(dir);
  let release;
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const name of ['Alpha 1', 'Alpha 2', 'Alpha 3', 'Alpha 4', 'Beta'])
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          name,
          cidr: '192.0.2.0/24',
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      });
    const waiting = Promise.withResolvers<void>();
    const held = Promise.withResolvers<void>();
    const delivered = Promise.withResolvers<void>();
    release = () => held.resolve();
    await page.route(`**/${m.Workspace.typeName}/Call`, async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind !== 'query' || command.query.search !== 'Alpha')
        return route.continue();
      const response = await route.fetch();
      waiting.resolve();
      await held.promise;
      await route.fulfill({ response });
      delivered.resolve();
    });
    await page.goto(`${server.url}/#/?view=1`);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
    await choose(
      dialog.getByLabel('Prefix relationship', { exact: true }),
      'Choose an existing prefix',
    );
    await expect(dialog.getByRole('button', { name: 'More prefixes', exact: true })).toBeVisible();
    await dialog.getByLabel('Find a prefix', { exact: true }).fill('Alpha');
    await expect(dialog.getByRole('button', { name: 'More prefixes', exact: true })).toBeHidden();
    await dialog.getByRole('button', { name: 'Find prefixes', exact: true }).click();
    await waiting.promise;
    await dialog.getByLabel('Find a prefix', { exact: true }).fill('Beta');
    await dialog.getByRole('button', { name: 'Find prefixes', exact: true }).click();
    // The current answer arrives while the first one is still held back.
    await expect(dialog.getByRole('button', { name: 'Find prefixes', exact: true })).toBeEnabled();
    const options = (
      await openOptions(dialog.getByLabel('Existing prefix', { exact: true }))
    ).getByRole('option');
    await expect(options).toHaveCount(1);
    await expect(options.last()).toContainText('Beta');
    release();
    await delivered.promise;
    // Let the browser consume and render the released real response before checking absence.
    await page.evaluate(
      () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
    );
    await expect(options).toHaveCount(1);
    await expect(options.last()).toContainText('Beta');
    await expect(dialog.getByRole('button', { name: 'More prefixes', exact: true })).toBeHidden();
  } finally {
    release?.();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('CSV imports expose prefix allocations inside namespaces and canonical prefixes', async ({
  browser,
}) => {
  // Allocation-only parents must remain selectable in the same bounded import context.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-scoped-prefix-import-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const space = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.ADDRESS_SPACE,
            changes: [
              { name: 'name', value: { oneofKind: 'text', text: `Import namespace ${width}` } },
            ],
          }),
        })
      ).mutation.targets[0];
      const prefix = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: `Import parent ${width}`,
            cidr: '192.0.2.0/24',
            addressSpace: space,
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        for (const [index, parent] of [space, prefix].entries()) {
          await page.goto(
            `${server.url}/#/?view=1&scope=${parent.assetId}&scopeInc=${parent.incarnation}`,
          );
          if (
            width < 600 &&
            (await page
              .getByRole('button', { name: 'More', exact: true })
              .getAttribute('aria-expanded')) !== 'true'
          )
            await page.getByRole('button', { name: 'More', exact: true }).click();
          await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
          const dialog = page.getByRole('dialog');
          await choose(
            dialog.getByRole('combobox', { name: 'New resource kind', exact: true }),
            'prefix',
          );
          await dialog.getByLabel('Source name').fill(`Scoped import ${width}-${index}`);
          const cidr = index ? '192.0.2.0/25' : '198.51.100.0/24';
          await dialog.getByLabel('CSV', { exact: true }).fill(`external_id,cidr\nsubnet,${cidr}`);
          await dialog.getByLabel('CSV column').fill('cidr');
          await choose(
            dialog.getByRole('combobox', { name: 'Inventory field', exact: true }),
            'Prefix CIDR',
          );
          await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
          await expect(
            dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
          ).toBeVisible();
          await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
          await expect(dialog).toBeHidden();
          const items = (
            await rpc({
              oneofKind: 'query',
              query: m.Query.create({
                view: m.View.NETWORK,
                roots: [space],
                kinds: [m.AssetKind.PREFIX],
                columns: ['cidr', 'address_space'],
                limit: 10,
              }),
            })
          ).page.items;
          const imported = items.find((item) =>
            item.fields.some((f) => f.name === 'cidr' && f.value.text === cidr),
          )!;
          expect(imported).toBeDefined();
          expect(imported.fields.find((f) => f.name === 'address_space')?.value.text).toBe(
            `${space.assetId}/${space.incarnation}`,
          );
          if (index) {
            // A Prefix is also a known-address context, not that address's ownership parent.
            if (
              width < 600 &&
              (await page
                .getByRole('button', { name: 'More', exact: true })
                .getAttribute('aria-expanded')) !== 'true'
            )
              await page.getByRole('button', { name: 'More', exact: true }).click();
            await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
            const known = page.getByRole('dialog');
            await choose(
              known.getByRole('combobox', { name: 'New resource kind', exact: true }),
              'address reference',
            );
            await known.getByLabel('Source name').fill(`Known address in prefix ${width}`);
            const address = width === 1440 ? '192.0.2.9' : '192.0.2.10';
            await known
              .getByLabel('CSV', { exact: true })
              .fill(`external_id,address\nendpoint,${address}/24`);
            await known.getByLabel('CSV column').fill('address');
            await choose(
              known.getByRole('combobox', { name: 'Inventory field', exact: true }),
              'IP address',
            );
            await known.getByRole('button', { name: 'Prepare preview', exact: true }).click();
            await known.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
            await expect(known).toBeHidden();
            const facts = (
              await rpc({
                oneofKind: 'query',
                query: m.Query.create({
                  kinds: [m.AssetKind.ADDRESS_REFERENCE],
                  search: address,
                  columns: ['address', 'binding'],
                  limit: 10,
                }),
              })
            ).page.items;
            expect(facts).toHaveLength(1);
            expect(facts[0].fields.some((f) => f.name === 'binding')).toBe(false);
            const detail = (
              await rpc({ oneofKind: 'read', read: m.Read.create({ target: facts[0].target }) })
            ).detail;
            expect(
              detail.relations.some(
                (r) => r.kind === m.RelationKind.MEMBER_OF && r.to?.assetId === parent.assetId,
              ),
            ).toBe(true);
            expect(
              detail.relations.some(
                (r) => r.kind === m.RelationKind.CONTAINS && r.from?.assetId === parent.assetId,
              ),
            ).toBe(false);
          }
        }
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('prefix network edits explicitly remove labels on desktop and phone', async ({ browser }) => {
  // Empty edited labels are explicit clears, not the preserve behavior of untouched fields.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-label-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const target = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: `Temporary label ${width}`,
            cidr: '192.0.2.0/24',
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const page = await browser.newPage({ viewport: { width, height: 900 } });
      try {
        await page.goto(
          `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await dialog.getByLabel('Name (optional)', { exact: true }).fill('');
        await dialog.getByLabel('Address / prefix', { exact: true }).fill('192.0.2.0/25');
        await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(
          page.getByRole('region', { name: 'Resource details' }).getByRole('heading', { level: 2 }),
        ).toHaveText('192.0.2.0/25');
        const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail
          .item;
        expect(item.target).toEqual(target);
        expect(item.fields.find((f) => f.name === 'cidr')?.value).toEqual({
          oneofKind: 'text',
          text: '192.0.2.0/25',
        });
        expect(item.fields.some((f) => f.name === 'name' && f.value.oneofKind === 'text')).toBe(
          false,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

for (const width of [1440, 390])
  test(`known prefix refinement, contextual creation, merge and CSV at ${width}px`, async ({
    browser,
  }) => {
    // The same stored identities pass through the real desktop/phone forms and reviewed correction.
    const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-refine-'));
    const server = await host(dir);
    const page = await browser.newPage({
      viewport: { width, height: 900 },
      isMobile: width < 600,
      hasTouch: width < 600,
    });
    try {
      const { m, rpc } = workspaceClient(server.url);
      const namespace = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.ADDRESS_SPACE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Workshop namespace' } }],
          }),
        })
      ).mutation.targets[0];
      const prefix = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.PREFIX,
            name: 'Workshop subnet',
            cidr: '192.0.2.0/24',
            sharing: m.SharedUse.EXCLUSIVE,
          }),
        })
      ).mutation.targets[0];
      const path = `/#/?view=1&asset=${prefix.assetId}&incarnation=${prefix.incarnation}`;
      await page.goto(server.url + path);
      const creationContext =
        width < 600 ? page.getByRole('region', { name: 'Local resources', exact: true }) : page;
      await creationContext.getByRole('button', { name: '+ Create resource', exact: true }).click();
      let dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
      await expect(dialog.getByLabel('Prefix relationship', { exact: true })).toHaveValue(
        'Choose an existing prefix',
      );
      await expect(dialog.getByLabel('Existing prefix', { exact: true })).toHaveValue(
        /Workshop subnet$/,
      );
      await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.20');
      await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
      await expect(dialog.getByRole('region', { name: 'Review known address' })).toContainText(
        'Selected prefix',
      );
      await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
      await expect(dialog).toBeHidden();
      // Saving closes the dialog before metadata refresh opens the accepted address.
      // Complete that navigation before returning to the prefix for its next edit.
      await expect(
        page
          .getByRole('region', { name: 'Resource details', exact: true })
          .getByRole('heading', { name: '192.0.2.20', exact: true }),
      ).toBeVisible();
      await page.goto(server.url + path);
      await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Address space', { exact: true }),
        `Workshop namespace · ${namespace.assetId.slice(-8)}`,
      );
      await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        namespace.assetId,
      );
      const retained = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: prefix }) }))
        .detail.item;
      expect(retained.target).toEqual(prefix);
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          cidr: '192.0.2.0/24',
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      });
      await page.goto(`${server.url}/#/?view=1`);
      await page.getByRole('button', { name: 'Table', exact: true }).click();
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      await page.getByRole('checkbox', { name: 'Select Workshop subnet', exact: true }).check();
      await page
        .getByRole('checkbox', { name: /^Select 192\.0\.2\.0\/24 \([0-9a-f]{8}\)$/ })
        .check();
      await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Plan identity correction', exact: true }).click();
      await dialog
        .getByRole('radio', { name: 'Duplicate records of the same prefix', exact: true })
        .check();
      await dialog.getByRole('button', { name: 'Continue', exact: true }).click();
      const identity = dialog.getByRole('combobox', { name: 'Retained identity', exact: true });
      expect(
        (await optionTexts(identity)).filter((text) =>
          /^192\.0\.2\.0\/24 \([0-9a-f]{8}\)$/.test(text),
        ),
      ).toHaveLength(1);
      // The retiring prefix has no recorded fields, so no value is left to choose.
      await choose(identity, 'Workshop subnet');
      await dialog.getByRole('button', { name: 'Prepare correction preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review identity correction', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Accept identity correction', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Correction applied', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Close', exact: true }).click();
      if (width < 600) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Source name').fill(`Known prefix source ${width}`);
      await choose(
        dialog.getByRole('combobox', { name: 'New resource kind', exact: true }),
        'prefix',
      );
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,cidr\nprefix-1,198.51.100.0/24');
      await dialog.getByLabel('CSV column').fill('cidr');
      await choose(
        dialog.getByRole('combobox', { name: 'Inventory field', exact: true }),
        'Prefix CIDR',
      );
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
      await expect(dialog).toBeHidden();
      const prefixes = (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.PREFIX], columns: ['cidr'], limit: 10 }),
        })
      ).page;
      expect(prefixes.total).toBe(2n);
      expect(
        prefixes.items.some((item) =>
          item.fields.some(
            (field) => field.value.oneofKind === 'text' && field.value.text === '198.51.100.0/24',
          ),
        ),
      ).toBe(true);
      await expect(
        page.getByRole('button', { name: '198.51.100.0/24', exact: true }),
      ).toBeVisible();
      if (
        width < 600 &&
        (await page
          .getByRole('button', { name: 'More', exact: true })
          .getAttribute('aria-expanded')) !== 'true'
      )
        await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Source name').fill(`Known address source ${width}`);
      await choose(
        dialog.getByRole('combobox', { name: 'New resource kind', exact: true }),
        'address reference',
      );
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill(
          'external_id,address,create_prefix,prefix_name\nendpoint-1,203.0.113.9/24,true,Remote subnet',
        );
      for (const [index, [field, destination]] of [
        ['address', 'IP address'],
        ['create_prefix', 'Ensure prefix membership'],
        ['prefix_name', 'Optional prefix name'],
      ].entries()) {
        if (index) await dialog.getByRole('button', { name: 'Add mapping', exact: true }).click();
        await dialog.getByLabel('CSV column', { exact: true }).nth(index).fill(field);
        await choose(
          dialog.getByRole('combobox', { name: 'Inventory field', exact: true }).nth(index),
          destination,
        );
      }
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Remote subnet', exact: true }).click();
      await expect(page.getByRole('button', { name: '203.0.113.9', exact: true })).toBeVisible();
      await page.goto(server.url + path);
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Name change', { exact: true }), 'Clear explicitly');
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: '192.0.2.0/24', exact: true }),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await page.screenshot({
        path: `test-results/prefix-refinement-${width}.png`,
        fullPage: true,
      });
    } finally {
      await page.close();
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  });

test('known IP/CIDR review preserves drafts and atomically creates an unresolved prefix on desktop and phone', async ({
  browser,
}) => {
  // A host address is not a network identity; review/back must not lose input or allocate an IP.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-known-prefix-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?view=1`);
        await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
        const raw = '192.0.2.19/24 brd 192.0.2.254';
        await dialog.getByLabel('IP address', { exact: true }).fill(raw);
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await expect(dialog.getByRole('region', { name: 'Review known address' })).toContainText(
          '192.0.2.0/24',
        );
        await expect(dialog).toContainText('Calculated subnet broadcast: 192.0.2.255');
        await expect(dialog).toContainText('192.0.2.254');
        await dialog.getByRole('button', { name: 'Back to input', exact: true }).click();
        await expect(dialog.getByLabel('IP address', { exact: true })).toHaveValue(raw);
        await expect(dialog.getByLabel('Prefix relationship', { exact: true })).toHaveValue(
          'New prefix, namespace unknown',
        );
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await expect(dialog.getByRole('region', { name: 'Review known address' })).toContainText(
          '192.0.2.0/24',
        );
        await page.screenshot({ path: `test-results/known-prefix-review-${width}.png` });
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
          '192.0.2.19',
        );
        await page.reload();
        await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
          '192.0.2.254',
        );
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
        await choose(
          dialog.getByLabel('Explicit endpoint broadcast change', { exact: true }),
          'Clear explicitly',
        );
        await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
        await expect(dialog).toContainText('The recorded endpoint broadcast will be cleared.');
        await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('term', { name: /^broadcast$/i }),
        ).toHaveCount(0);
        await expect(page.getByRole('region', { name: 'Resource details' })).not.toContainText(
          '192.0.2.254',
        );
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        await page.screenshot({ path: `test-results/known-prefix-${width}.png`, fullPage: true });
        await page.goto(`${server.url}/#/?view=1`);
        await page.getByRole('button', { name: 'Table', exact: true }).click();
        if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
        await expect(
          page.getByRole('checkbox', { name: /^Select 192\.0\.2\.0\/24 \([0-9a-f]{8}\)$/ }),
        ).toHaveCount(width === 1440 ? 1 : 2);
      } finally {
        await page.close();
      }
    }
    const prefixes = (
      await rpc({
        oneofKind: 'query',
        query: m.Query.create({
          kinds: [m.AssetKind.PREFIX],
          columns: ['name', 'cidr', 'address_space'],
          limit: 10,
        }),
      })
    ).page;
    expect(prefixes.total).toBe(2n);
    for (const item of prefixes.items) {
      expect(item.fields.find((field) => field.name === 'name')).toBeUndefined();
      expect(item.fields.find((field) => field.name === 'address_space')).toBeUndefined();
      expect(item.fields.find((field) => field.name === 'cidr')?.value).toEqual({
        oneofKind: 'text',
        text: '192.0.2.0/24',
      });
    }
    const spaces = (
      await rpc({
        oneofKind: 'query',
        query: m.Query.create({ kinds: [m.AssetKind.ADDRESS_SPACE], limit: 1 }),
      })
    ).page;
    expect(spaces.total).toBe(0n);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

async function host(directory: string, fixture = 'operator', grants?: string, port = 0) {
  const args = [
    '--data',
    directory,
    '--ui',
    'dist/app',
    '--fixture',
    fixture,
    '--port',
    String(port),
  ];
  if (grants) args.push('--grants', grants);
  const child = spawn('target/debug/omloom-dev', args, { stdio: ['ignore', 'pipe', 'pipe'] });
  const url = await new Promise<string>((resolve, reject) => {
    let output = '';
    const timer = setTimeout(() => {
      child.kill('SIGINT');
      reject(Error(`Host startup timed out: ${output}`));
    }, 300_000);
    child.stdout.on('data', (chunk) => {
      output += chunk;
      const match = output.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (match) {
        clearTimeout(timer);
        resolve(match[0]);
      }
    });
    child.stderr.on('data', (chunk) => {
      output += chunk;
    });
    child.once('exit', (code) => {
      clearTimeout(timer);
      reject(Error(`Host exited ${code}: ${output}`));
    });
  });
  return {
    url,
    async crash() {
      const exit = new Promise((resolve) => child.once('exit', resolve));
      child.kill('SIGKILL');
      await exit;
    },
    async stop() {
      if (child.exitCode !== null || child.signalCode !== null) return;
      const exit = new Promise((resolve) => child.once('exit', resolve));
      child.kill('SIGINT');
      await exit;
    },
  };
}
async function create(page: Page, name: string, kind = 'DEVICE') {
  // These fixtures create independent roots. Child creation has its own scoped journey.
  const close = page.getByRole('button', { name: 'Close resource details', exact: true });
  if (await close.isVisible()) {
    await close.click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
  }
  await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await choose(
    dialog.getByLabel('Resource kind', { exact: true }),
    kind.toLowerCase().replaceAll('_', ' '),
  );
  await dialog.getByLabel('Name', { exact: true }).fill(name);
  await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
  await expect(dialog).toBeHidden();
  await expect(
    page
      .getByRole('region', { name: 'Resource details' })
      .getByRole('heading', { name, exact: true }),
  ).toBeVisible();
  return openedTarget(page);
}

async function openedTarget(page: Page): Promise<AssetRef> {
  // Saving closes the dialog before the asynchronous route and detail read complete.
  await expect(page.getByRole('region', { name: 'Resource details', exact: true })).toBeVisible();
  const params = new URLSearchParams(new URL(page.url()).hash.split('?')[1]);
  const assetId = params.get('asset'),
    incarnation = params.get('incarnation');
  if (!assetId || !incarnation) throw Error(`No resource in the address: ${page.url()}`);
  return { assetId, incarnation };
}

test('saved physical plans return to their first page on desktop and phone', async ({
  browser,
}) => {
  // Paginating must not strand the earlier plans until the entire workspace is reopened.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-plan-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const owner = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.SITE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Plan page owner' } }],
        }),
      })
    ).mutation.targets[0];
    for (let i = 0; i < 26; i++)
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'save',
            save: {
              plan: m.PhysicalPlan.create({
                name: `Paged draft ${i}`,
                materials: [{ name: 'Requested spare', kind: m.AssetKind.DEVICE, quantity: 1 }],
              }),
            },
          },
        }),
      });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${owner.assetId}&incarnation=${owner.incarnation}`);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const list = page.getByRole('region', { name: 'Saved physical plans', exact: true });
        await expect(list.locator('li')).toHaveCount(25);
        const first = await list.locator('li').allTextContents();
        await list.getByRole('button', { name: 'Next saved plans', exact: true }).click();
        await expect(list.locator('li')).toHaveCount(1);
        await expect(
          list.getByRole('button', { name: 'First saved plans', exact: true }),
        ).toBeVisible();
        await list.getByRole('button', { name: 'First saved plans', exact: true }).click();
        await expect(list.locator('li')).toHaveCount(25);
        expect(await list.locator('li').allTextContents()).toEqual(first);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('component positions return to their previous page on desktop and phone', async ({
  browser,
}) => {
  // A successful next-page read must retain the cursor needed to return, without reloading the asset.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-position-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const owner = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Position page owner' } }],
        }),
      })
    ).mutation.targets[0];
    for (let i = 0; i < 26; i++)
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'position',
            position: {
              owner,
              structuralKey: `bay/${i}`,
              name: `Drive bay ${i}`,
              componentKind: m.PhysicalComponentKind.DISK,
            },
          },
        }),
      });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${owner.assetId}&incarnation=${owner.incarnation}`);
        await page.getByText('Component positions and bays', { exact: true }).click();
        const positions = page.locator('.physical-positions');
        await expect(positions.getByRole('listitem')).toHaveCount(25);
        const first = await positions.getByRole('listitem').allTextContents();
        await positions
          .getByRole('button', { name: 'Next component positions', exact: true })
          .click();
        await expect(positions.getByRole('listitem')).toHaveCount(1);
        await expect(
          positions.getByRole('button', { name: 'Previous component positions', exact: true }),
        ).toBeVisible();
        await positions
          .getByRole('button', { name: 'Previous component positions', exact: true })
          .click();
        await expect(positions.getByRole('listitem')).toHaveCount(25);
        expect(await positions.getByRole('listitem').allTextContents()).toEqual(first);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('a move requires its source enclosure on desktop and phone', async ({ browser }) => {
  // Target occupants cannot silently become the source of a requested move.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-move-source-'));
  const server = await host(dir);
  try {
    const { rpc, revision, create: resource } = workspaceClient(server.url);
    const site = await resource(m.AssetKind.SITE, 'Move destination'),
      old = await resource(m.AssetKind.DEVICE, 'Established destination device');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: old, to: site, kind: m.RelationKind.INSTALLED_IN },
      }),
    });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${site.assetId}&incarnation=${site.incarnation}`);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByRole('button', { name: 'Replace, remove or move a part', exact: true })
          .click();
        await planner
          .getByLabel('Move an established part from another enclosure', { exact: true })
          .check();
        await choose(
          planner.getByRole('combobox', { name: 'Known predecessor or moving part', exact: true }),
          'Established destination device',
        );
        const before = await revision();
        await planner
          .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
          .click();
        await expect(planner.getByRole('alert')).toHaveText(
          'Choose the source enclosure before choosing the established part.',
        );
        await expect(planner.locator('.planned-items>li')).toHaveCount(0);
        expect(await revision()).toBe(before);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('physical planning enters the enclosing selection on desktop and phone', async ({
  browser,
}) => {
  // The explicit enclosing-scope entry must retain selected roots while allowing
  // a rack plan to inspect sibling equipment, independently of the detail focus.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-plan-context-')),
    server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const site = await resource(m.AssetKind.SITE, 'Selected site'),
      rack = await resource(m.AssetKind.RACK, 'Selected rack'),
      equipment = await resource(m.AssetKind.DEVICE, 'Sibling equipment');
    for (const from of [rack, equipment])
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from, to: site, kind: m.RelationKind.INSTALLED_IN },
        }),
      });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?view=2&asset=${rack.assetId}&incarnation=${rack.incarnation}&scope=${site.assetId}&scopeInc=${site.incarnation}`,
        );
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await search(
          planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
          'Sibling equipment',
        );
        const reading = page.waitForRequest((request) => {
          const bytes = request.postDataBuffer();
          if (!bytes || !request.url().endsWith('/omloom.workspace.v1.Workspace/Call'))
            return false;
          const command = m.Request.fromBinary(bytes.subarray(5)).command;
          return (
            command.oneofKind === 'physical' &&
            command.physical.action.oneofKind === 'read' &&
            command.physical.action.read.enclosure?.assetId === equipment.assetId
          );
        });
        await page
          .getByRole('option', { name: 'Use equipment: Sibling equipment', exact: true })
          .click();
        const working = sentRequest(await reading).working!;
        expect(working.roots).toEqual([site]);
        expect(working.focus).toBeUndefined();
        await expect(
          planner.getByLabel('Use an explicit plan-only allocation', { exact: true }),
        ).toBeVisible();
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('unsaved replacement drafts disable judgments on desktop and phone', async ({ browser }) => {
  // Cached evidence cannot enable an action that requires the last saved draft revision.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-unsaved-judgment-'));
  const server = await host(dir);
  try {
    const { rpc, revision, create: resource } = workspaceClient(server.url);
    const site = await resource(m.AssetKind.SITE, 'Judgment scope'),
      old = await resource(m.AssetKind.DEVICE, 'Previous device'),
      incoming = await resource(m.AssetKind.DEVICE, 'New device');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: old, to: site, kind: m.RelationKind.INSTALLED_IN },
      }),
    });
    const binding = (
      await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) })
    ).detail.relations.find((r) => r.kind === m.RelationKind.INSTALLED_IN)!;
    await rpc({
      oneofKind: 'physical',
      physical: m.Physical.create({
        action: {
          oneofKind: 'save',
          save: {
            plan: m.PhysicalPlan.create({
              name: 'Saved review draft',
              steps: [
                {
                  action: {
                    oneofKind: 'replacement',
                    replacement: {
                      position: site,
                      previous: old,
                      replacement: incoming,
                      previousBinding: binding.relationId,
                      previousRevision: binding.revision,
                      endpoints: [],
                    },
                  },
                },
              ],
            }),
          },
        },
      }),
    });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${site.assetId}&incarnation=${site.incarnation}`);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByRole('button', { name: 'Saved review draft · draft', exact: true })
          .click();
        const review = planner.locator('.replacement-review');
        await review.getByText('Replacement evidence and event decision', { exact: true }).click();
        await review
          .getByRole('button', { name: 'Explain current replacement hypothesis', exact: true })
          .click();
        if (width < 600)
          await review
            .getByRole('button', { name: 'Continue to event decision', exact: true })
            .click();
        await expect(
          review.getByRole('button', { name: 'Confirm replacement event', exact: true }),
        ).toBeEnabled();
        const before = await revision();
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill('Unsaved review draft');
        for (const name of ['Confirm replacement event', 'Not a replacement', 'Not sure / later'])
          await expect(review.getByRole('button', { name, exact: true })).toBeDisabled();
        expect(await revision()).toBe(before);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('location and site chassis replacements work on desktop and phone', async ({ browser }) => {
  // Whole devices installed outside racks use their real enclosing scope, not a component-only picker.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-enclosing-replacement-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    for (const width of [1440, 390])
      for (const kind of [m.AssetKind.LOCATION, m.AssetKind.SITE]) {
        const suffix = `${m.AssetKind[kind]} ${width}`;
        const enclosure = await resource(kind, `Enclosing ${suffix}`);
        const old = await resource(m.AssetKind.DEVICE, `Previous chassis ${suffix}`);
        const incoming = await resource(m.AssetKind.DEVICE, `Incoming chassis ${suffix}`);
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({
            relation: { from: old, to: enclosure, kind: m.RelationKind.INSTALLED_IN },
          }),
        });
        const page = await browser.newPage({
          viewport: { width, height: 900 },
          isMobile: width < 600,
          hasTouch: width < 600,
        });
        try {
          await page.goto(
            `${server.url}/#/?asset=${enclosure.assetId}&incarnation=${enclosure.incarnation}`,
          );
          const summary = page.getByText('Plan installation from enclosing scope', { exact: true });
          await expect(summary).toBeVisible();
          await summary.click();
          const planner = page.locator('.physical-planner');
          await choose(
            planner.getByRole('combobox', {
              name: 'Known predecessor or moving part',
              exact: true,
            }),
            `Previous chassis ${suffix}`,
          );
          await search(
            planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
            `Incoming chassis ${suffix}`,
          );
          await page
            .getByRole('option', { name: new RegExp(`^Use equipment: Incoming chassis ${suffix}`) })
            .click();
          await planner
            .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
            .click();
          await planner
            .getByLabel('Installation plan name', { exact: true })
            .fill(`Replace chassis ${suffix}`);
          await planner
            .getByRole('button', { name: 'Save installation plan', exact: true })
            .click();
          await expect(planner.getByRole('status')).toContainText('Plan saved.');
          await planner
            .getByLabel('Record physical work already performed outside Omloom', { exact: true })
            .check();
          await planner.getByLabel('Physical transition performed', { exact: true }).check();
          await planner
            .getByLabel('Installation discrepancies', { exact: true })
            .fill('Observed chassis replacement; dimensional compatibility remains unqualified.');
          await planner
            .getByRole('button', { name: 'Record selected installation', exact: true })
            .click();
          await expect(planner.getByRole('status')).toContainText(
            'Reported installation recorded.',
          );
          const current = (
            await rpc({ oneofKind: 'read', read: m.Read.create({ target: incoming }) })
          ).detail;
          expect(
            current.relations.filter(
              (r) => r.kind === m.RelationKind.INSTALLED_IN && r.to.assetId === enclosure.assetId,
            ),
          ).toHaveLength(1);
          const previous = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) }))
            .detail;
          expect(
            previous.relations.filter((r) => r.kind === m.RelationKind.INSTALLED_IN),
          ).toHaveLength(0);
          expect(incoming.assetId).not.toBe(old.assetId);
        } finally {
          await page.close();
        }
      }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('site facts qualify ordinary replacement on desktop and phone', async ({ browser }) => {
  // Site geometry and mounting can be recorded in the UI before reserving a replacement.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-site-facts-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const site = await resource(m.AssetKind.SITE, `Site ${width}`);
      const old = await resource(m.AssetKind.DEVICE, `Old site chassis ${width}`);
      const incoming = await resource(m.AssetKind.DEVICE, `New site chassis ${width}`);
      const existing = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: incoming }) }))
        .detail.item;
      const changes = sizeFields('Measured incoming chassis', {
        width: 500000n,
        height: 1000000n,
        depth: 500000n,
      });
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target: incoming,
          expected: existing.revision,
          kind: m.AssetKind.DEVICE,
          changes,
        }),
      });
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'define',
            define: {
              definition: m.PhysicalDefinition.create({
                target: incoming,
                basis: 'Reviewed chassis mounting and body-only service space',
                mounting: 'floor-standing',
                clearance: {},
              }),
            },
          },
        }),
      });
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: old, to: site, kind: m.RelationKind.INSTALLED_IN },
        }),
      });
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${site.assetId}&incarnation=${site.incarnation}`);
        const facts = page.locator('.physical-facts');
        await expect(facts).toBeVisible();
        await facts
          .getByText('Usable enclosure space and physical constraints', { exact: true })
          .click();
        await facts
          .getByLabel('Measurement or specification source', { exact: true })
          .fill('Measured site installation envelope');
        await facts.getByLabel('Usable enclosure dimensions are known', { exact: true }).check();
        for (const [label, value] of [
          ['Width (mm)', '1000'],
          ['Height (mm)', '2000'],
          ['Depth (mm)', '1000'],
        ])
          await facts.getByLabel(label, { exact: true }).fill(value);
        await facts.getByText('Capacity and mounting facts', { exact: true }).click();
        await facts.getByLabel('Mounting specification', { exact: true }).fill('floor-standing');
        await facts.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(page.locator('.notice .q-banner__content')).toHaveText(
          'Physical facts saved.',
        );
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await choose(
          planner.getByRole('combobox', { name: 'Known predecessor or moving part', exact: true }),
          `Old site chassis ${width}`,
        );
        await search(
          planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
          `New site chassis ${width}`,
        );
        await page
          .getByRole('option', { name: new RegExp(`^Use equipment: New site chassis ${width}`) })
          .click();
        await planner
          .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
          .click();
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Qualified site replacement ${width}`);
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toContainText('Plan saved.');
        const deadline = await page.evaluate(() => {
          const date = new Date(Date.now() + 3600000);
          date.setMinutes(date.getMinutes() - date.getTimezoneOffset());
          return date.toISOString().slice(0, 16);
        });
        await planner.getByLabel('Reserve until', { exact: true }).fill(deadline);
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Capacity reserved. Installation is not confirmed.',
        );
        await expect(
          planner.getByLabel('Record physical work already performed outside Omloom', {
            exact: true,
          }),
        ).not.toBeChecked();
        await planner.getByLabel('Physical transition performed', { exact: true }).check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.getByRole('status')).toContainText('Reported installation recorded.');
        const current = (
          await rpc({ oneofKind: 'read', read: m.Read.create({ target: incoming }) })
        ).detail;
        expect(
          current.relations.filter(
            (r) => r.kind === m.RelationKind.INSTALLED_IN && r.to.assetId === site.assetId,
          ),
        ).toHaveLength(1);
        const previous = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) }))
          .detail;
        expect(
          previous.relations.filter((r) => r.kind === m.RelationKind.INSTALLED_IN),
        ).toHaveLength(0);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('replacement judgments invalidate quality pagination on desktop and phone', async ({
  browser,
}) => {
  // A new early-sorting bucket must not leave a continuation into the old quality page.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-review-cursor-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const rack = await resource(m.AssetKind.RACK, 'Quality scope');
    const old = await resource(m.AssetKind.DEVICE, 'Quality predecessor');
    const incoming = await resource(m.AssetKind.DEVICE, 'Quality incoming');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: old, to: rack, kind: m.RelationKind.INSTALLED_IN },
      }),
    });
    const binding = (
      await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) })
    ).detail.relations.find((r) => r.kind === m.RelationKind.INSTALLED_IN)!;
    expect(binding).toBeDefined();
    async function draft(name: string, replacement: PartialMessage<PhysicalReplacement>) {
      return (
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'save',
              save: {
                plan: m.PhysicalPlan.create({
                  name,
                  steps: [
                    {
                      action: {
                        oneofKind: 'replacement',
                        replacement: m.PhysicalReplacement.create(replacement),
                      },
                    },
                  ],
                }),
              },
            },
          }),
        })
      ).physical.plan;
    }
    const review = async (judgment: PartialMessage<PhysicalReplacementReview>) =>
      (
        await rpc({
          oneofKind: 'physical',
          physical: {
            action: {
              oneofKind: 'reviewReplacement',
              reviewReplacement: m.PhysicalReplacementReview.create(judgment),
            },
          },
        })
      ).physical;
    for (const width of [1440, 390])
      await draft(`Quality cursor ${width}`, { position: rack, replacement: incoming });
    const reasons = [
      m.PhysicalReplacementReason.UNSPECIFIED,
      m.PhysicalReplacementReason.MOVED,
      m.PhysicalReplacementReason.ADDITIONAL,
      m.PhysicalReplacementReason.RESEATED,
      m.PhysicalReplacementReason.SOURCE_ERROR,
      m.PhysicalReplacementReason.WRONG_PREDECESSOR,
    ];
    const decisions = [
      m.PhysicalReplacementDecision.CONFIRMED,
      m.PhysicalReplacementDecision.REJECTED,
      m.PhysicalReplacementDecision.DEFERRED,
    ];
    let external = m.PhysicalPlanKey.create();
    for (let i = 0; i < 26; i++) {
      const plan = await draft(`Retained quality ${i}`, {
        position: rack,
        previous: old,
        replacement: i < 18 ? incoming : old,
        previousBinding: binding.relationId,
        previousRevision: binding.revision,
      });
      const key = { id: plan.id, revision: plan.revision };
      const hypothesis = (await review({ plan: key, step: 0 })).replacementHypothesis;
      const judged = await review({
        plan: key,
        step: 0,
        decision: decisions[i % 3],
        reason: reasons[Math.floor((i % 18) / 3)],
        basis: hypothesis.basis,
      });
      if (i === 0) external = { id: judged.plan.id, revision: judged.plan.revision };
    }
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
        await toggleSection(page, 'Plan installation from enclosing scope');
        const planner = page.locator('.physical-planner');
        await planner
          .getByRole('button', { name: `Quality cursor ${width} · draft`, exact: true })
          .click();
        // The arriving plan moves what is below it, also from under a click that has begun.
        await expect(
          planner.getByRole('heading', { name: `Quality cursor ${width} draft`, exact: true }),
        ).toBeVisible();
        await planner.getByText('Local replacement review quality', { exact: true }).click();
        await planner
          .getByRole('button', { name: 'Load current review counts', exact: true })
          .click();
        const next = planner.getByRole('button', {
          name: 'Next review count buckets',
          exact: true,
        });
        await expect(next).toBeVisible();
        const panel = planner.locator('.replacement-review');
        await panel.getByText('Replacement evidence and event decision', { exact: true }).click();
        await panel
          .getByRole('button', { name: 'Explain current replacement hypothesis', exact: true })
          .click();
        await expect(
          panel.getByRole('heading', { name: 'Limited evidence', exact: true }),
        ).toBeVisible();
        if (width < 600)
          await panel
            .getByRole('button', { name: 'Continue to event decision', exact: true })
            .click();
        await panel.getByRole('button', { name: 'Confirm replacement event', exact: true }).click();
        await expect(panel).toContainText('Current attributed judgment: confirmed');
        await expect(next).toHaveCount(0);
        await planner
          .getByRole('button', { name: 'Load current review counts', exact: true })
          .click();
        await expect(planner.getByText(/evidence class 1 · confirmed/)).toBeVisible();
        await expect(next).toBeVisible();
        // Another writer advances the inventory while this panel still holds its old count page.
        const explanation = (await review({ plan: external, step: 0 })).replacementHypothesis;
        const { plan: advanced } = await review({
          plan: external,
          step: 0,
          decision:
            width === 1440
              ? m.PhysicalReplacementDecision.REJECTED
              : m.PhysicalReplacementDecision.CONFIRMED,
          basis: explanation.basis,
        });
        external = { id: advanced.id, revision: advanced.revision };
        await planner
          .getByRole('button', { name: 'First installed-part page', exact: true })
          .click();
        await expect(next).toHaveCount(0);
        await expect(planner.getByText(/evidence class 1 · confirmed/)).toHaveCount(0);
        await planner
          .getByRole('button', { name: 'Load current review counts', exact: true })
          .click();
        await expect(next).toBeVisible();
        // Roots can change without changing the target or inventory revision. Keep the draft,
        // but never carry aggregate values or their cursor into the new disclosure scope.
        const draftName = planner.getByLabel('Installation plan name', { exact: true });
        await draftName.fill(`Unsaved scoped plan ${width}`);
        await page.evaluate((hash) => {
          location.hash = hash;
        }, `/?asset=${rack.assetId}&incarnation=${rack.incarnation}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`);
        await expect(next).toHaveCount(0);
        await expect(planner.getByText(/evidence class/)).toHaveCount(0);
        await expect(draftName).toHaveValue(`Unsaved scoped plan ${width}`);
        const globalScopeLoaded = page.waitForResponse((response) => {
          if (!response.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return false;
          const bytes = response.request().postDataBuffer();
          if (!bytes) return false;
          const request = m.Request.fromBinary(bytes.subarray(5));
          return request.command?.oneofKind === 'prepare' && request.working?.roots.length === 0;
        });
        await page.evaluate((hash) => {
          location.hash = hash;
        }, `/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
        await globalScopeLoaded;
        await expect(planner).not.toHaveAttribute('inert', '');
        await planner
          .getByRole('button', { name: 'Load current review counts', exact: true })
          .click();
        await expect(next).toBeVisible();
        // Deliver an actual old-scope response after switching, without replacing its contents.
        let held = false;
        const { promise: resumed, resolve: release } = Promise.withResolvers<void>();
        await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
          const bytes = route.request().postDataBuffer();
          const command = bytes ? m.Request.fromBinary(bytes.subarray(5)).command : undefined;
          if (
            !held &&
            command?.oneofKind === 'physical' &&
            command.physical.action.oneofKind === 'replacementQuality'
          ) {
            held = true;
            const response = await route.fetch();
            await resumed;
            await route.fulfill({ response });
          } else await route.continue();
        });
        try {
          await planner
            .getByRole('button', { name: 'Load current review counts', exact: true })
            .click();
          await expect.poll(() => held).toBe(true);
          await page.evaluate((hash) => {
            location.hash = hash;
          }, `/?asset=${rack.assetId}&incarnation=${rack.incarnation}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`);
          await expect(next).toHaveCount(0);
        } finally {
          release();
        }
        await expect(
          planner.getByRole('button', { name: 'Load current review counts', exact: true }),
        ).toBeEnabled();
        await expect(next).toHaveCount(0);
        await expect(planner.getByText(/evidence class/)).toHaveCount(0);
        await page.unrouteAll({ behavior: 'wait' });
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('physical report mode resets for new and loaded plans on desktop and phone', async ({
  browser,
}) => {
  // Explicit actual-work declarations and unsent notes belong to one plan, including when reloading its ID.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-report-mode-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const rack = await resource(m.AssetKind.RACK, 'Report enclosure');
    const old = await resource(m.AssetKind.DEVICE, 'Report predecessor');
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: old, to: rack, kind: m.RelationKind.INSTALLED_IN },
      }),
    });
    const binding = (
      await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) })
    ).detail.relations.find((r) => r.kind === m.RelationKind.INSTALLED_IN)!;
    expect(binding).toBeDefined();
    for (const width of [1440, 390])
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'save',
            save: {
              plan: m.PhysicalPlan.create({
                name: `Report mode ${width}`,
                steps: [
                  {
                    action: {
                      oneofKind: 'replacement',
                      replacement: {
                        position: rack,
                        previous: old,
                        previousBinding: binding.relationId,
                        previousRevision: binding.revision,
                        endpoints: [],
                      },
                    },
                  },
                ],
              }),
            },
          },
        }),
      });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        const load = planner.getByRole('button', {
          name: `Report mode ${width} · draft`,
          exact: true,
        });
        await load.click();
        const actual = planner.getByLabel('Record physical work already performed outside Omloom', {
          exact: true,
        });
        await actual.check();
        await planner
          .getByLabel('Installation discrepancies', { exact: true })
          .fill('An unsent note for the loaded plan');
        await load.click();
        await expect(actual).not.toBeChecked();
        await actual.check();
        await expect(planner.getByLabel('Installation discrepancies', { exact: true })).toHaveValue(
          '',
        );
        await planner
          .getByLabel('Installation discrepancies', { exact: true })
          .fill('An unsent note before starting another plan');
        await planner.getByLabel('Confirmed not performed', { exact: true }).check();
        await planner.getByRole('button', { name: 'New installation plan', exact: true }).click();
        await planner
          .getByRole('button', { name: 'Replace, remove or move a part', exact: true })
          .click();
        await choose(
          planner.getByRole('combobox', { name: 'Known predecessor or moving part', exact: true }),
          'Report predecessor',
        );
        await planner
          .getByLabel('Remove the known part without installing another', { exact: true })
          .check();
        await planner
          .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
          .click();
        await expect(actual).not.toBeChecked();
        await actual.check();
        await expect(planner.getByLabel('Installation discrepancies', { exact: true })).toHaveValue(
          '',
        );
        await expect(
          planner.getByLabel('Confirmed not performed', { exact: true }),
        ).not.toBeChecked();
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('replacement endpoint review follows shifted plan steps', async ({ browser }) => {
  // Removing a preceding step must reset decisions and reload the open previous-port page.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-shifted-replacement-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const racks: AssetRef[] = [],
      steps: PhysicalStep[] = [];
    for (let i = 0; i < 2; i++) {
      const rack = await resource(m.AssetKind.RACK, `Review enclosure ${i}`);
      racks.push(rack);
      const old = await resource(m.AssetKind.DEVICE, `Review previous ${i}`);
      const incoming =
        i === 0 ? old : await resource(m.AssetKind.DEVICE, 'Review distinct incoming');
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: old, to: rack, kind: m.RelationKind.INSTALLED_IN },
        }),
      });
      const detail = await rpc({ oneofKind: 'read', read: m.Read.create({ target: old }) });
      const binding = detail.detail.relations.find((r) => r.kind === m.RelationKind.INSTALLED_IN)!;
      expect(binding).toBeDefined();
      const endpoints: PhysicalEndpointMapping[] = [];
      for (let j = 0; j < (i === 0 ? 26 : 1); j++) {
        const port = await resource(m.AssetKind.PORT, `Previous ${i} socket ${j}`);
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({
            relation: { from: old, to: port, kind: m.RelationKind.HAS_PORT },
          }),
        });
        endpoints.push(
          m.PhysicalEndpointMapping.create({
            previous: port,
            decision: m.PhysicalMappingDecision.UNRESOLVED,
          }),
        );
      }
      steps.push(
        m.PhysicalStep.create({
          action: {
            oneofKind: 'replacement',
            replacement: {
              position: rack,
              previous: old,
              replacement: incoming,
              previousBinding: binding.relationId,
              previousRevision: binding.revision,
              endpoints,
            },
          },
        }),
      );
    }
    const saved = await rpc({
      oneofKind: 'physical',
      physical: m.Physical.create({
        action: {
          oneofKind: 'save',
          save: { plan: m.PhysicalPlan.create({ name: 'Two replacement reviews', steps }) },
        },
      }),
    });
    expect(saved.oneofKind).toBe('physical');
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?asset=${racks[0].assetId}&incarnation=${racks[0].incarnation}`,
        );
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByRole('button', { name: 'Two replacement reviews · draft', exact: true })
          .click();
        const reviews = planner.locator('.replacement-review');
        await reviews
          .nth(0)
          .getByText('Replacement evidence and event decision', { exact: true })
          .click();
        if (width < 600)
          await reviews
            .nth(0)
            .getByRole('button', { name: 'Review event judgment', exact: true })
            .click();
        await reviews
          .nth(0)
          .getByRole('button', { name: 'Explain current replacement hypothesis', exact: true })
          .click();
        await expect(
          reviews
            .nth(0)
            .getByRole('heading', { name: 'Established same-part identity', exact: true }),
        ).toBeVisible();
        // Reusing a reviewed step widget for an unreviewed successor must restore its evidence screen.
        if (width < 600)
          await reviews
            .nth(0)
            .getByRole('button', { name: 'Continue to event decision', exact: true })
            .click();
        await reviews
          .nth(0)
          .getByRole('button', { name: 'Confirm replacement event', exact: true })
          .click();
        await expect(reviews.nth(0)).toHaveAttribute('data-screen', 'result');
        // A newer inventory revision also clears cached evidence while the prior judgment remains.
        if (width < 600)
          await reviews
            .nth(0)
            .getByRole('button', { name: 'Review event judgment', exact: true })
            .click();
        const currentScope = (
          await rpc({ oneofKind: 'read', read: m.Read.create({ target: racks[0] }) })
        ).detail.item;
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            target: racks[0],
            expected: currentScope.revision,
            kind: m.AssetKind.RACK,
            changes: [
              {
                name: 'description',
                value: { oneofKind: 'text', text: `Inventory refreshed for ${width}` },
              },
            ],
          }),
        });
        await reviews
          .nth(1)
          .getByText('Replacement evidence and event decision', { exact: true })
          .click();
        await reviews
          .nth(1)
          .getByRole('button', { name: 'Explain current replacement hypothesis', exact: true })
          .click();
        await expect(
          reviews.nth(1).getByRole('heading', { name: 'Contextual evidence', exact: true }),
        ).toBeVisible();
        await expect(reviews.nth(0)).toHaveAttribute('data-screen', 'result');
        const mapping = planner.locator('.endpoint-mappings').first();
        await mapping.getByText('Review endpoint correspondence (26)', { exact: true }).click();
        await expect(
          mapping.getByRole('region', { name: 'Previous endpoint coverage', exact: true }),
        ).toContainText('Previous 0 socket');
        await mapping.getByRole('button', { name: 'Next endpoint decisions', exact: true }).click();
        await expect(
          mapping.getByRole('button', { name: 'Remove endpoint decision 26', exact: true }),
        ).toBeVisible();
        await planner
          .getByRole('checkbox', {
            name: 'Record physical work already performed outside Omloom',
            exact: true,
          })
          .check();
        await planner
          .getByRole('checkbox', { name: 'Physical transition performed', exact: true })
          .first()
          .check();
        await planner
          .getByRole('button', { name: 'Remove proposed step', exact: true })
          .first()
          .click();
        await expect(reviews).toHaveAttribute('data-screen', 'evidence');
        await expect(reviews.locator('h4')).toHaveCount(0);
        await expect(
          planner.getByRole('checkbox', { name: 'Physical transition performed', exact: true }),
        ).not.toBeChecked();
        await expect(
          reviews.getByRole('button', {
            name: 'Explain current replacement hypothesis',
            exact: true,
          }),
        ).toBeDisabled();
        await expect(
          planner.getByRole('button', { name: 'Check and reserve capacity', exact: true }),
        ).toBeDisabled();
        await expect(
          mapping.getByRole('region', { name: 'Previous endpoint coverage', exact: true }),
        ).toContainText('Previous 1 socket 0');
        await expect(
          mapping.getByRole('button', { name: 'Remove endpoint decision 1', exact: true }),
        ).toBeVisible();
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('installed parts are paged in desktop and phone physical planners', async ({ browser }) => {
  // Large inventories expose bounded pages, including parts without drawable coordinates.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-occupant-pages-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const rack = await resource(m.AssetKind.RACK, 'Paged enclosure');
    for (let i = 0; i < 26; i++) {
      const part = await resource(m.AssetKind.DEVICE, `Paged installed part ${i}`);
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: part, to: rack, kind: m.RelationKind.INSTALLED_IN },
        }),
      });
    }
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
        await toggleSection(page, 'Plan installation from enclosing scope');
        const planner = page.locator('.physical-planner');
        await toggleSection(page, 'Reported placement coordinates');
        const table = planner.getByRole('region', {
          name: 'Reported coordinate table',
          exact: true,
        });
        await expect(table.locator('tbody tr')).toHaveCount(25);
        await planner
          .getByRole('button', { name: 'Next installed-part page', exact: true })
          .click();
        await expect(table.locator('tbody tr')).toHaveCount(1);
        await expect(
          planner.getByRole('button', { name: 'Next installed-part page', exact: true }),
        ).toHaveCount(0);
        await planner
          .getByRole('button', { name: 'First installed-part page', exact: true })
          .click();
        await expect(table.locator('tbody tr')).toHaveCount(25);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('binding postcondition picker reaches permitted relations beyond the first page', async ({
  page,
}) => {
  // A binding outside the first authorized page must remain selectable, without loading the estate.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-binding-picker-'));
  const server = await host(dir);
  try {
    const { rpc, create: resource } = workspaceClient(server.url);
    const rack = await resource(m.AssetKind.RACK, 'Binding picker rack');
    const device = await resource(m.AssetKind.DEVICE, 'Binding picker subject');
    for (let i = 0; i < 26; i++) {
      const port = await resource(m.AssetKind.PORT, `Binding picker port ${i}`);
      const result = await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: device, to: port, kind: m.RelationKind.HAS_PORT },
        }),
      });
      expect(result.oneofKind).toBe('mutation');
    }
    const first = await rpc({ oneofKind: 'read', read: m.Read.create({ target: device }) });
    const second = await rpc({
      oneofKind: 'read',
      read: m.Read.create({ target: device, relationsCursor: first.detail.relationsNext }),
    });
    expect(second.detail.relations).toHaveLength(1);
    const side = extent(1000n);
    await rpc({
      oneofKind: 'physical',
      physical: m.Physical.create({
        action: {
          oneofKind: 'save',
          save: {
            plan: m.PhysicalPlan.create({
              name: 'Paged binding review',
              steps: [
                {
                  action: {
                    oneofKind: 'placement',
                    placement: {
                      item: device,
                      enclosure: rack,
                      volume: { x: side, y: side, z: side },
                    },
                  },
                },
              ],
            }),
          },
        },
      }),
    });
    await page.goto(`${server.url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
    await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
    const planner = page.locator('.physical-planner');
    await planner
      .getByRole('button', { name: 'Paged binding review · draft', exact: true })
      .click();
    await planner.getByText('Check an exact physical or logical binding', { exact: true }).click();
    await planner
      .getByRole('button', { name: 'Load permitted current bindings', exact: true })
      .click();
    const choice = planner.getByRole('combobox', { name: 'Required current binding', exact: true });
    await expect((await openOptions(choice)).getByRole('option')).toHaveCount(25);
    await page.keyboard.press('Escape');
    await expect(
      planner.getByRole('button', { name: 'Next binding page', exact: true }),
    ).toBeVisible();
    await planner.getByRole('button', { name: 'Next binding page', exact: true }).click();
    // The second page holds the one relation that the server put past the first 25.
    const rest = (await openOptions(choice)).getByRole('option');
    await expect(rest).toHaveCount(1);
    await rest.click();
    await expect(
      planner.getByRole('button', { name: 'Next binding page', exact: true }),
    ).toHaveCount(0);
    await planner
      .getByRole('button', { name: 'Use binding as postcondition', exact: true })
      .click();
    await expect(
      planner.getByRole('list', { name: 'Configured postcondition', exact: true }),
    ).toContainText('Required exact binding revision');
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('material quantities stay plan-local and partial receiving survives reload on desktop and phone', async ({
  browser,
}) => {
  // Real UI/API keeps unreceived demand out of inventory and current physical occupancy.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-material-receiving-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const actual = await create(page, `Received material ${width}`);
        const enclosure = await create(page, `Receiving enclosure ${width}`, 'RACK');
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByText('Required materials and receiving (0 lines)', { exact: true })
          .click();
        await planner
          .getByRole('button', { name: 'Add material requirement', exact: true })
          .click();
        const form = planner.getByRole('form', {
          name: 'Material requirement editor',
          exact: true,
        });
        await form
          .getByLabel('Material requirement name', { exact: true })
          .fill(`Future hardware ${width}`);
        await form.getByLabel('Required quantity', { exact: true }).fill('3');
        await form.getByRole('button', { name: 'Apply material requirement', exact: true }).click();
        // Incomplete material measurements still permit an explicitly unqualified space draft.
        await planner
          .getByRole('button', { name: 'Place a unit from requirement 1', exact: true })
          .click();
        await planner.getByLabel('Unit to place', { exact: true }).fill('1');
        await planner
          .getByRole('button', { name: 'Select requested unit for placement', exact: true })
          .click();
        await expect(
          planner.getByRole('checkbox', {
            name: 'Use an explicit plan-only allocation',
            exact: true,
          }),
        ).toBeVisible();
        await planner
          .getByRole('checkbox', { name: 'Use an explicit plan-only allocation', exact: true })
          .check();
        for (const axis of ['X', 'Y', 'Z']) {
          await planner.getByLabel(`${axis} allocation start (mm)`, { exact: true }).fill('0');
          await planner.getByLabel(`${axis} allocation length (mm)`, { exact: true }).fill('100');
        }
        await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        await expect(
          planner.getByRole('button', { name: 'Save installation plan', exact: true }),
        ).toBeVisible();
        await expect(planner).toContainText('0 allocated of 3 requested');
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Receiving plan ${width}`);
        // A global refresh must update the open physical view without erasing this unsaved draft.
        const updatedVolume = { x: extent(800000n), y: extent(3000000n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: enclosure,
                  basis: 'Updated enclosure survey',
                  volume: updatedVolume,
                  occupancyCoverage: updatedVolume,
                }),
              },
            },
          }),
        });
        if (width < 600) {
          await page
            .getByText('Usable enclosure space and physical constraints', { exact: true })
            .click();
          await page
            .locator('.physical-facts')
            .getByLabel('Measurement or specification source', { exact: true })
            .fill('Survey reviewed on phone');
          await page
            .locator('.physical-facts')
            .getByRole('button', { name: 'Save physical facts', exact: true })
            .click();
        } else await page.getByRole('button', { name: 'Refresh', exact: true }).click();
        await expect(
          planner.getByRole('group', { name: 'Rack physical placement', exact: true }),
        ).toHaveAttribute('viewBox', '0 0 800 3000');
        await expect(planner.getByLabel('Installation plan name', { exact: true })).toHaveValue(
          `Receiving plan ${width}`,
        );
        await expect(planner.locator('rect.proposed')).toHaveCount(1);
        await planner
          .getByRole('button', { name: 'Receive or reuse a unit for requirement 1', exact: true })
          .click();
        const receiving = planner.getByRole('form', { name: 'Material receiving', exact: true });
        await receiving.getByLabel('Requested unit number', { exact: true }).fill('3');
        await receiving
          .getByRole('combobox', { name: 'Find material', exact: true })
          .fill(`Received material ${width}`);
        await page
          .getByRole('option', { name: `Use material: Received material ${width}`, exact: true })
          .click();
        await receiving
          .getByLabel('Receipt or reuse basis', { exact: true })
          .fill('Physically received and selected for this plan');
        await receiving
          .getByRole('button', { name: 'Record actual material allocation', exact: true })
          .click();
        await expect(planner).toContainText('1 allocated of 3 requested');
        await expect(planner).toContainText(`Unit 3: Received material ${width}`);
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Plan saved. Nothing is reserved or installed.',
        );
        const summaries = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        const saved = summaries.physical.plans.find((p) => p.name === `Receiving plan ${width}`)!;
        expect(saved).toBeDefined();
        const receipt = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'receive',
              receive: {
                plan: { id: saved.id, revision: saved.revision },
                material: 0,
                allocation: {
                  unit: 2,
                  item: actual,
                  basis: 'Receiving note corrected by operator',
                },
              },
            },
          }),
        });
        expect(receipt.physical.plan.materials[0].allocations[0].basis).toBe(
          'Receiving note corrected by operator',
        );
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        await planner
          .getByRole('button', { name: `Receiving plan ${width} · draft`, exact: true })
          .click();
        await planner
          .getByText('Required materials and receiving (1 lines)', { exact: true })
          .click();
        await expect(planner).toContainText('1 allocated of 3 requested');
        await expect(planner).toContainText(`Unit 3: Received material ${width}`);
        await expect(planner).toContainText('Receiving note corrected by operator');
        const resource = await rpc({ oneofKind: 'read', read: m.Read.create({ target: actual }) });
        expect(resource.detail.relations).toEqual([]);
        const inventory = await rpc({
          oneofKind: 'query',
          query: m.Query.create({ search: `Future hardware ${width}`, limit: 25 }),
        });
        expect(inventory.page.items).toEqual([]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('oversized future envelopes cannot retain another unit geometry on desktop and phone', async ({
  browser,
}) => {
  // A failed conversion must show a useful error and clear the prior selectable reservation envelope.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-envelope-range-'));
  const server = await host(dir);
  try {
    const { m, rpc, revision } = workspaceClient(server.url);
    const rack = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.RACK,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Envelope scope' } }],
        }),
      })
    ).mutation.targets[0];
    const specification = (upper: bigint, scale: number) =>
      ['width', 'height', 'depth'].map((name) =>
        m.Field.create({
          name,
          value: {
            oneofKind: 'equipment',
            equipment: {
              basis: 'Explicit envelope fixture',
              assertion: { oneofKind: 'quantity', quantity: { upper, unit: 'mm', scale } },
            },
          },
        }),
      );
    await rpc({
      oneofKind: 'physical',
      physical: {
        action: {
          oneofKind: 'save',
          save: {
            plan: m.PhysicalPlan.create({
              name: 'Bounded future units',
              materials: [
                {
                  name: 'Usable dimensions',
                  kind: m.AssetKind.DEVICE,
                  quantity: 1,
                  specifications: specification(100000n, 3),
                },
                {
                  name: 'Oversized dimensions',
                  kind: m.AssetKind.DEVICE,
                  quantity: 1,
                  specifications: specification(9223372036854776n, 0),
                },
              ],
            }),
          },
        },
      },
    });
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(`${server.url}/#/?asset=${rack.assetId}&incarnation=${rack.incarnation}`);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByRole('button', { name: 'Bounded future units · draft', exact: true })
          .click();
        await planner
          .getByText('Required materials and receiving (2 lines)', { exact: true })
          .click();
        const add = planner.getByRole('button', { name: 'Add planned placement', exact: true });
        const before = await revision();
        for (const number of [1, 2]) {
          await planner
            .getByRole('button', { name: `Place a unit from requirement ${number}`, exact: true })
            .click();
          await planner
            .getByRole('form', { name: 'Place requested material', exact: true })
            .getByLabel('Unit to place', { exact: true })
            .fill('1');
          await planner
            .getByRole('form', { name: 'Place requested material', exact: true })
            .getByRole('button', { name: 'Select requested unit for placement', exact: true })
            .click();
          if (number === 1) await expect(add).toBeEnabled();
        }
        await expect(planner.getByRole('alert')).toContainText('signed 64-bit micrometre range');
        await expect(add).toBeDisabled();
        await planner
          .getByRole('button', { name: 'Place a unit from requirement 1', exact: true })
          .click();
        await planner
          .getByRole('form', { name: 'Place requested material', exact: true })
          .getByLabel('Unit to place', { exact: true })
          .fill('1');
        await planner
          .getByRole('form', { name: 'Place requested material', exact: true })
          .getByRole('button', { name: 'Select requested unit for placement', exact: true })
          .click();
        await expect(planner.getByRole('alert')).toHaveCount(0);
        await expect(add).toBeEnabled();
        expect(await revision()).toBe(before);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('future material layout reserves space before receiving and installs the selected real unit on desktop and phone', async ({
  browser,
}) => {
  // A requested unit is a plan reference, not a fabricated asset or an installed body.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-future-layout-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
        timezoneId: 'UTC',
      });
      try {
        await page.goto(server.url);
        const target = await create(page, `Actual receiving unit ${width}`);
        const enclosure = await create(page, `Future layout rack ${width}`, 'RACK');
        const existing = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) });
        const changes = sizeFields('Measured fixture model specification', {
          width: 440000n,
          height: 44450n,
          depth: 500000n,
        });
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            target,
            expected: existing.detail.item.revision,
            kind: m.AssetKind.DEVICE,
            changes,
          }),
        });
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target,
                  basis: 'Measured receiving-unit service margins',
                  clearance: {},
                }),
              },
            },
          }),
        });
        const volume = { x: extent(482600n), y: extent(1866900n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: enclosure,
                  basis: 'Measured fixture enclosure and complete recorded occupancy',
                  volume,
                  occupancyCoverage: volume,
                }),
              },
            },
          }),
        });
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByText('Required materials and receiving (0 lines)', { exact: true })
          .click();
        await planner
          .getByRole('button', { name: 'Add material requirement', exact: true })
          .click();
        const edit = planner.getByRole('form', {
          name: 'Material requirement editor',
          exact: true,
        });
        await edit
          .getByLabel('Material requirement name', { exact: true })
          .fill(`Required future server ${width}`);
        await edit.getByLabel('Required quantity', { exact: true }).fill('2');
        await edit.getByText('Reuse an explicit physical specification', { exact: true }).click();
        await search(
          edit.getByRole('combobox', { name: 'Find material', exact: true }),
          `Actual receiving unit ${width}`,
        );
        await page
          .getByRole('option', {
            name: `Use material: Actual receiving unit ${width}`,
            exact: true,
          })
          .click();
        await edit
          .getByRole('button', { name: 'Use selected resource as specification', exact: true })
          .click();
        await expect(
          edit.getByRole('button', { name: 'Apply material requirement', exact: true }),
        ).toBeEnabled();
        await edit.getByRole('button', { name: 'Apply material requirement', exact: true }).click();
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Future installation ${width}`);
        await planner
          .getByRole('button', { name: 'Place a unit from requirement 1', exact: true })
          .click();
        const selection = planner.getByRole('form', {
          name: 'Place requested material',
          exact: true,
        });
        await selection.getByLabel('Unit to place', { exact: true }).fill('2');
        await selection
          .getByRole('button', { name: 'Select requested unit for placement', exact: true })
          .click();
        await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        await expect(planner.locator('rect.proposed')).toHaveCount(1);
        await expect(planner).toContainText(`Required future server ${width} · requested unit 2`);
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Plan saved. Nothing is reserved or installed.',
        );
        await planner
          .getByLabel('Reserve until', { exact: true })
          .fill(new Date(Date.now() + 3600000).toISOString().slice(0, 16));
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await expect(planner.getByRole('status')).toContainText('Capacity reserved');
        const installed = planner.getByRole('checkbox', {
          name: `Actually installed: Required future server ${width} · requested unit 2`,
          exact: true,
        });
        await expect(installed).toBeDisabled();
        await planner
          .getByRole('button', { name: 'Receive or reuse a unit for requirement 1', exact: true })
          .click();
        const receiving = planner.getByRole('form', { name: 'Material receiving', exact: true });
        await receiving.getByLabel('Requested unit number', { exact: true }).fill('2');
        await receiving
          .getByRole('combobox', { name: 'Find material', exact: true })
          .fill(`Actual receiving unit ${width}`);
        await page
          .getByRole('option', {
            name: `Use material: Actual receiving unit ${width}`,
            exact: true,
          })
          .click();
        await receiving
          .getByLabel('Receipt or reuse basis', { exact: true })
          .fill('Actual unit received for the reserved placement');
        await receiving
          .getByRole('button', { name: 'Record actual material allocation', exact: true })
          .click();
        await expect(installed).toBeEnabled();
        await installed.check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.locator('rect.installed')).toHaveCount(1);
        await expect(planner.locator('rect.proposed')).toHaveCount(0);
        const current = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'read', read: { enclosure, occupants: true } },
          }),
        });
        expect(current.physical.occupancy.map((o) => o.placement.item)).toEqual([target]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('recorded power paths use explicit boundaries and expose a visible shared UPS on desktop and phone', async ({
  browser,
}, testInfo) => {
  // Actual current graph changes invalidate separation; incomplete boundaries never certify power.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-power-paths-'));
  const server = await host(dir);
  try {
    const client = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const ups = await create(page, `Shared UPS ${width}`);
        const feeds: { name: string; target: AssetRef }[] = [];
        for (const side of ['A', 'B']) {
          const name = `Power ${side} ${width}`;
          const target = await create(page, name, 'POWER_FEED');
          feeds.push({ name, target });
          const facts = page.locator('.physical-facts');
          await toggleSection(page, 'Power source coverage');
          await facts
            .getByLabel('Measurement or specification source', { exact: true })
            .fill('Reviewed current supply connections');
          await toggleSection(page, 'Recorded power sources');
          await facts
            .getByLabel('All upstream power dependencies of this resource are recorded', {
              exact: true,
            })
            .check();
          await facts.getByRole('button', { name: 'Save physical facts', exact: true }).click();
          await expect(page.locator('.notice .q-banner__content')).toHaveText(
            'Physical facts saved.',
          );
        }
        const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
        await panel.getByText('Compare recorded power paths', { exact: true }).click();
        await expect(
          panel.getByRole('region', { name: 'Input feed 1', exact: true }),
        ).toContainText(feeds[1].name);
        await panel.getByRole('button', { name: 'Change input A', exact: true }).click();
        async function choose(scope: Locator, name: string) {
          await search(scope.getByRole('combobox'), name);
          await page.getByRole('option', { name: `Use power: ${name}`, exact: true }).click();
        }
        for (let i = 0; i < feeds.length; i++)
          await choose(
            panel.getByRole('region', { name: `Input feed ${i + 1}`, exact: true }),
            feeds[i].name,
          );
        const boundary = panel.getByRole('region', {
          name: 'Terminal power boundaries',
          exact: true,
        });
        await panel.getByText('Where the check ends', { exact: true }).click();
        for (const feed of feeds) {
          await choose(boundary, feed.name);
          await boundary
            .getByRole('button', { name: 'Add terminal boundary', exact: true })
            .click();
        }
        await panel
          .getByRole('button', { name: 'Check power path separation', exact: true })
          .click();
        const result = panel.getByRole('region', { name: 'Power path result', exact: true });
        await expect(
          result.getByRole('heading', {
            name: 'Recorded paths are separate up to these boundaries',
            exact: true,
          }),
        ).toBeVisible();
        for (const feed of feeds)
          await client.rpc({
            oneofKind: 'relation',
            relation: m.Relationship.create({
              relation: { from: feed.target, to: ups, kind: m.RelationKind.POWERED_BY },
            }),
          });
        await panel
          .getByRole('button', { name: 'Check power path separation', exact: true })
          .click();
        await expect(result.locator('p').first()).toHaveText(
          /^A terminal boundary is missing or cuts a recorded upstream dependency\. · Inventory revision [1-9]\d*$/,
        );
        for (let i = 0; i < feeds.length; i++)
          await boundary
            .getByRole('button', { name: 'Remove boundary', exact: true })
            .first()
            .click();
        await panel
          .getByRole('button', { name: 'Check power path separation', exact: true })
          .click();
        await expect(
          result.getByRole('heading', {
            name: `Both inputs depend on Shared UPS ${width}`,
            exact: true,
          }),
        ).toBeVisible();
        for (const [index, role] of ['A', 'B'].entries()) {
          const path = result.getByRole('region', { name: `Input ${role} path`, exact: true });
          await expect(path.getByRole('listitem')).toHaveCount(2);
          await expect(path.getByRole('listitem').first()).toContainText(feeds[index].name);
          await expect(path.getByRole('listitem').last()).toContainText(`Shared UPS ${width}`);
        }
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        if (width === 390)
          await page.screenshot({
            path: testInfo.outputPath('power-paths-phone.png'),
            fullPage: true,
          });
        const shared = result
          .getByRole('button', { name: `Shared UPS ${width} Shared dependency`, exact: true })
          .first();
        await shared.focus();
        await page.keyboard.press('Enter');
        await expect(
          page
            .getByRole('region', { name: 'Resource details', exact: true })
            .getByRole('heading', { name: `Shared UPS ${width}`, exact: true }),
        ).toBeVisible();
        await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
        await expect(
          result.getByRole('heading', {
            name: `Both inputs depend on Shared UPS ${width}`,
            exact: true,
          }),
        ).toBeFocused();
        const unknownName = `Incomplete feed ${width}`;
        await client.rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.POWER_FEED,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: unknownName } }],
          }),
        });
        await panel.getByRole('button', { name: 'Change input B', exact: true }).click();
        await choose(panel.getByRole('region', { name: 'Input feed 2', exact: true }), unknownName);
        await panel
          .getByRole('button', { name: 'Check power path separation', exact: true })
          .click();
        await expect(
          result.getByRole('heading', {
            name: 'Power path separation is not established',
            exact: true,
          }),
        ).toBeVisible();
        await expect(
          result.getByText('Further evidence is unknown', { exact: true }),
        ).toBeVisible();
        await result.getByRole('button', { name: 'Correct recorded facts', exact: true }).click();
        await expect(
          page
            .getByRole('region', { name: 'Resource details', exact: true })
            .getByRole('heading', { name: unknownName, exact: true }),
        ).toBeVisible();
        const correction = page.locator('.physical-facts');
        await expect(
          correction.getByRole('button', { name: 'Power source coverage' }),
        ).toBeFocused();
        await correction
          .getByLabel('Measurement or specification source', { exact: true })
          .fill('Checked the input sources');
        await correction.getByText('Recorded power sources', { exact: true }).click();
        await correction
          .getByLabel('All upstream power dependencies of this resource are recorded', {
            exact: true,
          })
          .check();
        // A prior physical save leaves the same notice visible across detail navigation.
        await page.getByRole('button', { name: 'Dismiss notice', exact: true }).click();
        await expect(page.locator('.notice[role="status"]')).toBeHidden();
        await correction.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(page.locator('.notice .q-banner__content')).toHaveText(
          'Physical facts saved.',
        );
        await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
        await expect(result.locator('p').first()).toHaveText(
          /^A terminal boundary is missing or cuts a recorded upstream dependency\. · Inventory revision [1-9]\d*$/,
        );
        await expect(
          result.getByRole('heading', {
            name: 'Power path separation is not established',
            exact: true,
          }),
        ).toBeFocused();
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('rack elevations mirror rear coordinates and order reported bodies by depth', async ({
  browser,
}) => {
  // Opposing half-width bodies share XY without being the same visible front/rear surface.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-elevation-'));
  const server = await host(dir);
  try {
    const { rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const front = await create(page, `Front half ${width}`);
        const rear = await create(page, `Rear half ${width}`);
        const spare = await create(page, `Rear placement spare ${width}`);
        const rack = await create(page, `Depth-aware rack ${width}`, 'RACK');
        for (const target of [front, rear, spare]) {
          const detail = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) });
          const changes = sizeFields('Measured half-width body', {
            width: 250000n,
            height: 44450n,
            depth: 400000n,
          });
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              target,
              kind: detail.detail.item.kind,
              expected: detail.detail.item.revision,
              changes,
            }),
          });
        }
        const volume = { x: extent(500000n), y: extent(2000000n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: rack,
                  basis: 'Measured enclosure and complete current occupancy',
                  volume,
                  occupancyCoverage: volume,
                }),
              },
            },
          }),
        });
        const steps = (
          [
            [front, 0n],
            [rear, 600000n],
          ] as const
        ).map(([item, start]) =>
          m.PhysicalStep.create({
            action: {
              oneofKind: 'placement',
              placement: {
                item,
                enclosure: rack,
                volume: { x: extent(250000n), y: extent(44450n), z: extent(400000n, start) },
              },
            },
          }),
        );
        const saved = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'save',
              save: { plan: m.PhysicalPlan.create({ name: 'Recorded opposing faces', steps }) },
            },
          }),
        });
        const plan = saved.physical.plan;
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'complete',
              complete: m.PhysicalCompletion.create({
                plan: { id: plan.id, revision: plan.revision },
                completedSteps: [0, 1],
                actualState: true,
              }),
            },
          }),
        });
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        const bodies = planner.locator('rect.installed');
        await expect(bodies).toHaveCount(2);
        const frontBody = bodies.filter({ hasText: `Front half ${width}` });
        await expect(frontBody).toHaveAttribute('x', '0');
        await planner.getByRole('button', { name: 'Rear elevation', exact: true }).click();
        await expect(frontBody).toHaveAttribute('x', '250');
        await expect(bodies.last()).toHaveText(`Reported installation: Rear half ${width}`);
        await planner.getByRole('button', { name: 'Front elevation', exact: true }).click();
        await expect(frontBody).toHaveAttribute('x', '0');
        await expect(bodies.last()).toHaveText(`Reported installation: Front half ${width}`);
        await planner.getByText('Reported placement coordinates', { exact: true }).click();
        const coordinates = planner.getByRole('region', {
          name: 'Reported coordinate table',
          exact: true,
        });
        const frontRow = coordinates.getByRole('row').filter({ hasText: `Front half ${width}` });
        await expect(frontRow.getByRole('cell')).toHaveText(['0 + 250', '0 + 44.45', '0 + 400']);
        const rearRow = coordinates.getByRole('row').filter({ hasText: `Rear half ${width}` });
        await expect(rearRow.getByRole('cell')).toHaveText(['0 + 250', '0 + 44.45', '600 + 400']);
        const current = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } },
          }),
        });
        expect(current.physical.occupancy.map((o) => o.placement.volume.x.startUm)).toEqual([
          0n,
          0n,
        ]);
        await search(
          planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
          `Rear placement spare ${width}`,
        );
        await page
          .getByRole('option', {
            name: `Use equipment: Rear placement spare ${width}`,
            exact: true,
          })
          .click();
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill('Rear input placement');
        await planner.getByLabel('Position from usable top (U)', { exact: true }).fill('2');
        await planner.getByRole('button', { name: 'Rear elevation', exact: true }).click();
        const canvas = planner.getByRole('group', { name: 'Rack physical placement', exact: true });
        if (width > 600) {
          await canvas.press('ArrowLeft');
          await canvas.press('Enter');
        } else {
          await choose(
            planner.getByRole('combobox', { name: 'Horizontal position', exact: true }),
            'Right from front',
          );
          await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        }
        await expect(planner.locator('rect.proposed')).toHaveAttribute('x', '0');
        await expect(
          planner.getByRole('combobox', { name: 'Horizontal position', exact: true }),
        ).toHaveValue('Right from front');
        await expect(
          planner.getByText('X allocation: 250 mm + 250 mm', { exact: true }),
        ).toBeVisible();
        if (width > 600) {
          await planner.getByRole('button', { name: 'Remove proposed step', exact: true }).click();
          const location = await canvas.evaluate((el: SVGSVGElement) => {
            const p = new DOMPoint(125, 66.675).matrixTransform(el.getScreenCTM()!);
            const r = el.getBoundingClientRect();
            return { x: p.x - r.x, y: p.y - r.y };
          });
          await planner
            .getByRole('button', {
              name: 'Drag selected equipment onto elevation, or add at chosen coordinates',
              exact: true,
            })
            .dragTo(canvas, { targetPosition: location });
          await expect(planner.locator('rect.proposed')).toHaveAttribute('x', '0');
          await expect(
            planner.getByText('X allocation: 250 mm + 250 mm', { exact: true }),
          ).toBeVisible();
          await expect(
            planner.getByText('Y allocation: 44.45 mm + 44.45 mm', { exact: true }),
          ).toBeVisible();
        }
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('space reuse follows reviewed removal prerequisites on desktop and phone', async ({
  browser,
}) => {
  // A future removal frees space for its dependent placement, not an independent work item.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-space-reuse-'));
  const server = await host(dir);
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
        timezoneId: 'UTC',
      });
      try {
        await page.goto(server.url);
        const old = await create(page, `Current occupant ${width}`);
        const incoming = await create(page, `Space reuse spare ${width}`);
        const rack = await create(page, `Single unit enclosure ${width}`, 'RACK');
        for (const target of [old, incoming]) {
          const detail = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) });
          const changes = sizeFields('Measured enclosing allocation', {
            width: 500000n,
            height: 44450n,
            depth: 1000000n,
          });
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              target,
              kind: m.AssetKind.DEVICE,
              expected: detail.detail.item.revision,
              changes,
            }),
          });
          await rpc({
            oneofKind: 'physical',
            physical: m.Physical.create({
              action: {
                oneofKind: 'define',
                define: {
                  definition: m.PhysicalDefinition.create({
                    target,
                    basis: 'Qualified fixture rack attachment and service margins',
                    mounting: 'Fixture rail interface v1',
                    clearance: {},
                  }),
                },
              },
            }),
          });
        }
        const volume = { x: extent(500000n), y: extent(44450n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: rack,
                  basis: 'Measured current enclosure occupancy and fixture rails',
                  volume,
                  occupancyCoverage: volume,
                  mounting: 'Fixture rail interface v1',
                }),
              },
            },
          }),
        });
        const draft = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'save',
              save: {
                plan: m.PhysicalPlan.create({
                  name: 'Establish actual occupant',
                  steps: [
                    {
                      action: {
                        oneofKind: 'placement',
                        placement: { item: old, enclosure: rack, volume },
                      },
                    },
                  ],
                }),
              },
            },
          }),
        });
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'complete',
              complete: m.PhysicalCompletion.create({
                plan: { id: draft.physical.plan.id, revision: draft.physical.plan.revision },
                completedSteps: [0],
                actualState: true,
              }),
            },
          }),
        });
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Reviewed space reuse ${width}`);
        await planner
          .getByRole('button', { name: 'Replace, remove or move a part', exact: true })
          .click();
        await choose(
          planner.getByRole('combobox', { name: 'Known predecessor or moving part', exact: true }),
          `Current occupant ${width}`,
        );
        await planner
          .getByRole('checkbox', {
            name: 'Remove the known part without installing another',
            exact: true,
          })
          .check();
        await planner
          .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
          .click();
        await planner.getByRole('button', { name: 'Plan rack placement', exact: true }).click();
        await planner
          .getByRole('combobox', { name: 'Find equipment', exact: true })
          .fill(`Space reuse spare ${width}`);
        await page
          .getByRole('option', { name: `Use equipment: Space reuse spare ${width}`, exact: true })
          .click();
        await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        await planner
          .getByRole('button', { name: 'Check physical requirements', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Physical result unknown: conflict. Nothing was saved or reserved.',
        );
        const second = planner.getByRole('region', { name: 'Step 2 controls', exact: true });
        await choose(
          second.getByRole('combobox', { name: 'Preceding step', exact: true }),
          /^1 · /,
        );
        await second.getByRole('button', { name: 'Add prerequisite', exact: true }).click();
        await planner
          .getByRole('button', { name: 'Check physical requirements', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Declared physical constraints satisfied. Nothing was saved or reserved.',
        );
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        const deadline = await page.evaluate(() => {
          const date = new Date(Date.now() + 600000);
          return new Date(date.getTime() - date.getTimezoneOffset() * 60000)
            .toISOString()
            .slice(0, 16);
        });
        await planner.getByLabel('Reserve until', { exact: true }).fill(deadline);
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Capacity reserved. Installation is not confirmed.',
        );
        const next = planner.getByRole('checkbox', {
          name: `Actually installed: Space reuse spare ${width}`,
          exact: true,
        });
        await expect(next).toBeDisabled();
        await planner
          .getByRole('checkbox', { name: 'Physical transition performed', exact: true })
          .check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(next).toBeEnabled();
        await next.check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Reported installation recorded. Live health has not been asserted.',
        );
        const current = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } },
          }),
        });
        expect(current.physical.occupancy.map((o) => o.placement.item)).toEqual([incoming]);
        // Reusing the established spare is one atomic replacement, not a separate move/pose step.
        for (const [owner, name] of [
          [incoming, `Previous socket ${width}`],
          [old, `Incoming socket ${width}`],
        ] as const) {
          const port = await record(m.AssetKind.PORT, name);
          await rpc({
            oneofKind: 'relation',
            relation: m.Relationship.create({
              relation: { from: owner, to: port, kind: m.RelationKind.HAS_PORT },
            }),
          });
        }
        await planner.getByRole('button', { name: 'New installation plan', exact: true }).click();
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Atomic enclosure replacement ${width}`);
        await planner
          .getByRole('button', { name: 'Replace, remove or move a part', exact: true })
          .click();
        await planner
          .getByRole('checkbox', {
            name: 'Remove the known part without installing another',
            exact: true,
          })
          .uncheck();
        await choose(
          planner.getByRole('combobox', { name: 'Known predecessor or moving part', exact: true }),
          `Space reuse spare ${width}`,
        );
        await planner
          .getByRole('combobox', { name: 'Find equipment', exact: true })
          .fill(`Current occupant ${width}`);
        await page
          .getByRole('option', { name: `Use equipment: Current occupant ${width}`, exact: true })
          .click();
        await planner
          .getByRole('button', { name: 'Use previous allocation as a proposal', exact: true })
          .click();
        await planner
          .getByRole('button', { name: 'Add reviewed physical transition', exact: true })
          .click();
        await expect(
          planner.getByRole('region', { name: 'Step 1 controls', exact: true }),
        ).toBeVisible();
        await expect(
          planner.getByRole('region', { name: 'Step 2 controls', exact: true }),
        ).toHaveCount(0);
        await expect(planner.locator('rect.proposed')).toHaveCount(1);
        await planner.getByText('Review endpoint correspondence (0)', { exact: true }).click();
        const previousPort = planner.getByRole('region', {
          name: 'Previous component port',
          exact: true,
        });
        const incomingPort = planner.getByRole('region', {
          name: 'Incoming component port',
          exact: true,
        });
        await search(
          previousPort.getByRole('combobox', { name: 'Find port', exact: true }),
          `Previous socket ${width}`,
        );
        await page
          .getByRole('option', { name: `Use port: Previous socket ${width}`, exact: true })
          .click();
        await search(
          incomingPort.getByRole('combobox', { name: 'Find port', exact: true }),
          `Incoming socket ${width}`,
        );
        await page
          .getByRole('option', { name: `Use port: Incoming socket ${width}`, exact: true })
          .click();
        await planner.getByLabel('Previous channel, if selected', { exact: true }).fill('0');
        await choose(
          planner.getByRole('combobox', { name: 'Endpoint decision', exact: true }),
          'Accept this correspondence',
        );
        await planner
          .getByRole('button', { name: 'Apply endpoint decision to draft', exact: true })
          .click();
        await expect(
          planner.getByText(
            'Use an explicit channel from 1 to 4096 or leave the entire port selected.',
            { exact: true },
          ),
        ).toBeVisible();
        await expect(planner.locator('.endpoint-mappings')).toContainText(
          'Review endpoint correspondence (0)',
        );
        await planner.getByLabel('Previous channel, if selected', { exact: true }).fill('');
        await planner
          .getByRole('button', { name: 'Apply endpoint decision to draft', exact: true })
          .click();
        await expect(planner.locator('.endpoint-mappings')).toContainText(
          `Incoming socket ${width} · accepted`,
        );
        const checkpoint = planner.getByRole('region', { name: 'Step 1 controls', exact: true });
        await checkpoint
          .getByText('Check an exact physical or logical binding', { exact: true })
          .click();
        await checkpoint
          .getByRole('button', { name: 'Load permitted current bindings', exact: true })
          .click();
        const bindingChoice = checkpoint.getByRole('combobox', {
          name: 'Required current binding',
          exact: true,
        });
        const bindings = (await openOptions(bindingChoice)).getByRole('option');
        await expect(bindings).toHaveCount(1);
        await bindings.click();
        await checkpoint
          .getByRole('button', { name: 'Use binding as postcondition', exact: true })
          .click();
        await expect(
          checkpoint.getByRole('list', { name: 'Configured postcondition', exact: true }),
        ).toContainText('Required exact binding revision');
        await planner
          .getByRole('button', { name: 'Check physical requirements', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Declared physical constraints satisfied. Nothing was saved or reserved.',
        );
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await planner
          .getByLabel('Reserve until', { exact: true })
          .fill(new Date(Date.now() + 600000).toISOString().slice(0, 16));
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await planner
          .getByRole('checkbox', { name: 'Physical transition performed', exact: true })
          .check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Reported installation recorded. Live health has not been asserted.',
        );
        const replaced = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } },
          }),
        });
        expect(replaced.physical.occupancy.map((o) => o.placement.item)).toEqual([old]);
        expect(replaced.physical.occupancy[0].placement.volume).toEqual(volume);
        const qualityBefore = await rpc({
          oneofKind: 'physical',
          physical: { action: { oneofKind: 'replacementQuality', replacementQuality: {} } },
        });
        const priorCount = qualityBefore.physical.replacementQuality
          .filter(
            (b) =>
              b.decision === m.PhysicalReplacementDecision.CONFIRMED &&
              b.strength === m.PhysicalReplacementStrength.LIMITED,
          )
          .reduce((sum, b) => sum + b.count, 0n);
        await planner.getByText('Replacement evidence and event decision', { exact: true }).click();
        await planner
          .getByRole('button', { name: 'Explain current replacement hypothesis', exact: true })
          .click();
        if (width < 600)
          await planner
            .getByRole('button', { name: 'Continue to event decision', exact: true })
            .click();
        await planner.getByRole('button', { name: 'Not sure / later', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Review decision recorded. Installation and endpoint decisions are unchanged.',
        );
        if (width < 600)
          await planner.getByRole('button', { name: 'Review event judgment', exact: true }).click();
        await planner
          .getByRole('button', { name: 'Confirm replacement event', exact: true })
          .click();
        await expect(planner.locator('.replacement-review')).toContainText(
          'Current attributed judgment: confirmed',
        );
        await planner.getByText('Local replacement review quality', { exact: true }).click();
        await planner
          .getByRole('button', { name: 'Load current review counts', exact: true })
          .click();
        await expect(
          planner.getByText(new RegExp(`confirmed.*${priorCount + 1n} reviewed`)),
        ).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        await planner.screenshot({
          path: join('test-results', `physical-replacement-${width}.png`),
        });
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('acknowledged partial physical work and remaining reservations survive a process crash', async () => {
  // Kill after the acknowledged commit, then retry and cancel without freeing unresolved work.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-physical-crash-'));
  let server = await host(dir);
  try {
    const before = workspaceClient(server.url);
    let { rpc } = before;
    const rack = await before.create(m.AssetKind.RACK, 'Crash recovery enclosure');
    const parts: AssetRef[] = [];
    for (const name of ['Installed part', 'Unresolved spare', 'Conflicting spare'])
      parts.push(await before.create(m.AssetKind.DEVICE, name));
    const volume = { x: extent(500000n), y: extent(44450n), z: extent(1000000n) };
    await rpc({
      oneofKind: 'physical',
      physical: {
        action: {
          oneofKind: 'define',
          define: {
            definition: m.PhysicalDefinition.create({
              target: rack,
              basis: 'Measured fixture enclosure and recorded occupants',
              volume,
              occupancyCoverage: volume,
              mounting: 'Fixture rails',
            }),
          },
        },
      },
    });
    for (const target of parts) {
      const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
      const changes = sizeFields('Measured fixture body', {
        width: 250000n,
        height: 44450n,
        depth: 1000000n,
      });
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target,
          expected: item.revision,
          kind: m.AssetKind.DEVICE,
          changes,
        }),
      });
      await rpc({
        oneofKind: 'physical',
        physical: {
          action: {
            oneofKind: 'define',
            define: {
              definition: m.PhysicalDefinition.create({
                target,
                basis: 'Qualified fixture rails and service margins',
                mounting: 'Fixture rails',
                clearance: {},
              }),
            },
          },
        },
      });
    }
    let plan = (
      await rpc({
        oneofKind: 'physical',
        physical: {
          action: {
            oneofKind: 'save',
            save: {
              plan: m.PhysicalPlan.create({
                name: 'Recover partial installation',
                steps: parts.slice(0, 2).map((item, index) => ({
                  action: {
                    oneofKind: 'placement',
                    placement: {
                      item,
                      enclosure: rack,
                      volume: {
                        ...volume,
                        x: { startUm: BigInt(index) * 250000n, lengthUm: 250000n },
                      },
                    },
                  },
                })),
              }),
            },
          },
        },
      })
    ).physical.plan;
    plan = (
      await rpc({
        oneofKind: 'physical',
        physical: {
          action: {
            oneofKind: 'reserve',
            reserve: {
              plan: { id: plan.id, revision: plan.revision },
              untilMs: BigInt(Date.now() + 600000),
            },
          },
        },
      })
    ).physical.plan;
    const admitted = { id: plan.id, revision: plan.revision };
    const installFirst = m.PhysicalCompletion.create({ plan: admitted, completedSteps: [0] });
    await rpc({
      oneofKind: 'physical',
      physical: { action: { oneofKind: 'complete', complete: installFirst } },
    });
    await server.crash();
    server = await host(dir);
    ({ rpc } = workspaceClient(server.url));
    plan = (
      await rpc({
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'load', load: { id: admitted.id, revision: 0n } } },
      })
    ).physical.plan;
    expect(plan.state).toBe(m.PhysicalPlanState.PARTIAL);
    expect(plan.steps.map((s) => s.state)).toEqual([
      m.PhysicalStepState.RECORDED,
      m.PhysicalStepState.RESERVED,
    ]);
    const occupied = (
      await rpc({
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } } },
      })
    ).physical.occupancy;
    expect(occupied.map((o) => o.placement.item)).toEqual([parts[0]]);
    await expect(
      rpc({
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'complete', complete: installFirst } },
      }),
    ).rejects.toThrow();
    plan = (
      await rpc({
        oneofKind: 'physical',
        physical: {
          action: { oneofKind: 'cancel', cancel: { id: plan.id, revision: plan.revision } },
        },
      })
    ).physical.plan;
    const proposal = m.PhysicalPlan.create({
      name: 'Cannot consume unresolved recovery space',
      steps: [
        {
          action: {
            oneofKind: 'placement',
            placement: {
              item: parts[2],
              enclosure: rack,
              volume: { ...volume, x: { startUm: 250000n, lengthUm: 250000n } },
            },
          },
        },
      ],
    });
    const blocked = (
      await rpc({
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'preview', preview: { plan: proposal } } },
      })
    ).physical;
    expect(blocked.state).toBe(m.RequirementState.FAILED);
    const done = (
      await rpc({
        oneofKind: 'physical',
        physical: {
          action: {
            oneofKind: 'complete',
            complete: m.PhysicalCompletion.create({
              plan: { id: plan.id, revision: plan.revision },
              notPerformedSteps: [1],
            }),
          },
        },
      })
    ).physical.plan;
    expect(done.steps.map((s) => s.state)).toEqual([
      m.PhysicalStepState.RECORDED,
      m.PhysicalStepState.NOT_PERFORMED,
    ]);
    const released = (
      await rpc({
        oneofKind: 'physical',
        physical: { action: { oneofKind: 'preview', preview: { plan: proposal } } },
      })
    ).physical;
    expect(released.state).toBe(m.RequirementState.SATISFIED);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('named cable ends preserve definitions on desktop and phone', async ({ browser }) => {
  // Ends belong to the retained cable, not the optic that may later be replaced.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-cable-ends-'));
  const server = await host(dir);
  try {
    const { rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const cable = await create(page, `Retained cable ${width}`, 'CABLE');
        await page
          .getByText('Usable enclosure space and physical constraints', { exact: true })
          .click();
        const facts = page.locator('.physical-facts');
        await facts
          .getByRole('textbox', { name: 'Measurement or specification source', exact: true })
          .fill('Vendor-confirmed inseparable assembly');
        await choose(
          facts.getByRole('combobox', { name: 'Assembly construction', exact: true }),
          'AOC, inseparable end modules',
        );
        await facts.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(page.locator('.notice .q-banner__content')).toHaveText(
          'Physical facts saved.',
        );
        const panel = page.getByRole('region', { name: 'Cable ends', exact: true });
        await panel.getByRole('button', { name: 'Inspect named cable ends', exact: true }).click();
        for (const key of ['A', 'B']) {
          await panel.getByRole('textbox', { name: 'Structural end key', exact: true }).fill(key);
          await panel.getByRole('textbox', { name: 'End label', exact: true }).fill(`End ${key}`);
          await panel
            .getByRole('textbox', { name: 'End definition source', exact: true })
            .fill('Labels read from the retained cable');
          await panel
            .getByRole('textbox', { name: 'Connector designation, if known', exact: true })
            .fill('LC/UPC duplex');
          await panel
            .getByRole('textbox', { name: 'Known assembly channels', exact: true })
            .fill('1, 2');
          await panel.getByRole('button', { name: 'Save end definition', exact: true }).click();
          await expect(
            panel.getByRole('button', { name: `Edit end: End ${key}`, exact: true }),
          ).toBeEnabled();
        }
        await page.reload();
        await panel.getByRole('button', { name: 'Inspect named cable ends', exact: true }).click();
        await expect(panel.getByRole('listitem')).toHaveCount(2);
        await panel.getByRole('button', { name: 'Edit end: End A', exact: true }).click();
        await expect(
          panel.getByRole('textbox', { name: 'Structural end key', exact: true }),
        ).toBeDisabled();
        await expect(
          panel.getByRole('textbox', { name: 'Known assembly channels', exact: true }),
        ).toHaveValue('1, 2');
        await panel
          .getByRole('textbox', { name: 'End label', exact: true })
          .fill('Rack-facing end');
        // A failed post-commit read must not hide the successful mutation or its parent refresh.
        let writes = 0,
          parentReads = 0,
          failRefresh = false;
        const failCommittedRefresh = async (route: Route) => {
          const { command } = sentRequest(route);
          if (
            command.oneofKind === 'physical' &&
            command.physical.action.oneofKind === 'cableEnd'
          ) {
            writes++;
            failRefresh = true;
          } else if (
            command.oneofKind === 'physical' &&
            command.physical.action.oneofKind === 'cableEnds' &&
            failRefresh
          ) {
            failRefresh = false;
            await route.abort('failed');
            return;
          } else if (writes > 0 && command.oneofKind === 'query') parentReads++;
          await route.continue();
        };
        await page.route('**/omloom.workspace.v1.Workspace/Call', failCommittedRefresh);
        await panel.getByRole('button', { name: 'Save end definition', exact: true }).click();
        await expect(panel.getByRole('alert')).toContainText('End definition saved.');
        await expect.poll(() => parentReads).toBeGreaterThan(0);
        expect(writes).toBe(1);
        const stored = (
          await rpc({
            oneofKind: 'physical',
            physical: { action: { oneofKind: 'cableEnds', cableEnds: { cable } } },
          })
        ).physical.cableEnds;
        expect(stored.find((end) => end.key === 'A')?.name).toBe('Rack-facing end');
        await page.unroute('**/omloom.workspace.v1.Workspace/Call', failCommittedRefresh);
        await panel.getByRole('button', { name: 'First end page', exact: true }).click();
        await expect(
          panel.getByRole('button', { name: 'Edit end: Rack-facing end', exact: true }),
        ).toBeEnabled();
        await expect(panel.getByRole('listitem')).toHaveCount(2);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('cable wiring reports preserve intent on desktop and phone', async ({ browser }) => {
  // The same plan API records manual wiring, without treating it as verified service health.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-wiring-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const target = await create(page, `Fiber socket ${width}`, 'PORT');
        const { rpc } = workspaceClient(server.url);
        const mating = {
          profile: {
            issuer: 'private:manual',
            key: 'lc-duplex',
            basis: 'Operator measured pair 1',
          },
          role: m.PhysicalMatingRole.SIDE_B,
        };
        await rpc({
          oneofKind: 'physical',
          physical: {
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target,
                  basis: 'Measured socket',
                  mating,
                }),
              },
            },
          },
        });
        await create(page, `Fiber cable ${width}`, 'CABLE');
        const ends = page.getByRole('region', { name: 'Cable ends', exact: true });
        await ends.getByRole('button', { name: 'Inspect named cable ends', exact: true }).click();
        await ends.getByLabel('Structural end key', { exact: true }).fill('A');
        await ends.getByLabel('End label', { exact: true }).fill('Near end');
        await ends
          .getByLabel('End definition source', { exact: true })
          .fill('Operator-labelled cable');
        await ends.getByLabel('A sourced mating contract is known', { exact: true }).check();
        await ends.getByLabel('Contract issuer', { exact: true }).fill('private:manual');
        await ends.getByLabel('Interface contract', { exact: true }).fill('lc-duplex');
        await ends
          .getByLabel('Contract revision or source', { exact: true })
          .fill('Operator measured pair 1');
        // An undeclared side must be a missing form value, not a valid mating side.
        const side = ends.getByRole('combobox', { name: 'Mating side', exact: true });
        const submitted: (PhysicalCableEnd | undefined)[] = [];
        page.on('request', (request) => {
          if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return;
          const { command } = sentRequest(request);
          if (command.oneofKind === 'physical' && command.physical.action.oneofKind === 'cableEnd')
            submitted.push(command.physical.action.cableEnd.end);
        });
        await expect(side).toHaveValue('');
        await ends.getByRole('button', { name: 'Save end definition', exact: true }).click();
        await expect(ends.getByRole('alert')).toHaveText('Choose a value.');
        expect(submitted).toHaveLength(0);
        await choose(side, 'side a');
        await expect(ends.getByRole('alert')).toHaveCount(0);
        await ends.getByRole('button', { name: 'Save end definition', exact: true }).click();
        await expect(
          ends.getByRole('button', { name: 'Edit end: Near end', exact: true }),
        ).toBeEnabled();
        expect(submitted.map((end) => end?.mating?.role)).toEqual([m.PhysicalMatingRole.SIDE_A]);
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner.getByLabel('Installation plan name', { exact: true }).fill('Connect fiber');
        await choose(planner.getByRole('combobox', { name: 'Cable end', exact: true }), / · A$/);
        await search(
          planner.getByRole('combobox', { name: 'Find port', exact: true }),
          `Fiber socket ${width}`,
        );
        await page
          .getByRole('option', { name: `Use port: Fiber socket ${width}`, exact: true })
          .click();
        await choose(
          planner.getByRole('combobox', { name: 'Intended destination', exact: true }),
          'Adopt selected port as intent',
        );
        await planner
          .getByRole('button', { name: 'Add cable-end transition', exact: true })
          .click();
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(
          planner.getByRole('button', { name: 'Check and reserve capacity', exact: true }),
        ).toBeVisible();
        const deadline = await page.evaluate(() => {
          const date = new Date(Date.now() + 600000);
          return new Date(date.getTime() - date.getTimezoneOffset() * 60000)
            .toISOString()
            .slice(0, 16);
        });
        await planner.getByLabel('Reserve until', { exact: true }).fill(deadline);
        const reserved = (request: Request) => {
          if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return undefined;
          const { command } = sentRequest(request);
          return command.oneofKind === 'physical' && command.physical.action.oneofKind === 'reserve'
            ? command.physical.action.reserve
            : undefined;
        };
        const sent = page.waitForRequest((request) => !!reserved(request));
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        const reservation = reserved(await sent)!;
        expect(Number(reservation.untilMs)).toBeGreaterThan(Date.now());
        expect(Number(reservation.untilMs) - Date.now()).toBeLessThanOrEqual(600000);
        expect(reservation.plan?.revision).toBeGreaterThan(0n);
        await expect(planner.getByRole('status')).toHaveText(
          'Capacity reserved. Installation is not confirmed.',
        );
        await planner.getByLabel('Cable-end outcome reported', { exact: true }).check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.getByRole('status')).toContainText('Reported installation recorded.');
        await ends.getByRole('button', { name: 'Inspect named cable ends', exact: true }).click();
        await expect(ends).toContainText(
          `Reported attached: Fiber socket ${width}. Service not verified.`,
        );
        await expect(ends).toContainText(`Intended destination: Fiber socket ${width}.`);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('selected capacity offers can be inspected and revoked on desktop and phone', async ({
  browser,
}) => {
  // These are actual disclosure profiles, not another occupant list or a reservation promise.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-offers-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const rack = await create(page, `Offer rack ${width}`, 'RACK');
        const { rpc } = workspaceClient(server.url);
        const recorded = { x: extent(500000n), y: extent(2000000n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: {
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: rack,
                  basis: 'Measured rack interior and recorded fixture occupancy',
                  volume: recorded,
                  occupancyCoverage: recorded,
                }),
              },
            },
          },
        });
        await page.reload();
        await page
          .getByText('Offer selected capacity without occupant access', { exact: true })
          .click();
        const panel = page.locator('.physical-offers');
        // The region that announces foreign changes to the form is empty here.
        const announced = panel.getByRole('status').filter({ hasText: /\S/ });
        await panel.getByLabel('Offer name', { exact: true }).fill(`Approved region ${width}`);
        await panel.getByLabel('Recipient identity', { exact: true }).fill('fixture-operator');
        await panel
          .getByRole('button', { name: 'Use current usable enclosure region', exact: true })
          .click();
        await expect(panel.getByLabel('Z length (mm)', { exact: true })).toHaveValue('1000');
        let writes = 0,
          parentReads = 0,
          failRefresh = false;
        const failCommittedRefresh = async (route: Route) => {
          const { command } = sentRequest(route);
          if (command.oneofKind === 'physical' && command.physical.action.oneofKind === 'offer') {
            writes++;
            failRefresh = true;
          } else if (
            command.oneofKind === 'physical' &&
            command.physical.action.oneofKind === 'offers' &&
            failRefresh
          ) {
            failRefresh = false;
            await route.abort('failed');
            return;
          } else if (writes > 0 && command.oneofKind === 'query') parentReads++;
          await route.continue();
        };
        await page.route('**/omloom.workspace.v1.Workspace/Call', failCommittedRefresh);
        await panel.getByLabel('Recipient identity', { exact: true }).fill('é'.repeat(70));
        await panel.getByRole('button', { name: 'Save reviewed offer', exact: true }).click();
        await expect(panel.getByRole('alert')).toHaveText(
          'Recipient identity must use at most 128 UTF-8 bytes.',
        );
        expect(writes).toBe(0);
        await panel.getByLabel('Recipient identity', { exact: true }).fill('é'.repeat(64));
        await panel.getByRole('button', { name: 'Save reviewed offer', exact: true }).click();
        await expect(announced).toHaveText('Profile saved. No capacity is reserved.');
        await expect(panel.getByRole('alert')).toContainText(
          'The saved profile list could not be refreshed',
        );
        await expect.poll(() => parentReads).toBeGreaterThan(0);
        expect(writes).toBe(1);
        await expect(panel.getByLabel('Offer name', { exact: true })).toHaveValue(
          `Approved region ${width}`,
        );
        await page.unroute('**/omloom.workspace.v1.Workspace/Call', failCommittedRefresh);
        await panel.getByRole('button', { name: 'Save reviewed offer', exact: true }).click();
        const edit = panel.getByRole('button', {
          name: `Edit offer: Approved region ${width}`,
          exact: true,
        });
        await expect(edit).toBeEnabled();
        await expect(panel.locator('code')).toHaveCount(1);
        const id = await panel.locator('code').innerText();
        expect(id).toMatch(/^[0-9a-f-]{36}$/);
        await page.getByText('Inspect offered capacity', { exact: true }).click();
        const access = page.locator('.availability-access');
        await access.getByLabel('Availability profile ID', { exact: true }).fill(id);
        await access.getByRole('button', { name: 'Check offered region', exact: true }).click();
        await expect(access.getByRole('status')).toHaveText(
          'Available within supplied constraints',
        );
        for (const failed of [false, true]) {
          const { promise: arrived, resolve: arrive } = Promise.withResolvers<void>(),
            { promise: held, resolve: release } = Promise.withResolvers<void>();
          const delayed = async (route: Route) => {
            const { command } = sentRequest(route);
            if (
              command.oneofKind !== 'physical' ||
              command.physical.action.oneofKind !== 'availability'
            ) {
              await route.continue();
              return;
            }
            const response = await route.fetch();
            arrive();
            await held;
            if (failed) await route.abort('failed');
            else await route.fulfill({ response });
          };
          await page.route('**/omloom.workspace.v1.Workspace/Call', delayed);
          try {
            await access.getByRole('button', { name: 'Check offered region', exact: true }).click();
            await arrived;
            await access
              .getByLabel('Availability profile ID', { exact: true })
              .fill(`${id[0] === '0' ? '1' : '0'}${id.slice(1)}`);
            release();
            await expect(
              access.getByRole('button', { name: 'Check offered region', exact: true }),
            ).toBeEnabled();
            await expect(access.getByRole('region', { name: 'Offered availability' })).toHaveCount(
              0,
            );
            await expect(access.getByRole('alert')).toHaveCount(0);
          } finally {
            release();
            await page.unroute('**/omloom.workspace.v1.Workspace/Call', delayed);
          }
          await access.getByLabel('Availability profile ID', { exact: true }).fill(id);
          await access.getByRole('button', { name: 'Check offered region', exact: true }).click();
          await expect(access.getByRole('status')).toHaveText(
            'Available within supplied constraints',
          );
        }
        await edit.click();
        await panel.getByLabel('X length (mm)', { exact: true }).fill('');
        await panel.getByRole('button', { name: 'Revoke this offer', exact: true }).click();
        await expect(announced).toHaveText(
          'Profile revoked. New availability disclosure is stopped.',
        );
        await expect(panel).toContainText(
          'Profile revoked. New availability disclosure is stopped.',
        );
        await access.getByRole('button', { name: 'Check offered region', exact: true }).click();
        await expect(access.getByRole('alert')).toHaveText(
          'This request is unavailable or outside your current permissions.',
        );
        await expect(access.getByRole('region', { name: 'Offered availability' })).toHaveCount(0);
        await edit.click();
        await panel
          .getByLabel('Offer name', { exact: true })
          .fill(`Edited revoked region ${width}`);
        await panel.getByRole('button', { name: 'Save reviewed offer', exact: true }).click();
        await expect(
          panel.getByRole('button', {
            name: `Edit offer: Edited revoked region ${width}`,
            exact: true,
          }),
        ).toBeVisible();
        const listed = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'offers', offers: { enclosure: rack } },
          }),
        });
        expect(listed.physical.offers).toHaveLength(1);
        expect(listed.physical.offers[0].revoked).toBe(true);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('partial equipment can use a saved unvalidated allocation on desktop and phone', async ({
  browser,
}) => {
  // A proposed box never creates source dimensions or a free-space claim when knowledge is incomplete.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-partial-plan-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const equipment = await create(page, `Partial equipment ${width}`);
        await create(page, `Unsurveyed rack ${width}`, 'RACK');
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Unvalidated allocation ${width}`);
        await search(
          planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
          `Partial equipment ${width}`,
        );
        await page
          .getByRole('option', { name: `Use equipment: Partial equipment ${width}`, exact: true })
          .click();
        await planner
          .getByRole('checkbox', { name: 'Use an explicit plan-only allocation', exact: true })
          .check();
        for (const [axis, length] of [
          ['X', '440'],
          ['Y', '44.45'],
          ['Z', '500'],
        ]) {
          await planner.getByLabel(`${axis} allocation start (mm)`, { exact: true }).fill('0');
          await planner.getByLabel(`${axis} allocation length (mm)`, { exact: true }).fill(length);
        }
        await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        const before = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        await planner
          .getByRole('button', { name: 'Check physical requirements', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Physical result unknown: missing. Nothing was saved or reserved.',
        );
        const after = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        expect(after.physical.revision).toBe(before.physical.revision);
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Plan saved. Nothing is reserved or installed.',
        );
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        await planner
          .getByRole('button', { name: `Unvalidated allocation ${width} · draft`, exact: true })
          .click();
        await expect(planner).toContainText('Z allocation: 0 mm + 500 mm');
        const current = await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: equipment }),
        });
        expect(
          current.detail.item.fields.filter((f) => ['width', 'height', 'depth'].includes(f.name)),
        ).toEqual([]);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('physical dimensions save and reload on desktop and phone', async ({ browser }) => {
  // The real form preserves exact units through the API and disk store, including phone navigation.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-physical-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        await create(page, `Measured rack ${width}`, 'RACK');
        await toggleSection(page, 'Usable enclosure space and physical constraints');
        await page
          .getByRole('textbox', { name: 'Measurement or specification source', exact: true })
          .fill('Measured inner mounting envelope');
        await page
          .getByRole('checkbox', { name: 'Usable enclosure dimensions are known', exact: true })
          .check();
        await page.getByRole('textbox', { name: 'Width (mm)', exact: true }).fill('482.600');
        await page.getByRole('textbox', { name: 'Height (mm)', exact: true }).fill('1866.900');
        await page.getByRole('textbox', { name: 'Depth (mm)', exact: true }).fill('1000.125');
        await page.getByText('Mounting rail grid', { exact: true }).click();
        await page
          .getByRole('checkbox', { name: 'Rack rail grid and numbering are known', exact: true })
          .check();
        await page.getByLabel('Rail grid top Y (mm)', { exact: true }).fill('30');
        await page.getByLabel('Rail unit count', { exact: true }).fill('40');
        await page.getByLabel('Lowest printed U', { exact: true }).fill('10');
        // A missing answer in a folded section must be shown, not silently refuse the form.
        const direction = page.getByRole('combobox', {
          name: 'Rack numbering direction',
          exact: true,
        });
        await page.getByText('Mounting rail grid', { exact: true }).click();
        await expect(direction).toBeHidden();
        await page.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(direction).toBeFocused();
        await expect(page.locator('.physical-facts').getByRole('alert')).toHaveText(
          'Choose a value.',
        );
        await choose(direction, 'Bottom to top');
        await page.getByText('Known current occupancy region', { exact: true }).click();
        await page
          .getByRole('checkbox', {
            name: 'Current occupancy is completely recorded in this region',
            exact: true,
          })
          .check();
        await page.getByRole('button', { name: 'Copy entered usable region', exact: true }).click();
        await page.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(page.locator('.notice .q-banner__content')).toHaveText(
          'Physical facts saved.',
        );
        await page.reload();
        await toggleSection(page, 'Usable enclosure space and physical constraints');
        await expect(page.getByRole('textbox', { name: 'Width (mm)', exact: true })).toHaveValue(
          '482.6',
        );
        await expect(page.getByRole('textbox', { name: 'Height (mm)', exact: true })).toHaveValue(
          '1866.9',
        );
        await expect(page.getByRole('textbox', { name: 'Depth (mm)', exact: true })).toHaveValue(
          '1000.125',
        );
        await expect(
          page.getByRole('textbox', { name: 'Measurement or specification source', exact: true }),
        ).toHaveValue('Measured inner mounting envelope');
        await toggleSection(page, 'Mounting rail grid');
        await expect(page.getByLabel('Rail grid top Y (mm)', { exact: true })).toHaveValue('30');
        await expect(page.getByLabel('Rail unit count', { exact: true })).toHaveValue('40');
        await expect(page.getByLabel('Lowest printed U', { exact: true })).toHaveValue('10');
        await expect(direction).toHaveValue('Bottom to top');
        await page.getByText('Known current occupancy region', { exact: true }).click();
        await expect(
          page.getByRole('checkbox', {
            name: 'Current occupancy is completely recorded in this region',
            exact: true,
          }),
        ).toBeChecked();
        await expect(
          page.getByRole('textbox', { name: 'Z occupancy length (mm)', exact: true }),
        ).toHaveValue('1000.125');
        await create(page, `Equipment requiring connector access ${width}`);
        await toggleSection(page, 'Usable enclosure space and physical constraints');
        await page
          .getByRole('textbox', { name: 'Measurement or specification source', exact: true })
          .fill('Measured connector access requirement');
        await toggleSection(page, 'Equipment service and connector clearance');
        await page
          .getByRole('checkbox', { name: 'Required clearance measurements are known', exact: true })
          .check();
        for (const face of ['Before X', 'After X', 'Before Y', 'After Y', 'Before Z', 'After Z']) {
          await page
            .getByRole('textbox', { name: `${face} clearance (mm)`, exact: true })
            .fill(face === 'After Z' ? '1.125' : '0');
        }
        await page.getByRole('button', { name: 'Save physical facts', exact: true }).click();
        await expect(page.locator('.notice .q-banner__content')).toHaveText(
          'Physical facts saved.',
        );
        await page.reload();
        await toggleSection(page, 'Usable enclosure space and physical constraints');
        await toggleSection(page, 'Equipment service and connector clearance');
        await expect(
          page.getByRole('checkbox', {
            name: 'Required clearance measurements are known',
            exact: true,
          }),
        ).toBeChecked();
        await expect(
          page.getByRole('textbox', { name: 'After Z clearance (mm)', exact: true }),
        ).toHaveValue('1.125');
        await expect(
          page.getByRole('textbox', { name: 'Before X clearance (mm)', exact: true }),
        ).toHaveValue('0');
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('physical plan reserves then records installation on desktop and phone', async ({
  browser,
}) => {
  // Real commands keep drafts, reservations and manual installation distinct across reloads.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-physical-plan-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
        timezoneId: 'UTC',
      });
      try {
        await page.goto(server.url);
        const equipment = await create(page, `Planned equipment ${width}`);
        const rack = await create(page, `Installation rack ${width}`, 'RACK');
        const existing = await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: equipment }),
        });
        expect(existing.oneofKind).toBe('detail');
        const changes = [
          ...sizeFields('Measured test fixture equipment', {
            width: 440000n,
            height: 44450n,
            depth: 500000n,
          }),
          textField('serial', `material-serial-${width}`),
        ];
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            target: equipment,
            expected: existing.detail.item.revision,
            kind: existing.detail.item.kind,
            changes,
          }),
        });
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: equipment,
                  basis: 'Measured body-only fixture service space',
                  clearance: {},
                }),
              },
            },
          }),
        });
        const volume = { x: extent(482600n), y: extent(1866900n), z: extent(1000000n) };
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: {
              oneofKind: 'define',
              define: {
                definition: m.PhysicalDefinition.create({
                  target: rack,
                  basis: 'Measured usable space, rails and recorded fixture occupancy',
                  volume,
                  occupancyCoverage: volume,
                  rackGrid: {
                    topUm: 30000n,
                    unitCount: 40,
                    firstUnit: 10,
                    direction: m.PhysicalRackDirection.BOTTOM_UP,
                  },
                }),
              },
            },
          }),
        });
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Installation ${width}`);
        await search(
          planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
          `Planned equipment ${width}`,
        );
        await page
          .getByRole('option', { name: `Use equipment: Planned equipment ${width}`, exact: true })
          .click();
        await expect(
          planner.getByRole('button', { name: 'Add planned placement', exact: true }),
        ).toBeEnabled();
        if (width === 1440) {
          const canvas = planner.getByRole('group', {
            name: 'Rack physical placement',
            exact: true,
          });
          await canvas.press('ArrowUp');
          await expect(planner.getByLabel('Starting U', { exact: true })).toHaveValue('11');
          await canvas.press('ArrowDown');
          await expect(planner.getByLabel('Starting U', { exact: true })).toHaveValue('10');
          await canvas.press('Enter');
        } else {
          await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        }
        await expect(
          planner.getByText('Y allocation: 1763.55 mm + 44.45 mm', { exact: true }),
        ).toBeVisible();
        const beforePreview = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        await planner
          .getByRole('button', { name: 'Check physical requirements', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Declared physical constraints satisfied. Nothing was saved or reserved.',
        );
        const afterPreview = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        expect(afterPreview.physical.plans).toEqual(beforePreview.physical.plans);
        expect(afterPreview.physical.revision).toBe(beforePreview.physical.revision);
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Plan saved. Nothing is reserved or installed.',
        );
        const bill = planner.getByRole('region', { name: 'Bill of materials', exact: true });
        await expect(bill.getByRole('listitem')).toHaveCount(1);
        await expect(bill.getByRole('listitem')).toContainText(`serial material-serial-${width}`);
        const downloadPromise = page.waitForEvent('download');
        await bill
          .getByRole('button', { name: 'Export authorized plan and materials', exact: true })
          .click();
        const download = await downloadPromise;
        const exported = JSON.parse(await readFile(await download.path(), 'utf8')) as {
          format: string;
          plan: { steps: unknown[] };
          items: { target: AssetRef; fields: { name: string; text?: string }[] }[];
        };
        expect(exported.format).toBe('omloom.physical-plan.v1');
        expect(exported.plan.steps).toHaveLength(1);
        expect(
          exported.items.some(
            (i) =>
              i.target.assetId === equipment.assetId &&
              i.fields.some((f) => f.name === 'serial' && f.text === `material-serial-${width}`),
          ),
        ).toBe(true);
        expect(
          (
            await rpc({
              oneofKind: 'physical',
              physical: m.Physical.create({
                action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } },
              }),
            })
          ).physical.occupancy,
        ).toEqual([]);
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        await planner
          .getByRole('button', { name: `Installation ${width} · draft`, exact: true })
          .click();
        await planner
          .getByLabel('Reserve until', { exact: true })
          .fill(new Date(Date.now() + 600000).toISOString().slice(0, 16));
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Capacity reserved. Installation is not confirmed.',
        );
        await planner.getByRole('checkbox', { name: /^Actually installed:/ }).check();
        await planner
          .getByLabel('Installation discrepancies', { exact: true })
          .fill('Installed manually; cable connectivity not checked.');
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Reported installation recorded. Live health has not been asserted.',
        );
        const read = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'read', read: { enclosure: rack, occupants: true } },
          }),
        });
        expect(read.physical.occupancy.map((o) => o.placement.item)).toEqual([equipment]);
        expect(read.physical.occupancy[0].placement.volume.y).toEqual({
          startUm: 1763550n,
          lengthUm: 44450n,
        });
        await expect(
          planner.getByRole('group', { name: 'Rack physical placement', exact: true }),
        ).toBeVisible();
        await expect(
          page.getByRole('region', { name: 'Resource details' }).getByRole('button', {
            name: `installed in · Planned equipment ${width}`,
            exact: true,
          }),
        ).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        // A physical command must refresh the enclosing context before another editor writes.
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        const editor = page.getByRole('dialog');
        await editor
          .getByLabel('Description', { exact: true })
          .fill('Installed equipment confirmed; service health remains unknown.');
        await editor.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(editor).toBeHidden();
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('plan checkpoints gate successive installation on desktop and phone', async ({ browser }) => {
  // Native storage and real UI preserve unknown checks, block dependent work and recheck without replay.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-plan-checkpoints-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
        timezoneId: 'UTC',
      });
      try {
        await page.goto(server.url);
        const a = await create(page, `Checkpoint A ${width}`);
        const b = await create(page, `Checkpoint B ${width}`);
        const rack = await create(page, `Checkpoint rack ${width}`, 'RACK');
        for (const target of [a, b]) {
          const detail = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) });
          const changes = sizeFields('Explicit physical specification', {
            width: 440000n,
            height: 44450n,
            depth: 500000n,
          });
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              target,
              kind: m.AssetKind.DEVICE,
              expected: detail.detail.item.revision,
              changes,
            }),
          });
          await rpc({
            oneofKind: 'physical',
            physical: m.Physical.create({
              action: {
                oneofKind: 'define',
                define: {
                  definition: m.PhysicalDefinition.create({
                    target,
                    basis: 'Measured body-only service envelope for checkpoint fixture',
                    clearance: {},
                  }),
                },
              },
            }),
          });
        }
        const recorded = { x: extent(500000n), y: extent(2000000n), z: extent(1000000n) };
        const rackDefinition = m.PhysicalDefinition.create({
          target: rack,
          basis: 'Measured usable space and recorded fixture occupancy',
          volume: recorded,
          occupancyCoverage: recorded,
        });
        await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({
            action: { oneofKind: 'define', define: { definition: rackDefinition } },
          }),
        });
        await page.reload();
        await page.getByText('Plan installation from enclosing scope', { exact: true }).click();
        const planner = page.locator('.physical-planner');
        await planner
          .getByLabel('Installation plan name', { exact: true })
          .fill(`Checkpoint plan ${width}`);
        for (const [name, unit] of [
          [`Checkpoint A ${width}`, '1'],
          [`Checkpoint B ${width}`, '2'],
        ]) {
          await search(
            planner.getByRole('combobox', { name: 'Find equipment', exact: true }),
            name,
          );
          await page.getByRole('option', { name: `Use equipment: ${name}`, exact: true }).click();
          await planner.getByLabel('Position from usable top (U)', { exact: true }).fill(unit);
          await planner.getByRole('button', { name: 'Add planned placement', exact: true }).click();
        }
        const first = planner.getByRole('region', { name: 'Step 1 controls', exact: true });
        await first.getByText('Configure a postcondition', { exact: true }).click();
        await choose(
          first.getByRole('combobox', { name: 'Required fact', exact: true }),
          'description',
        );
        await first.getByLabel('Required value', { exact: true }).fill('Ready for next step');
        await first.getByRole('button', { name: 'Use this postcondition', exact: true }).click();
        const second = planner.getByRole('region', { name: 'Step 2 controls', exact: true });
        await choose(
          second.getByRole('combobox', { name: 'Preceding step', exact: true }),
          /^1 · /,
        );
        await choose(
          second.getByRole('combobox', { name: 'Continue when', exact: true }),
          'Postcondition satisfied',
        );
        await second.getByRole('button', { name: 'Add prerequisite', exact: true }).click();
        // A dependent condition cannot be removed, but reported-only prerequisites do not lock it.
        const removeCheck = first.getByRole('button', {
          name: 'Remove postcondition',
          exact: true,
        });
        await expect(removeCheck).toBeDisabled();
        await expect(first).toContainText(
          'Change dependent prerequisites before removing this postcondition.',
        );
        for (const when of ['Work reported', 'Postcondition failed', 'Postcondition satisfied']) {
          await second.getByRole('button', { name: 'Remove prerequisite', exact: true }).click();
          await expect(removeCheck).toBeEnabled();
          await choose(second.getByRole('combobox', { name: 'Continue when', exact: true }), when);
          await second.getByRole('button', { name: 'Add prerequisite', exact: true }).click();
          if (when === 'Work reported') await expect(removeCheck).toBeEnabled();
          else await expect(removeCheck).toBeDisabled();
        }
        await planner.getByRole('button', { name: 'Save installation plan', exact: true }).click();
        await expect(planner.getByRole('status')).toHaveText(
          'Plan saved. Nothing is reserved or installed.',
        );
        await planner
          .getByLabel('Reserve until', { exact: true })
          .fill(new Date(Date.now() + 600000).toISOString().slice(0, 16));
        await planner
          .getByRole('button', { name: 'Check and reserve capacity', exact: true })
          .click();
        await expect(planner.getByRole('status')).toHaveText(
          'Capacity reserved. Installation is not confirmed.',
        );
        const next = planner.getByRole('checkbox', {
          name: `Actually installed: Checkpoint B ${width}`,
          exact: true,
        });
        await expect(next).toBeDisabled();
        await planner
          .getByRole('checkbox', { name: `Actually installed: Checkpoint A ${width}`, exact: true })
          .check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(first).toContainText('Current result: unknown');
        await expect(next).toBeDisabled();
        const detail = await rpc({ oneofKind: 'read', read: m.Read.create({ target: a }) });
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            target: a,
            kind: m.AssetKind.DEVICE,
            expected: detail.detail.item.revision,
            changes: [
              { name: 'description', value: { oneofKind: 'text', text: 'Ready for next step' } },
            ],
          }),
        });
        const before = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        await planner.getByRole('button', { name: 'Recheck postconditions', exact: true }).click();
        await expect(first).toContainText('Current result: satisfied');
        await expect(next).toBeEnabled();
        const after = await rpc({
          oneofKind: 'physical',
          physical: m.Physical.create({ action: { oneofKind: 'list', list: { limit: 25 } } }),
        });
        expect(after.physical.revision).toBe(before.physical.revision);
        await next.check();
        await planner
          .getByRole('button', { name: 'Record selected installation', exact: true })
          .click();
        await expect(
          planner.getByRole('heading', { name: `Checkpoint plan ${width} completed`, exact: true }),
        ).toBeVisible();
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('requirements explain current and incomplete equipment on desktop and phone', async ({
  browser,
}) => {
  // The real UI queries the disk-backed common evaluator; checks never create a plan or effect.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-requirements-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        const target = await create(page, `Requirements ${width}`);
        const { rpc, revision } = workspaceClient(server.url);
        const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            target,
            kind: m.AssetKind.DEVICE,
            expected: detail.item.revision,
            changes: [
              { name: 'drive_bays', value: { oneofKind: 'integer', integer: 12n } },
              {
                name: 'width',
                value: {
                  oneofKind: 'equipment',
                  equipment: {
                    basis: 'Measured enclosure',
                    assertion: {
                      oneofKind: 'quantity',
                      quantity: { lower: 440n, upper: 440n, unit: 'mm', scale: 0 },
                    },
                  },
                },
              },
              {
                name: 'model',
                value: {
                  oneofKind: 'equipment',
                  equipment: {
                    basis: 'Visible shape, exact model unconfirmed',
                    assertion: {
                      oneofKind: 'alternatives',
                      alternatives: {
                        candidates: [{ value: 'Model A', scorePpm: 950000 }],
                        excluded: [],
                        exhaustive: false,
                        domain: 'Rack models',
                      },
                    },
                  },
                },
              },
            ],
          }),
        });
        const beforeRequirementRevision = await revision();
        await page.reload();
        await page.getByText('Check recorded requirements', { exact: true }).click();
        await choose(
          page.getByRole('combobox', { name: 'Required fact', exact: true }),
          'drive bays',
        );
        await choose(
          page.getByRole('combobox', { name: 'Required comparison', exact: true }),
          'At least',
        );
        await page.getByRole('textbox', { name: 'Required value (count)', exact: true }).fill('12');
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        const result = page.getByRole('region', { name: 'Requirement result' });
        await expect(
          result.getByRole('heading', { name: 'Recorded evidence matches', exact: true }),
        ).toBeVisible();
        await page.getByRole('textbox', { name: 'Required value (count)', exact: true }).fill('13');
        await expect(result).toBeHidden();
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(
          result.getByRole('heading', { name: 'Requirement not satisfied', exact: true }),
        ).toBeVisible();
        await choose(
          page.getByRole('combobox', { name: 'Evidence layer', exact: true }),
          'Dated observations',
        );
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(
          result.getByRole('heading', { name: 'Requirement not established', exact: true }),
        ).toBeVisible();
        await choose(
          page.getByRole('combobox', { name: 'Evidence layer', exact: true }),
          'Accepted configuration',
        );
        await choose(page.getByRole('combobox', { name: 'Required fact', exact: true }), 'model');
        await page.getByRole('textbox', { name: 'Required value', exact: true }).fill('Model A');
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(
          result.getByRole('heading', { name: 'Requirement not established', exact: true }),
        ).toBeVisible();
        await expect(result.getByText('incomplete', { exact: true })).toBeVisible();
        await choose(page.getByRole('combobox', { name: 'Required fact', exact: true }), 'width');
        await expect(
          page.getByRole('button', { name: 'Check requirement', exact: true }),
        ).toBeDisabled();
        await choose(
          page.getByRole('combobox', { name: 'Required comparison', exact: true }),
          'At most',
        );
        // A malformed measurement is explained at its own field and asks nothing.
        const measurement = page.getByRole('textbox', { name: 'Required value (mm)', exact: true });
        const malformed = page
          .locator('.requirement-question')
          .getByText('Enter a nonnegative measurement with at most six decimal places.', {
            exact: true,
          });
        await measurement.fill('wide');
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(malformed).toBeVisible();
        await expect(result).toBeHidden();
        await measurement.fill('450');
        await expect(malformed).toBeHidden();
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(
          result.getByRole('heading', { name: 'Recorded evidence matches', exact: true }),
        ).toBeVisible();
        if (width === 390)
          await page.screenshot({ path: 'test-results/requirements-phone.png', fullPage: true });
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        expect(await revision()).toBe(beforeRequirementRevision);
        expect(
          (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item.revision,
        ).toBe(detail.item.revision + 1n);
        await page.goto(server.url);
        await create(page, `Requirement account ${width}`, 'PROVIDER_ACCOUNT');
        await page.getByRole('button', { name: 'Edit account metadata', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await dialog.getByLabel('Provider namespace', { exact: true }).fill('registrar.example');
        await dialog
          .getByLabel('Provider account identity', { exact: true })
          .fill(`requirement-${width}`);
        await choose(
          dialog.getByLabel('Account kind', { exact: true }),
          'Human administration account',
        );
        await choose(
          dialog.getByLabel('Provider delegation', { exact: true }),
          'Owner action only',
        );
        await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
        await expect(dialog).toBeHidden();
        const beforeAccountRevision = await revision();
        await page.getByText('Check recorded requirements', { exact: true }).click();
        await choose(
          page.getByRole('combobox', { name: 'Required fact', exact: true }),
          'delegation',
        );
        await choose(
          page.getByRole('combobox', { name: 'Required value', exact: true }),
          'Scoped delegation',
        );
        await page.getByRole('button', { name: 'Check requirement', exact: true }).click();
        await expect(
          result.getByRole('heading', { name: 'Requirement not satisfied', exact: true }),
        ).toBeVisible();
        await expect(result.getByText('owner action required', { exact: true })).toBeVisible();
        await result.getByRole('button', { name: 'Request owner action', exact: true }).click();
        await expect(
          page.getByRole('dialog').getByText('No eligible binding is available.', { exact: true }),
        ).toBeVisible();
        await page
          .getByRole('dialog')
          .getByRole('button', { name: 'Close dialog', exact: true })
          .click();
        expect(await revision()).toBe(beforeAccountRevision);
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('partial equipment is created and refined on desktop and phone without changing identity', async ({
  browser,
}) => {
  // Real disk/API/UI: uncertain models and visible quantities remain current
  // attributed claims; refinement creates neither disks nor a second machine.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-equipment-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(server.url);
        await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
        let dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'device');
        await dialog.getByLabel('Name', { exact: true }).fill(`Unresolved rack device ${width}`);
        await dialog.getByText('Equipment knowledge', { exact: true }).click();
        for (const fact of ['manufacturer', 'generation', 'drive bays', 'model']) {
          await choose(dialog.getByLabel('Add equipment fact', { exact: true }), fact);
          await dialog.getByRole('button', { name: 'Add selected fact', exact: true }).click();
        }
        await choose(
          dialog.getByLabel('Knowledge for manufacturer', { exact: true }),
          'Known value',
        );
        await dialog.getByLabel('Known manufacturer', { exact: true }).fill('HPE');
        await choose(dialog.getByLabel('Knowledge for generation', { exact: true }), 'Known value');
        await dialog.getByLabel('Known generation', { exact: true }).fill('Gen10');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'virtual machine');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'device');
        await dialog.getByText('Equipment knowledge', { exact: true }).click();
        await expect(dialog.getByLabel('Known manufacturer', { exact: true })).toHaveValue('HPE');
        await choose(
          dialog.getByLabel('Knowledge for drive bays', { exact: true }),
          'Quantity or range',
        );
        await dialog
          .getByLabel('Evidence basis for drive bays', { exact: true })
          .fill('Twelve front bays visible; rear concealed');
        await dialog.getByLabel('Minimum drive bays', { exact: true }).fill('12');
        await choose(
          dialog.getByLabel('Knowledge for model', { exact: true }),
          'Possible / excluded values',
        );
        await dialog
          .getByLabel('Evidence basis for model', { exact: true })
          .fill('Visible front label; exact chassis unresolved');
        await dialog.getByRole('button', { name: 'Add possible model', exact: true }).click();
        await dialog.getByLabel('Possible model 1', { exact: true }).fill('DL160');
        await dialog.getByRole('button', { name: 'Add possible model', exact: true }).click();
        await dialog.getByLabel('Possible model 2', { exact: true }).fill('DL120');
        await choose(
          dialog.getByLabel('Confidence for model', { exact: true }),
          'Attributed probability',
        );
        await dialog
          .getByLabel('Hypothesis domain for model', { exact: true })
          .fill('HPE rack models');
        await dialog.getByLabel('Probability percent 1', { exact: true }).fill('60');
        await dialog.getByLabel('Probability percent 2', { exact: true }).fill('20');
        await dialog
          .getByLabel('Calibration basis for model', { exact: true })
          .fill('Operator supplied corpus/v1');
        await dialog
          .getByLabel('Unknown probability percent for model', { exact: true })
          .fill('20');
        await dialog.getByRole('button', { name: 'Add excluded model', exact: true }).click();
        await dialog.getByLabel('Excluded model 1', { exact: true }).fill('Tower-only chassis');
        await dialog
          .getByLabel('Exclusion reason 1', { exact: true })
          .fill('Rack ears and horizontal enclosure visible');
        await dialog
          .getByLabel('Exclusion coverage 1', { exact: true })
          .fill('Entire front visible');
        await dialog.screenshot({ path: `test-results/equipment-editor-${width}.png` });
        expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
          true,
        );
        await dialog.getByLabel('Probability percent 1', { exact: true }).fill('1e1');
        await dialog.getByLabel('Evidence basis for model', { exact: true }).click();
        await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(dialog).toBeVisible();
        await dialog.getByLabel('Probability percent 1', { exact: true }).fill('60');
        await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(dialog).toBeHidden();
        const detail = page.getByRole('region', { name: 'Resource details' });
        await expect(detail).toContainText('Unknown probability: 20%');
        await expect(detail).toContainText('At least 12 bays; total unknown');
        await expect(detail).toContainText('Excluded: Tower-only chassis');
        const originalUrl = page.url();
        await page.reload();
        await expect(detail).toContainText('Unknown probability: 20%');
        await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
        dialog = page.getByRole('dialog');
        await dialog.getByText('Equipment knowledge', { exact: true }).click();
        await expect(dialog.getByLabel('Maximum drive bays', { exact: true })).toHaveValue('');
        await expect(dialog.getByLabel('Known manufacturer', { exact: true })).toHaveValue('HPE');
        await choose(
          dialog.getByLabel('Knowledge for model', { exact: true }),
          'Reviewed model reference',
        );
        await dialog
          .getByLabel('Evidence basis for model', { exact: true })
          .fill('Reviewed rear chassis label');
        await dialog.getByLabel('Model issuer', { exact: true }).fill('private/owner');
        await dialog.getByLabel('Model key', { exact: true }).fill('confirmed-dl160');
        await dialog.getByLabel('Model basis', { exact: true }).fill('label/v1');
        await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(detail).toContainText(
          'Known reference: issuer: "private/owner"; key: "confirmed-dl160"; basis: "label/v1"',
        );
        expect(page.url()).toBe(originalUrl);
        await expect(detail).toContainText('At least 12 bays; total unknown');
        await page.screenshot({ path: `test-results/equipment-${width}.png`, fullPage: true });
        const opened = await openedTarget(page);
        const { rpc } = workspaceClient(server.url);
        const exported = await rpc({
          oneofKind: 'export',
          export: m.Export.create({
            selection: {
              oneofKind: 'query',
              query: m.Query.create({ roots: [opened], columns: ['model'], limit: 25 }),
            },
            spreadsheet: false,
          }),
        });
        const cell = exported.download.csv.match(/equipment\/claim\/v1:[a-f0-9]+/)?.[0];
        expect(cell).toBeDefined();
        await page.goto(server.url);
        if (width < 600) await page.getByRole('button', { name: 'More', exact: true }).tap();
        await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
        dialog = page.getByRole('dialog', { name: 'Import inventory', exact: true });
        await dialog.getByLabel('Source name', { exact: true }).fill(`equipment-${width}`);
        await dialog
          .getByLabel('CSV', { exact: true })
          .fill(`external_id,name,model\ncopy-${width},Imported equipment ${width},${cell}`);
        await dialog.getByRole('button', { name: 'Add mapping', exact: true }).click();
        await dialog.getByLabel('CSV column', { exact: true }).nth(1).fill('model');
        // An equipment field is offered once, although two lists of fields know it.
        const destination = dialog
          .getByRole('combobox', { name: 'Inventory field', exact: true })
          .nth(1);
        const offered = await openOptions(destination);
        await expect(offered.getByRole('option', { name: /^model/i })).toHaveCount(1);
        await offered.getByRole('option', { name: 'model', exact: true }).click();
        await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
        await expect(dialog).toContainText(
          'Known reference: issuer: "private/owner"; key: "confirmed-dl160"; basis: "label/v1"',
        );
        await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
        await expect(dialog).toBeHidden();
        await page
          .getByRole('button', { name: `Imported equipment ${width}`, exact: true })
          .click();
        await expect(detail).toContainText(
          'Known reference: issuer: "private/owner"; key: "confirmed-dl160"; basis: "label/v1"',
        );
        expect(page.url()).not.toBe(originalUrl);
      } finally {
        await page.close();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('a zero probability, remainder and score are saved and edited again', async ({ page }) => {
  // Zero is a recorded answer, not a missing one: a complete domain requires a zero remainder.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-equipment-zero-'));
  const server = await host(dir);
  try {
    const { rpc } = workspaceClient(server.url);
    await page.goto(server.url);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'device');
    await dialog.getByLabel('Name', { exact: true }).fill('Fully reviewed device');
    await dialog.getByText('Equipment knowledge', { exact: true }).click();
    await choose(dialog.getByLabel('Add equipment fact', { exact: true }), 'model');
    await dialog.getByRole('button', { name: 'Add selected fact', exact: true }).click();
    await choose(
      dialog.getByLabel('Knowledge for model', { exact: true }),
      'Possible / excluded values',
    );
    await dialog.getByLabel('Evidence basis for model', { exact: true }).fill('Front label');
    await choose(
      dialog.getByLabel('Confidence for model', { exact: true }),
      'Attributed probability',
    );
    await dialog.getByLabel('Hypothesis domain for model', { exact: true }).fill('HPE rack models');
    await dialog
      .getByRole('checkbox', { name: 'Complete alternative domain for model', exact: true })
      .click();
    for (const [index, name, percent] of [
      [1, 'DL120', '0'],
      [2, 'DL160', '100'],
    ] as const) {
      await dialog.getByRole('button', { name: 'Add possible model', exact: true }).click();
      await dialog.getByLabel(`Possible model ${index}`, { exact: true }).fill(name);
      await dialog.getByLabel(`Probability percent ${index}`, { exact: true }).fill(percent);
    }
    await dialog
      .getByLabel('Calibration basis for model', { exact: true })
      .fill('Operator supplied corpus/v1');
    await dialog.getByLabel('Unknown probability percent for model', { exact: true }).fill('0');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    const target = await openedTarget(page);
    const recorded = async () =>
      (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item.fields.find(
        (f) => f.name === 'model',
      )?.value;
    const claim = (basis: string, alternatives: object) => ({
      oneofKind: 'equipment',
      equipment: { basis, assertion: { oneofKind: 'alternatives', alternatives } },
    });
    const probabilities = {
      exhaustive: true,
      residualPpm: 0,
      candidates: [
        { value: 'DL120', probabilityPpm: 0 },
        { value: 'DL160', probabilityPpm: 1_000_000 },
      ],
    };
    expect(await recorded()).toMatchObject(claim('Front label', probabilities));

    // The recorded zeros must not block a change elsewhere in the form.
    const edit = async () => {
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      await dialog.getByText('Equipment knowledge', { exact: true }).click();
    };
    await edit();
    await expect(
      dialog.getByLabel('Unknown probability percent for model', { exact: true }),
    ).toHaveValue('0');
    await dialog
      .getByLabel('Evidence basis for model', { exact: true })
      .fill('Front and rear labels');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    expect(await recorded()).toMatchObject(claim('Front and rear labels', probabilities));

    await edit();
    await choose(dialog.getByLabel('Confidence for model', { exact: true }), 'Uncalibrated score');
    await dialog.getByLabel('Uncalibrated score 1', { exact: true }).fill('0');
    await dialog.getByLabel('Uncalibrated score 2', { exact: true }).fill('0.5');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    expect(await recorded()).toMatchObject(
      claim('Front and rear labels', {
        candidates: [
          { value: 'DL120', scorePpm: 0 },
          { value: 'DL160', scorePpm: 500_000 },
        ],
      }),
    );
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('equipment editor checks UTF-8 candidate and exclusion bytes before submitting', async ({
  page,
}) => {
  // HTML maxlength counts code units; the wire contract limits UTF-8 bytes.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-equipment-utf8-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'device');
    await dialog.getByLabel('Name', { exact: true }).fill('UTF8 equipment');
    await dialog.getByText('Equipment knowledge', { exact: true }).click();
    await choose(dialog.getByLabel('Add equipment fact', { exact: true }), 'model');
    await dialog.getByRole('button', { name: 'Add selected fact', exact: true }).click();
    await choose(
      dialog.getByLabel('Knowledge for model', { exact: true }),
      'Possible / excluded values',
    );
    await dialog.getByLabel('Evidence basis for model', { exact: true }).fill('Reviewed label');
    await dialog.getByRole('button', { name: 'Add possible model', exact: true }).click();
    await dialog.getByLabel('Possible model 1', { exact: true }).fill('Candidate');
    await dialog.getByRole('button', { name: 'Add excluded model', exact: true }).click();
    await dialog.getByLabel('Excluded model 1', { exact: true }).fill('Excluded');
    await dialog.getByLabel('Exclusion reason 1', { exact: true }).fill('Rear layout differs');
    await dialog.getByLabel('Exclusion coverage 1', { exact: true }).fill('Rear inspected');
    let requests = 0;
    page.on('request', (request) => {
      if (request.method() === 'POST') requests++;
    });
    for (const [name, valid] of [
      ['Possible model 1', '界'.repeat(53) + 'x'],
      ['Excluded model 1', 'a'.repeat(160)],
    ]) {
      const before = requests;
      await dialog.getByLabel(name, { exact: true }).fill('界'.repeat(53) + 'xx');
      await expect(dialog.getByRole('alert').filter({ hasText: '160 UTF-8 bytes' })).toContainText(
        'Enter at most 160 UTF-8 bytes for each possible or excluded value.',
      );
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      expect(requests).toBe(before);
      await dialog.getByLabel(name, { exact: true }).fill(valid);
      await expect(
        dialog.getByText('Enter at most 160 UTF-8 bytes for each possible or excluded value.', {
          exact: true,
        }),
      ).toHaveCount(0);
    }
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('denied equipment fields stay hidden and unchanged after editing on desktop and phone', async ({
  browser,
}) => {
  // A restricted editor cannot expose, clear or replace an undisclosed model.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-equipment-grants-'));
  let server = await host(dir);
  try {
    let { rpc } = workspaceClient(server.url);
    const model = m.Field.create({
      name: 'model',
      value: {
        oneofKind: 'equipment',
        equipment: {
          basis: 'Reviewed label',
          assertion: {
            oneofKind: 'model',
            model: { issuer: 'catalog.example', key: 'hidden-model', basis: 'v1' },
          },
        },
      },
    });
    const target = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [
            { name: 'name', value: { oneofKind: 'text', text: 'Restricted equipment' } },
            model,
          ],
        }),
      })
    ).mutation.targets[0];
    const before = (
      await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })
    ).detail.item.fields.find((f) => f.name === 'model');
    await server.stop();
    const grants = join(dir, 'grants.json');
    await writeFile(
      grants,
      JSON.stringify([
        {
          selection: { scope: 'all' },
          read: { mode: 'selected', fields: ['name'] },
          write: { mode: 'selected', fields: ['name'] },
          writable: true,
        },
      ]),
    );
    server = await host(dir, 'operator', grants);
    for (const width of [1440, 390]) {
      const page = await browser.newPage({
        viewport: { width, height: 900 },
        isMobile: width < 600,
        hasTouch: width < 600,
      });
      try {
        await page.goto(
          `${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        const detail = page.getByRole('region', { name: 'Resource details' });
        await expect(detail).toContainText('Restricted equipment');
        await expect(detail).not.toContainText('hidden-model');
        await detail.getByRole('button', { name: 'Edit resource', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await expect(dialog.getByText('Equipment knowledge', { exact: true })).toHaveCount(0);
        await expect(dialog.getByLabel('Add equipment fact')).toHaveCount(0);
        await expect(dialog.getByLabel('Knowledge for model', { exact: true })).toHaveCount(0);
        await choose(dialog.getByLabel('Name change', { exact: true }), 'Set');
        await dialog.getByLabel('Name', { exact: true }).fill(`Restricted equipment ${width}`);
        await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(dialog).toBeHidden();
      } finally {
        await page.close();
      }
    }
    await server.stop();
    server = await host(dir);
    ({ rpc } = workspaceClient(server.url));
    expect(
      (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item.fields.find(
        (f) => f.name === 'model',
      ),
    ).toEqual(before);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('equipment conflicts use exact reference identity, not display aliases or separators', async ({
  page,
}) => {
  // Reference fields are opaque. Display spelling is neither identity nor a join key.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-equipment-identity-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const created = await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Model identity review' } }],
      }),
    });
    const target = created.mutation.targets[0];
    const reference = { issuer: 'private/catalog', key: 'one-model', basis: 'v1' };
    const initial = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
    await expect(
      rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target,
          expected: initial.revision,
          kind: m.AssetKind.DEVICE,
          changes: [
            {
              name: 'model',
              value: {
                oneofKind: 'equipment',
                equipment: {
                  basis: 'Two labels of the same model',
                  assertion: {
                    oneofKind: 'alternatives',
                    alternatives: m.EquipmentAlternatives.create({
                      candidates: [
                        { value: 'Model label', reference },
                        { value: 'Model alias', reference },
                      ],
                    }),
                  },
                },
              },
            },
          ],
        }),
      }),
    ).rejects.toMatchObject({ code: 'INVALID_ARGUMENT' });
    expect(
      (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item.revision,
    ).toEqual(initial.revision);
    for (const [same, left, right] of [
      [
        true,
        { issuer: 'private/catalog', key: 'one-model', basis: 'v1' },
        { issuer: 'private/catalog', key: 'one-model', basis: 'v1' },
      ],
      [
        false,
        { issuer: 'a / b', key: 'c', basis: 'v1' },
        { issuer: 'a', key: 'b / c', basis: 'v1' },
      ],
    ] as const) {
      const current = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail
        .item;
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target,
          expected: current.revision,
          kind: m.AssetKind.DEVICE,
          changes: [
            {
              name: 'model',
              value: {
                oneofKind: 'equipment',
                equipment: {
                  basis: 'Reviewed labels and rear mounting pattern',
                  assertion: {
                    oneofKind: 'alternatives',
                    alternatives: m.EquipmentAlternatives.create({
                      candidates: [{ value: same ? 'Model label' : 'Same label', reference: left }],
                      excluded: [
                        {
                          value: same ? 'Model alias' : 'Same label',
                          reference: right,
                          reason: 'Rear pattern differs',
                          coverage: 'Rear inspected',
                        },
                      ],
                    }),
                  },
                },
              },
            },
          ],
        }),
      });
      const url = `${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`;
      if (page.url() === url) await page.reload();
      else await page.goto(url);
      const detail = page.getByRole('region', { name: 'Resource details' });
      await expect(detail).toContainText(same ? 'Model alias' : 'Same label');
      if (same) await expect(detail).toContainText('Conflicting claims require review');
      else await expect(detail).not.toContainText('Conflicting claims require review');
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('typed DNS and contact values validate on desktop and phone', async ({ page }) => {
  // Display labels and provider IDs remain opaque. Typed routes reject malformed
  // values at the server; phone inputs also explain E.164 errors before submission.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-typed-values-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await create(page, `Domain label ${width}`, 'DOMAIN');
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      let dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('DNS name change', { exact: true }), 'Set');
      await dialog.getByLabel('DNS name', { exact: true }).fill('bad domain');
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      // The server names the refused field; the form shows its answer there and stays open.
      await expect(
        dialog
          .locator('.q-field', { has: page.getByLabel('DNS name', { exact: true }) })
          .getByRole('alert'),
      ).toHaveText('Enter a valid DNS name.');
      await expect(dialog.getByLabel('DNS name', { exact: true })).toHaveValue('bad domain');
      await dialog.getByLabel('DNS name', { exact: true }).fill('münchen.de');
      await expect(dialog.getByText('Enter a valid DNS name.')).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByText('münchen.de', { exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
      dialog = page.getByRole('dialog');
      await expect(dialog.getByLabel('Assignment', { exact: true })).toHaveValue(
        'Explicit assignment',
      );
      const refusedAt = (label: string) =>
        dialog
          .locator('.q-field', { has: page.getByLabel(label, { exact: true }) })
          .getByRole('alert');
      await dialog.getByLabel('Party namespace', { exact: true }).fill('opaque namespace');
      await dialog.getByLabel('Party identity', { exact: true }).fill('team/7');
      await dialog.getByLabel('Party label', { exact: true }).fill('Operations');
      await choose(dialog.getByLabel('Contact route type', { exact: true }), 'Phone number');
      await dialog.getByLabel('Contact route', { exact: true }).fill('+123');
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await expect(refusedAt('Contact route')).toHaveText(
        'Enter a valid international E.164 number, for example +442079460018.',
      );
      await expect(
        dialog.getByRole('button', { name: 'Review assignment', exact: true }),
      ).toBeVisible();
      await dialog.getByLabel('Contact route', { exact: true }).fill('+442079460018');
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Contact route type', { exact: true }), 'Email address');
      await dialog.getByLabel('Contact route', { exact: true }).fill('bad email');
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await expect(refusedAt('Contact route')).toHaveText('Enter a valid email address.');
      await dialog.getByLabel('Contact route', { exact: true }).fill('User+tag@example.test');
      await expect(refusedAt('Contact route')).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByText('Contact: User+tag@example.test', { exact: true })).toBeVisible();
      await create(page, `Opaque account ${width}`, 'PROVIDER_ACCOUNT');
      await page.getByRole('button', { name: 'Edit account metadata', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog
        .getByLabel('Provider namespace', { exact: true })
        .fill('opaque provider namespace');
      await dialog
        .getByLabel('Provider account identity', { exact: true })
        .fill(`personal ID / ${width}`);
      await choose(
        dialog.getByLabel('Account kind', { exact: true }),
        'Human administration account',
      );
      await choose(dialog.getByLabel('Sender constraint type', { exact: true }), 'Email address');
      await dialog.getByLabel('Sender constraint', { exact: true }).fill('not email');
      await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
      await expect(refusedAt('Sender constraint')).toHaveText('Enter a valid email address.');
      await dialog.getByLabel('Sender constraint', { exact: true }).fill('User+tag@example.test');
      await choose(
        dialog.getByLabel('Provider recovery route type', { exact: true }),
        'Web address',
      );
      await dialog
        .getByLabel('Provider recovery route', { exact: true })
        .fill('https://user:password@example.test/');
      await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
      await expect(refusedAt('Provider recovery route')).toHaveText(
        'Enter an http or https address without a user name or password.',
      );
      await dialog
        .getByLabel('Provider recovery route', { exact: true })
        .fill('https://example.test/recovery');
      await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Edit account metadata', exact: true }).click();
      dialog = page.getByRole('dialog');
      await expect(dialog.getByLabel('Sender constraint type', { exact: true })).toHaveValue(
        'Email address',
      );
      await expect(dialog.getByLabel('Provider recovery route', { exact: true })).toHaveValue(
        'https://example.test/recovery',
      );
      await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('host report adoption is selective and scoped on desktop and phone', async ({ page }) => {
  // Report-local keys stay outside inventory until explicit review. Accepted
  // components remain inside their parent rather than flattening global lists.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-host-import-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      if (width === 390) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import host report', exact: true }).click();
      const dialog = page.getByRole('dialog');
      const field = (text: string) => textField('name', text);
      const hardwareKey = width === 390 ? 'constructor' : 'hardware';
      const report = m.HostReport.create({
        version: 1,
        platform: 'macos',
        sourceBasis: String(width).padEnd(64, 'a'),
        bootBasis: 'b'.repeat(64),
        observedAt: 100n,
        findings: [
          {
            key: hardwareKey,
            kind: m.AssetKind.DEVICE,
            fields: [field(`Collected host ${width}`)],
          },
          {
            key: 'installation',
            kind: m.AssetKind.SOFTWARE_INSTALLATION,
            parent: hardwareKey,
            fields: [field(`Collected OS ${width}`)],
          },
          {
            key: 'interface/en0',
            kind: m.AssetKind.INTERFACE,
            parent: 'installation',
            fields: [field(`Collected NIC ${width}`)],
            addresses: [
              {
                address: '192.0.2.7',
                prefixLength: 24,
                stability: m.AddressStability.STABLE,
                state: m.AddressState.PREFERRED,
              },
            ],
            addressesComplete: true,
          },
        ],
        coverage: [
          {
            module: 'interfaces',
            status: 'verified',
            detail: 'Synthetic current interface fixture',
          },
        ],
      });
      const buffer = Buffer.from(
        m.Request.toBinary(
          m.Request.create({
            command: { oneofKind: 'hostImport', hostImport: m.HostImport.create({ report }) },
          }),
        ),
      );
      await dialog
        .getByLabel('Host report file')
        .setInputFiles({ name: 'host.omloom', mimeType: 'application/octet-stream', buffer });
      await dialog.getByLabel('Source name', { exact: true }).fill(`Native source ${width}`);
      await expect(dialog.getByText('interfaces: verified', { exact: true })).toBeVisible();
      await dialog.getByRole('checkbox').nth(0).check();
      await dialog.getByRole('checkbox').nth(1).check();
      await dialog.getByRole('button', { name: 'Prepare host preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 2 selected resources', exact: true }),
      ).toBeVisible();
      const before = await rpc({
        oneofKind: 'query',
        query: m.Query.create({
          kinds: [m.AssetKind.DEVICE],
          search: `Collected host ${width}`,
          limit: 25,
        }),
      });
      expect(before.page.total).toBe(0n);
      await dialog
        .getByRole('button', { name: 'Accept selected observations', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      await expect(
        page.getByRole('button', { name: `Collected host ${width}`, exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole('button', { name: `Collected NIC ${width}`, exact: true }),
      ).toHaveCount(0);
      await page.getByRole('button', { name: `Collected host ${width}`, exact: true }).click();
      await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
      await expect(
        page.getByRole('button', { name: `Collected OS ${width}`, exact: true }),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('VM placement uses desktop drag and phone selection without changing guest identity or IP', async ({
  page,
}) => {
  // Real host/store/UI: record an external migration, then independently update
  // current guest addresses. No hypervisor call or migration result is mocked.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-vm-placement-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function resource(kind: AssetKind, name: string, parent?: AssetRef, extra: Field[] = []) {
      const result = await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind,
          ...(parent && { parent }),
          changes: [textField('name', name), ...extra],
        }),
      });
      return result.mutation.targets[0];
    }
    const role = textField('virtualization_role', 'VIRTUALIZATION_ROLE_HYPERVISOR');
    const chassisA = await resource(m.AssetKind.DEVICE, 'Compute chassis A');
    const chassisB = await resource(m.AssetKind.DEVICE, 'Compute chassis B');
    const a = await resource(m.AssetKind.SOFTWARE_INSTALLATION, 'Migration host A', chassisA, [
      role,
    ]);
    const b = await resource(m.AssetKind.SOFTWARE_INSTALLATION, 'Migration host B', chassisB, [
      role,
    ]);
    const vm = await resource(m.AssetKind.VIRTUAL_MACHINE, 'Retained guest');
    const os = await resource(m.AssetKind.SOFTWARE_INSTALLATION, 'Retained guest OS', vm);
    const nic = await resource(m.AssetKind.INTERFACE, 'Guest eth0', os);
    const service = await resource(m.AssetKind.SERVICE, 'Guest listener', os);
    await rpc({
      oneofKind: 'relation',
      relation: m.Relationship.create({
        relation: { from: vm, to: a, kind: m.RelationKind.RUNS_ON },
      }),
    });
    async function address(value: string, time: number) {
      await rpc({
        oneofKind: 'interfaceAddresses',
        interfaceAddresses: m.InterfaceAddresses.create({
          interface: nic,
          source: 'Guest report',
          observedAt: BigInt(time),
          complete: true,
          addresses: [
            {
              address: value,
              stability: m.AddressStability.STABLE,
              state: m.AddressState.PREFERRED,
            },
          ],
        }),
      });
    }
    await address('192.0.2.40', 50);
    const originalChildren: Received<Item>[] = [];
    for (const target of [os, nic, service])
      originalChildren.push(
        (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item,
      );
    let expectedIp = '192.0.2.40';
    for (const [width, from, to, name] of [
      [1440, a, b, 'Migration host B'],
      [390, b, a, 'Migration host A'],
    ] as const) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=3&kind=${m.AssetKind.DEVICE}&scope=${from.assetId}&scopeInc=${from.incarnation}&asset=${vm.assetId}&incarnation=${vm.incarnation}`,
      );
      await page
        .getByRole('button', { name: 'Change hypervisor after migration', exact: true })
        .click();
      const dialog = page.getByRole('dialog', { name: 'Record VM placement' });
      await expect(dialog.getByText('Current host:', { exact: false })).toBeVisible();
      // Widening the selected context is explicit, rather than a hidden search fallback.
      await dialog
        .getByRole('button', { name: 'Choose from all permitted infrastructure', exact: true })
        .click();
      const destination = dialog.getByRole('article', { name: `Destination ${name}`, exact: true });
      await expect(destination).toBeVisible();
      await expect(destination).toContainText(
        width === 1440 ? 'Compute chassis B' : 'Compute chassis A',
      );
      const before = (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page
        .revision;
      if (width === 1440)
        await dialog
          .getByRole('article', { name: 'VM to relocate', exact: true })
          .dragTo(destination);
      else await destination.getByRole('button', { name: `Choose ${name}`, exact: true }).click();
      await expect(
        dialog.getByRole('button', { name: 'Record and view VM', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Back to destinations', exact: true }).click();
      await destination.getByRole('button', { name: `Choose ${name}`, exact: true }).click();
      expect(
        (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page.revision,
      ).toBe(before);
      expect(await dialog.evaluate((el) => el.scrollWidth <= el.clientWidth)).toBe(true);
      await page.screenshot({ path: `test-results/vm-placement-${width}.png`, fullPage: true });
      await dialog.getByRole('button', { name: 'Record and view VM', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page.getByRole('heading', { name: 'Retained guest', exact: true }),
      ).toBeVisible();
      const current = (
        await rpc({
          oneofKind: 'prepareVmPlacement',
          prepareVmPlacement: m.PrepareVmPlacement.create({ vm }),
        })
      ).vmPlacementReview;
      expect(current.vm.target).toEqual(vm);
      expect(current.currentHost.target).toEqual(to);
      const addresses = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: nic }) }))
        .detail.currentAddresses;
      expect(addresses).toHaveLength(1);
      expect(addresses[0].observations[0].value.address).toBe(expectedIp);
      for (const [index, target] of [os, nic, service].entries())
        expect(
          (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item,
        ).toEqual(originalChildren[index]);
      expect(
        await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
      ).toBe(true);
      await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Retained guest', exact: true })).toBeVisible();
      if (width === 1440) {
        await address('192.0.2.41', 60);
        expectedIp = '192.0.2.41';
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('hypervisor pagination resets for edited searches on desktop and phone', async ({ page }) => {
  // A cursor belongs to the submitted query, not a later edit of its search field.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-placement-search-'));
  const server = await host(dir);
  let release = () => {};
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    const guest = await record(m.AssetKind.VIRTUAL_MACHINE, 'Pagination guest');
    for (let index = 0; index < 21; index++)
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.SOFTWARE_INSTALLATION,
          changes: [
            {
              name: 'name',
              value: {
                oneofKind: 'text',
                text: `Paginated host ${String(index).padStart(2, '0')}`,
              },
            },
            {
              name: 'virtualization_role',
              value: { oneofKind: 'text', text: 'VIRTUALIZATION_ROLE_HYPERVISOR' },
            },
          ],
        }),
      });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=3&asset=${guest.assetId}&incarnation=${guest.incarnation}`,
      );
      await page
        .getByRole('button', { name: 'Change hypervisor after migration', exact: true })
        .click();
      const dialog = page.getByRole('dialog', { name: 'Record VM placement', exact: true });
      const next = dialog.getByRole('button', { name: 'Next hypervisors', exact: true });
      const search = dialog.getByRole('searchbox', { name: 'Find hypervisor', exact: true });
      await expect(next).toBeVisible();
      await search.fill('Paginated host 20');
      await expect(next).toBeHidden();
      await dialog.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(
        dialog.getByRole('article', { name: 'Destination Paginated host 20', exact: true }),
      ).toBeVisible();
      await expect(
        dialog
          .getByRole('article')
          .filter({ has: page.getByRole('button', { name: /^Choose Paginated host/ }) }),
      ).toHaveCount(1);
      await expect(dialog.getByRole('alert')).toHaveCount(0);
      await search.fill('Paginated');
      await dialog.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(next).toBeVisible();
      await next.click();
      await expect(
        dialog.getByRole('article', { name: 'Destination Paginated host 20', exact: true }),
      ).toBeVisible();
      await expect(next).toBeHidden();
      await expect(dialog.getByRole('alert')).toHaveCount(0);
      // Delay, then forward a real request; an old response cannot resurrect its cursor.
      let held = false;
      const resumed = new Promise<void>((resolve) => {
        release = resolve;
      });
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        if (!held && sentRequest(route).command.oneofKind === 'query') {
          held = true;
          await resumed;
        }
        await route.continue();
      });
      await dialog.getByRole('button', { name: 'Search', exact: true }).click();
      await expect.poll(() => held).toBe(true);
      try {
        await search.fill('Paginated host 20');
      } finally {
        release();
      }
      // The button is enabled again once the held answer has arrived.
      await expect(dialog.getByRole('button', { name: 'Search', exact: true })).toBeEnabled();
      await expect(next).toBeHidden();
      await expect(
        dialog.getByRole('article', { name: 'Destination Paginated host 20', exact: true }),
      ).toBeVisible();
      await expect(
        dialog
          .getByRole('article')
          .filter({ has: page.getByRole('button', { name: /^Choose Paginated host/ }) }),
      ).toHaveCount(1);
      await page.unrouteAll({ behavior: 'wait' });
      await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
      await expect(dialog).toBeHidden();
    }
  } finally {
    release();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('accepted correction and exact retry survive an abrupt host exit', async ({ page }) => {
  // Process crash after acknowledgement, not a claim about device power loss.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-correction-crash-'));
  let server = await host(dir);
  try {
    const before = workspaceClient(server.url);
    let { rpc } = before;
    const targets: AssetRef[] = [];
    for (const name of ['Crash retained', 'Crash duplicate'])
      targets.push(await before.create(m.AssetKind.DEVICE, name));
    const prepared = await rpc({
      oneofKind: 'correctIdentity',
      correctIdentity: m.IdentityCorrection.create({
        decision: m.IdentityDecision.DISTINCT_INSTALLATIONS,
        mappings: [
          {
            duplicate: targets[1],
            retained: targets[0],
            fields: [{ name: 'name', useDuplicate: false }],
          },
        ],
      }),
    });
    const accepted = await rpc({
      oneofKind: 'correctIdentity',
      correctIdentity: m.IdentityCorrection.create({ preview: prepared.identityCorrection.id }),
    });
    await server.crash();
    server = await host(dir);
    ({ rpc } = workspaceClient(server.url));
    const retry = await rpc({
      oneofKind: 'correctIdentity',
      correctIdentity: m.IdentityCorrection.create({ preview: prepared.identityCorrection.id }),
    });
    expect(retry.identityCorrected).toEqual(accepted.identityCorrected);
    const alias = await rpc({
      oneofKind: 'resolveIdentity',
      resolveIdentity: m.ResolveIdentity.create({ original: targets[1] }),
    });
    expect(alias.resolvedIdentity.canonical.target).toEqual(targets[0]);
    await rpc({
      oneofKind: 'correctIdentity',
      correctIdentity: m.IdentityCorrection.create({ undo: accepted.identityCorrected.id }),
    });
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'Crash duplicate', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Crash retained', exact: true })).toBeVisible();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('reviewed identity correction keeps both boots and reverses on desktop and phone', async ({
  page,
}) => {
  // Real disk/API/UI: a hardware correction keeps separate installations and
  // their interfaces. Back preserves the reviewed draft; reversal restores it.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-correction-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const prefix = `Correction ${width}`;
      const targets: AssetRef[][] = [];
      for (const side of ['left', 'right']) {
        const report = m.HostReport.create({
          version: 1,
          platform: 'linux',
          sourceBasis: `${width}${side === 'left' ? '1' : '2'}`.padEnd(64, 'a'),
          bootBasis: 'b'.repeat(64),
          observedAt: 100n,
          findings: [
            {
              key: 'hardware',
              kind: m.AssetKind.DEVICE,
              fields: [{ name: 'name', value: { oneofKind: 'text', text: `${prefix} ${side}` } }],
              identity: [
                {
                  kind: m.HostIdentityKind.HARDWARE_UUID,
                  namespace: 'smbios/system-uuid',
                  digest: 'a'.repeat(64),
                  quality: m.HostIdentityQuality.REPORTED,
                },
              ],
            },
            {
              key: 'installation',
              parent: 'hardware',
              kind: m.AssetKind.SOFTWARE_INSTALLATION,
              fields: [{ name: 'name', value: { oneofKind: 'text', text: `Boot ${side}` } }],
            },
            {
              key: 'interface/en0',
              parent: 'installation',
              kind: m.AssetKind.INTERFACE,
              fields: [{ name: 'name', value: { oneofKind: 'text', text: 'en0' } }],
              addresses: [
                {
                  address: side === 'left' ? '192.0.2.10' : '192.0.2.11',
                  stability: m.AddressStability.STABLE,
                  state: m.AddressState.PREFERRED,
                },
              ],
              addressesComplete: true,
            },
          ],
        });
        const prepared = await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({
            source: `Boot ${side} ${width}`,
            report,
            selection: report.findings.map((v) => ({ key: v.key })),
          }),
        });
        const accepted = await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({ preview: prepared.preview.id }),
        });
        targets.push(accepted.mutation.targets);
      }
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=2&asset=${targets[0][0].assetId}&incarnation=${targets[0][0].incarnation}`,
      );
      // The card of the previous width stays, with the same button, until this one arrives.
      await expect(
        page
          .getByRole('region', { name: 'Resource details', exact: true })
          .getByRole('heading', { name: `${prefix} left`, exact: true }),
      ).toBeVisible();
      await page
        .getByRole('button', {
          name: 'Find possible duplicates in enclosing selection',
          exact: true,
        })
        .click();
      await page
        .getByRole('region', { name: 'Identity candidates', exact: true })
        .getByRole('listitem')
        .filter({ hasText: `${prefix} right` })
        .getByRole('button', { name: 'Compare with candidate', exact: true })
        .click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Plan identity correction', exact: true }).click();
      await dialog
        .getByRole('radio', { name: 'Same hardware, different OS installations', exact: true })
        .check();
      await dialog.getByRole('button', { name: 'Continue', exact: true }).click();
      await choose(
        dialog.getByRole('combobox', { name: 'Retained identity', exact: true }),
        `${prefix} left`,
      );
      await dialog
        .getByRole('button', { name: 'Keep all retained field values', exact: true })
        .click();
      await dialog.getByRole('button', { name: 'Prepare correction preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review identity correction', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Back', exact: true }).click();
      await expect(
        dialog.getByRole('combobox', { name: 'Retained identity', exact: true }),
      ).toHaveValue(`${prefix} left`);
      await dialog.getByRole('button', { name: 'Prepare correction preview', exact: true }).click();
      await dialog.getByRole('button', { name: 'Accept identity correction', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Correction applied', exact: true }),
      ).toBeVisible();
      const query = await rpc({
        oneofKind: 'query',
        query: m.Query.create({ view: m.View.HARDWARE, search: prefix, limit: 25 }),
      });
      expect(query.page.total).toBe(1n);
      for (const [index, side] of ['left', 'right'].entries()) {
        const detail = await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: targets[index][1] }),
        });
        expect(
          detail.detail.relations.some(
            (v) =>
              v.kind === m.RelationKind.CONTAINS &&
              v.from?.assetId === targets[0][0].assetId &&
              v.to?.assetId === targets[index][1].assetId,
          ),
        ).toBe(true);
        const iface = await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: targets[index][2] }),
        });
        expect(iface.detail.currentAddresses[0].observations[0].value.address).toBe(
          side === 'left' ? '192.0.2.10' : '192.0.2.11',
        );
      }
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await dialog.getByRole('button', { name: 'Reverse this correction', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Correction reversed', exact: true }),
      ).toBeVisible();
      await page.screenshot({
        path: `test-results/identity-correction-${width}.png`,
        fullPage: true,
      });
      await dialog.getByRole('button', { name: 'Close', exact: true }).click();
      const restored = await rpc({
        oneofKind: 'query',
        query: m.Query.create({ view: m.View.HARDWARE, search: prefix, limit: 25 }),
      });
      expect(restored.page.total).toBe(2n);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('duplicate installation review maps only selected layers on desktop and phone', async ({
  page,
}) => {
  // Each selected layer has its own field decision. Equal native labels keep
  // separate source bindings, and reversal restores both source namespaces.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-layer-correction-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const prefix = `Layer ${width}`;
      const targets: AssetRef[][] = [];
      for (const side of ['left', 'right']) {
        const field = (text: string) => textField('name', text);
        const report = m.HostReport.create({
          version: 1,
          platform: 'linux',
          sourceBasis: `${width}${side === 'left' ? '1' : '2'}`.padEnd(64, 'a'),
          bootBasis: 'b'.repeat(64),
          observedAt: 100n,
          findings: [
            { key: 'hardware', kind: m.AssetKind.DEVICE, fields: [field(`${prefix} ${side}`)] },
            {
              key: 'installation',
              parent: 'hardware',
              kind: m.AssetKind.SOFTWARE_INSTALLATION,
              fields: [field(`${prefix} OS ${side}`)],
            },
            {
              key: 'interface/en0',
              parent: 'installation',
              kind: m.AssetKind.INTERFACE,
              fields: [field(`${prefix} NIC ${side}`)],
              addresses: [
                {
                  address: side === 'left' ? '192.0.2.10' : '192.0.2.11',
                  stability: m.AddressStability.STABLE,
                  state: m.AddressState.PREFERRED,
                },
              ],
              addressesComplete: true,
            },
          ],
        });
        const prepared = await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({
            source: `Shared native label ${width}`,
            report,
            selection: report.findings.map((v) => ({ key: v.key })),
          }),
        });
        const accepted = await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({ preview: prepared.preview.id }),
        });
        targets.push(accepted.mutation.targets);
      }
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=2&search=${encodeURIComponent(prefix)}`);
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      for (const side of ['left', 'right'])
        await page.getByRole('checkbox', { name: `Select ${prefix} ${side}`, exact: true }).check();
      await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('button', { name: 'Plan identity correction', exact: true }).click();
      await dialog
        .getByRole('radio', {
          name: 'Duplicate records of the same hardware and installation',
          exact: true,
        })
        .check();
      await dialog.getByRole('button', { name: 'Continue', exact: true }).click();
      await choose(
        dialog.getByRole('combobox', { name: 'Retained identity', exact: true }),
        `${prefix} left`,
      );
      await dialog
        .getByRole('button', { name: 'Keep all retained field values', exact: true })
        .click();
      await dialog.getByText('Add an installation or interface mapping', { exact: true }).click();
      for (const [index, layer, name] of [
        [2, 'OS installation', 'OS'],
        [3, 'Interface', 'NIC'],
      ] as const) {
        await choose(dialog.getByRole('combobox', { name: 'Layer', exact: true }), layer);
        await dialog.getByRole('button', { name: 'Find layer resources', exact: true }).click();
        for (const [side, action] of [
          ['right', 'Use as duplicate'],
          ['left', 'Use as retained'],
        ])
          await dialog
            .locator('li')
            .filter({ hasText: `${prefix} ${name} ${side}` })
            .getByRole('button', { name: action, exact: true })
            .click();
        await dialog.getByRole('button', { name: 'Add layer mapping', exact: true }).click();
        await dialog
          .getByRole('region', { name: `Layer mapping ${index}`, exact: true })
          .getByRole('button', { name: 'Keep all retained field values', exact: true })
          .click();
      }
      // Final approval must show the actual field values and source decisions at every layer.
      await dialog
        .getByRole('region', { name: 'Layer mapping 1', exact: true })
        .getByRole('textbox')
        .first()
        .fill(`Renamed hardware ${width}`);
      await dialog.getByRole('button', { name: 'Prepare correction preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review identity correction', exact: true }),
      ).toBeVisible();
      for (const [index, suffix] of [
        [1, ''],
        [2, ' OS'],
        [3, ' NIC'],
      ]) {
        const summary = dialog.getByRole('region', {
          name: `Final layer review ${index}`,
          exact: true,
        });
        await expect(
          summary.getByText(`name: keep retained value: ${prefix}${suffix} left`, { exact: true }),
        ).toBeVisible();
        await expect(
          summary.getByText('Confirmed physical attachments: 0', { exact: true }),
        ).toBeVisible();
      }
      await expect(
        dialog.getByText(
          `Source label Shared native label ${width} becomes Renamed hardware ${width}`,
          { exact: true },
        ),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await page.screenshot({
        path: `test-results/identity-final-review-${width}.png`,
        fullPage: true,
      });
      await dialog.getByRole('button', { name: 'Accept identity correction', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Correction applied', exact: true }),
      ).toBeVisible();
      const current = await rpc({
        oneofKind: 'read',
        read: m.Read.create({ target: targets[0][2] }),
      });
      expect(current.detail.currentAddresses).toHaveLength(2);
      expect(new Set(current.detail.currentAddresses.map((v) => v.sourceId)).size).toBe(2);
      expect(
        current.detail.currentAddresses
          .flatMap((v) => v.observations.map((v) => v.value.address))
          .sort(),
      ).toEqual(['192.0.2.10', '192.0.2.11']);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await dialog.getByRole('button', { name: 'Reverse this correction', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Correction reversed', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Close', exact: true }).click();
      for (const target of targets) {
        const restored = await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: target[2] }),
        });
        expect(restored.detail.currentAddresses).toHaveLength(1);
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('identity comparison keeps two selected machines distinct on desktop and phone', async ({
  page,
}) => {
  // Equal unauthenticated hardware claims support a pair review. Opening and
  // leaving that review must not merge identities, widen scope or write state.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-identity-pair-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const prefix = `Identity pair ${width}`;
      for (const side of ['left', 'right']) {
        const report = m.HostReport.create({
          version: 1,
          platform: 'linux',
          sourceBasis: `${width}${side === 'left' ? '1' : '2'}`.padEnd(64, 'a'),
          bootBasis: 'b'.repeat(64),
          observedAt: 100n,
          findings: [
            {
              key: 'hardware',
              kind: m.AssetKind.DEVICE,
              fields: [{ name: 'name', value: { oneofKind: 'text', text: `${prefix} ${side}` } }],
              identity: [
                {
                  kind: m.HostIdentityKind.HARDWARE_UUID,
                  namespace: 'smbios/system-uuid',
                  digest: 'a'.repeat(64),
                  quality: m.HostIdentityQuality.REPORTED,
                },
              ],
            },
          ],
        });
        const prepared = await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({
            source: `${width} ${side}`,
            report,
            selection: [{ key: 'hardware' }],
          }),
        });
        expect(prepared.oneofKind).toBe('preview');
        await rpc({
          oneofKind: 'hostImport',
          hostImport: m.HostImport.create({ preview: prepared.preview.id }),
        });
      }
      const query = {
        oneofKind: 'query' as const,
        query: m.Query.create({ search: prefix, limit: 25 }),
      };
      const before = await rpc(query);
      expect(before.page.total).toBe(2n);
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=2&search=${encodeURIComponent(prefix)}`);
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      await page.getByRole('checkbox', { name: `Select ${prefix} left`, exact: true }).check();
      await page.getByRole('checkbox', { name: `Select ${prefix} right`, exact: true }).check();
      await page.getByRole('button', { name: 'Compare identity', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await expect(
        dialog.getByRole('heading', { name: `${prefix} left`, exact: true }),
      ).toBeVisible();
      await expect(
        dialog.getByRole('heading', { name: `${prefix} right`, exact: true }),
      ).toBeVisible();
      await expect(
        dialog.getByText('Some identifiers match within the same layer and namespace.', {
          exact: false,
        }),
      ).toBeVisible();
      await expect(dialog.getByText('smbios/system-uuid · reported', { exact: true })).toHaveCount(
        2,
      );
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await dialog.getByRole('button', { name: 'Back', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page.getByRole('checkbox', { name: `Select ${prefix} left`, exact: true }),
      ).toBeChecked();
      const after = await rpc(query);
      expect(after.page.total).toBe(2n);
      expect(after.page.revision).toBe(before.page.revision);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('retired scoped links open the retained identity on desktop and phone', async ({ page }) => {
  // Alias navigation replaces only its exact retired root, retaining other scope and query choices.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-scoped-alias-'));
  const server = await host(dir);
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const retained = await record(m.AssetKind.DEVICE, `Retained ${width}`);
      const retired = await record(m.AssetKind.DEVICE, `Retired ${width}`);
      const other = await record(m.AssetKind.DEVICE, `Unrelated ${width}`);
      const preview = await rpc({
        oneofKind: 'correctIdentity',
        correctIdentity: m.IdentityCorrection.create({
          decision: m.IdentityDecision.DISTINCT_INSTALLATIONS,
          mappings: [
            { duplicate: retired, retained, fields: [{ name: 'name', useDuplicate: false }] },
          ],
        }),
      });
      await rpc({
        oneofKind: 'correctIdentity',
        correctIdentity: m.IdentityCorrection.create({ preview: preview.identityCorrection.id }),
      });
      const query = new URLSearchParams({
        view: '2',
        asset: retired.assetId,
        incarnation: retired.incarnation,
        columns: 'name,description',
      });
      for (const target of [retired, other]) {
        query.append('scope', target.assetId);
        query.append('scopeInc', target.incarnation);
      }
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?${query}`);
      await page.getByRole('button', { name: 'Locate retained identity', exact: true }).click();
      await page.getByRole('button', { name: 'Open retained resource', exact: true }).click();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Retained ${width}`, exact: true }),
      ).toBeVisible();
      const route = new URLSearchParams(new URL(page.url()).hash.split('?')[1]);
      expect(route.getAll('scope')).toEqual([retained.assetId, other.assetId]);
      expect(route.getAll('scopeInc')).toEqual([retained.incarnation, other.incarnation]);
      expect(route.get('columns')).toBe('name,description');
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('host address replacement is reviewed without adopting another identity on desktop and phone', async ({
  page,
}) => {
  // The import review shows only a selected source's changes. Accepting the
  // new address reuses all three existing identities instead of creating hosts.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-address-delta-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const source = `Address source ${width}`;
      const field = (text: string) => textField('name', text);
      const address = (value: string) =>
        m.CurrentAddress.create({
          address: value,
          prefixLength: 24,
          stability: m.AddressStability.STABLE,
          state: m.AddressState.PREFERRED,
        });
      const report = m.HostReport.create({
        version: 1,
        platform: 'linux',
        sourceBasis: `${width}`.padEnd(64, 'a'),
        bootBasis: 'b'.repeat(64),
        observedAt: 100n,
        findings: [
          { key: 'hardware', kind: m.AssetKind.DEVICE, fields: [field(`Address host ${width}`)] },
          {
            key: 'installation',
            kind: m.AssetKind.SOFTWARE_INSTALLATION,
            parent: 'hardware',
            fields: [field(`Address OS ${width}`)],
          },
          {
            key: 'interface',
            kind: m.AssetKind.INTERFACE,
            parent: 'installation',
            fields: [field(`Address NIC ${width}`)],
            addresses: [address('192.0.2.7')],
            addressesComplete: true,
          },
        ],
      });
      // A stability-only update must identify the changed attribute in review.
      report.findings[2].addresses.push(
        m.CurrentAddress.create({
          address: '192.0.2.11',
          prefixLength: 24,
          state: m.AddressState.PREFERRED,
        }),
      );
      const prepared = await rpc({
        oneofKind: 'hostImport',
        hostImport: m.HostImport.create({
          source,
          report,
          selection: report.findings.map((v) => ({ key: v.key })),
        }),
      });
      const accepted = await rpc({
        oneofKind: 'hostImport',
        hostImport: m.HostImport.create({ preview: prepared.preview.id }),
      });
      report.observedAt = 200n;
      report.findings[2].addresses = [address('192.0.2.9'), address('192.0.2.11')];
      const buffer = Buffer.from(
        m.Request.toBinary(
          m.Request.create({
            command: { oneofKind: 'hostImport', hostImport: m.HostImport.create({ report }) },
          }),
        ),
      );
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      if (width === 390) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import host report', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Host report file').setInputFiles({
        name: 'address-change.omloom',
        mimeType: 'application/octet-stream',
        buffer,
      });
      await dialog.getByLabel('Source name', { exact: true }).fill(source);
      for (let i = 0; i < 3; i++) await dialog.getByRole('checkbox').nth(i).check();
      await dialog.getByRole('button', { name: 'Prepare host preview', exact: true }).click();
      await expect(
        dialog.getByText('Add 192.0.2.9/24 (stable · preferred)', { exact: true }),
      ).toBeVisible();
      await expect(
        dialog.getByText('Remove 192.0.2.7/24 (stable · preferred) from this source', {
          exact: true,
        }),
      ).toBeVisible();
      await expect(
        dialog.getByText(
          'Update 192.0.2.11/24 (unspecified · preferred) → 192.0.2.11/24 (stable · preferred)',
          { exact: true },
        ),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await dialog
        .getByRole('button', { name: 'Accept selected observations', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      const current = await rpc({
        oneofKind: 'read',
        read: m.Read.create({ target: accepted.mutation.targets[2] }),
      });
      expect(
        current.detail.currentAddresses[0].observations.map((v) => v.value.address).sort(),
      ).toEqual(['192.0.2.11', '192.0.2.9']);
      const hosts = await rpc({
        oneofKind: 'query',
        query: m.Query.create({ search: `Address host ${width}`, limit: 25 }),
      });
      expect(hosts.page.total).toBe(1n);
      expect(hosts.page.items[0].target).toEqual(accepted.mutation.targets[0]);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('execution host reports match the current VM scope on desktop and phone', async ({ page }) => {
  // Guest collection cannot invent a physical server or rename the accepted VM.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-host-vm-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      const target = await create(page, `Known VM ${width}`, 'VIRTUAL_MACHINE');
      await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
      if (width === 390) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import host report', exact: true }).click();
      const dialog = page.getByRole('dialog');
      const field = (text: string) => textField('name', text);
      const report = m.HostReport.create({
        version: 1,
        platform: 'linux',
        sourceBasis: String(width).padEnd(64, 'a'),
        bootBasis: 'b'.repeat(64),
        observedAt: 100n,
        findings: [
          { key: 'hardware', kind: m.AssetKind.UNSPECIFIED, fields: [field('Guest hostname')] },
          {
            key: 'installation',
            kind: m.AssetKind.SOFTWARE_INSTALLATION,
            parent: 'hardware',
            fields: [field(`Guest OS ${width}`)],
          },
        ],
      });
      const buffer = Buffer.from(
        m.Request.toBinary(
          m.Request.create({
            command: { oneofKind: 'hostImport', hostImport: m.HostImport.create({ report }) },
          }),
        ),
      );
      await dialog
        .getByLabel('Host report file')
        .setInputFiles({ name: 'host.omloom', mimeType: 'application/octet-stream', buffer });
      await dialog.getByLabel('Source name', { exact: true }).fill(`VM source ${width}`);
      await dialog
        .getByRole('button', { name: 'Use current device or VM scope', exact: true })
        .click();
      await expect(
        dialog.getByText(`Existing match: Known VM ${width}`, { exact: true }),
      ).toBeVisible();
      await dialog.getByRole('checkbox').nth(0).check();
      await dialog.getByRole('checkbox').nth(1).check();
      await dialog.getByRole('button', { name: 'Prepare host preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 2 selected resources', exact: true }),
      ).toBeVisible();
      await dialog
        .getByRole('button', { name: 'Accept selected observations', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      await expect(
        page.getByRole('button', { name: `Guest OS ${width}`, exact: true }),
      ).toBeVisible();
      const actual = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) });
      expect(actual.detail.item.kind).toBe(m.AssetKind.VIRTUAL_MACHINE);
      expect(textOf(actual.detail.item.fields, 'name')).toBe(`Known VM ${width}`);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('native collector file imports into the actual disk-backed UI', async ({ page }) => {
  // First adopt a subset, then all actually collected components and selected
  // network sections. Private facts live only in the test-owned directory.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-native-'));
  const server = await host(join(dir, 'database'));
  try {
    const filename = join(dir, 'host.omloom');
    await promisify(execFile)('target/debug/omloom-observe', ['--output', filename]);
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(server.url);
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await page.getByRole('button', { name: 'Import host report', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Host report file').setInputFiles(filename);
    await dialog.getByLabel('Source name', { exact: true }).fill('Native acceptance source');
    await expect(dialog.getByText('interfaces: verified', { exact: true })).toBeVisible();
    await choose(
      dialog.getByRole('combobox', { name: 'New execution host type', exact: true }),
      'Physical device',
    );
    await dialog.getByRole('checkbox').nth(0).check();
    await dialog.getByRole('checkbox').nth(1).check();
    await dialog.getByRole('button', { name: 'Prepare host preview', exact: true }).click();
    await expect(
      dialog.getByRole('heading', { name: 'Review 2 selected resources', exact: true }),
    ).toBeVisible();
    await dialog.getByRole('button', { name: 'Accept selected observations', exact: true }).click();
    await expect(dialog).toBeHidden();
    const { m, rpc } = workspaceClient(server.url);
    const response = await rpc({
      oneofKind: 'query',
      query: m.Query.create({ kinds: [m.AssetKind.DEVICE], limit: 25 }),
    });
    expect(response.page.total).toBe(1n);
    const frame = m.Request.fromBinary(new Uint8Array(await readFile(filename)));
    if (frame.command.oneofKind !== 'hostImport' || !frame.command.hostImport.report)
      throw new Error('The collector wrote no host report');
    const report = frame.command.hostImport.report;
    const open = page.getByRole('button', { name: 'Import host report', exact: true });
    if (!(await open.isVisible()))
      await page.getByRole('button', { name: 'More', exact: true }).click();
    await open.click();
    await dialog.getByLabel('Host report file').setInputFiles(filename);
    await dialog.getByLabel('Source name', { exact: true }).fill('Native acceptance source');
    for (let index = 0; index < report.findings.length; index++)
      await dialog.getByRole('checkbox').nth(index).check();
    await dialog.getByLabel('Binds of selected services', { exact: true }).check();
    await dialog.getByLabel(/Local routing table/).check();
    await dialog.getByLabel(/Application firewall settings and rules/).check();
    await dialog.getByRole('button', { name: 'Prepare host preview', exact: true }).click();
    await expect(
      dialog.getByRole('heading', {
        name: `Review ${report.findings.length} selected resources`,
        exact: true,
      }),
    ).toBeVisible();
    await dialog.getByRole('button', { name: 'Accept selected observations', exact: true }).click();
    await expect(dialog).toBeHidden();
    for (const kind of [
      m.AssetKind.INTERFACE,
      m.AssetKind.SERVICE,
      m.AssetKind.WORKLOAD,
      m.AssetKind.CONTAINER,
    ]) {
      const actual = await rpc({
        oneofKind: 'query',
        query: m.Query.create({ kinds: [kind], limit: 25 }),
      });
      expect(actual.page.total).toBe(BigInt(report.findings.filter((v) => v.kind === kind).length));
    }
    const name = (key: string) =>
      textOf(report.findings.find((v) => v.key === key)!.fields, 'name')!;
    await page.getByRole('button', { name: name('hardware'), exact: true }).click();
    await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
    await page.getByRole('button', { name: name('installation'), exact: true }).click();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: name('installation'), exact: true }),
    ).toBeVisible();
    const osURL = page.url();
    const network = page.getByRole('region', { name: 'Local network observations' });
    const sockets = network.filter({ hasText: 'Native acceptance source / sockets' });
    // On a phone every observation is a list of its values.
    if (report.binds.some((v) => v.owner))
      await expect(sockets.getByRole('list').first()).toBeVisible();
    const routes = network.filter({ hasText: 'Native acceptance source / routes' });
    await routes.getByRole('button', { name: /^Routes \(/ }).click();
    if (report.network?.routes.length) await expect(routes.getByRole('list').first()).toBeVisible();
    const firewall = network.filter({ hasText: 'Native acceptance source / application-fw' });
    await firewall.getByRole('button', { name: /^Firewall \(/ }).click();
    await expect(firewall).toContainText('Effective per-port decision: unknown');
    for (const provider of report.findings.filter(
      (v) => v.key === 'netbird' || (v.key.startsWith('docker/') && v.parent === 'installation'),
    )) {
      await page.goto(osURL);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: name('installation'), exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
      const providerName = name(provider.key);
      await page.getByLabel('Search inventory', { exact: true }).fill(providerName);
      await page.getByRole('button', { name: 'Search', exact: true }).click();
      const providerRow = page
        .getByRole('region', { name: 'Inventory', exact: true })
        .getByRole('button', { name: providerName, exact: true });
      await expect(providerRow).toBeVisible();
      await providerRow.click();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: providerName, exact: true }),
      ).toBeVisible();
      if (provider.key === 'netbird') {
        await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
        await page.getByLabel('Search inventory', { exact: true }).fill('');
        await page.getByRole('button', { name: 'Search', exact: true }).click();
        const interfaces = report.findings.filter(
          (v) => v.parent === provider.key && v.kind === m.AssetKind.INTERFACE,
        );
        expect(interfaces.length).toBeGreaterThan(0);
        await page
          .getByRole('region', { name: 'Inventory', exact: true })
          .getByRole('button', { name: name(interfaces[0].key), exact: true })
          .click();
        await expect(
          page.getByRole('region', { name: 'Current interface addresses' }),
        ).toContainText(interfaces[0].addresses[0].address);
      }
    }
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('selecting another report cannot be overwritten by a pending file read', async ({ page }) => {
  // A slow removable/network-backed file can finish after a replacement file.
  // Its pending bytes cannot replace the user's newer explicit selection.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-report-read-'));
  const server = await host(dir);
  try {
    const bytes = (name: string) =>
      Buffer.from(
        m.Request.toBinary(
          m.Request.create({
            command: {
              oneofKind: 'hostImport',
              hostImport: m.HostImport.create({
                report: m.HostReport.create({
                  version: 1,
                  platform: 'macos',
                  observedAt: 100n,
                  sourceBasis: 'a'.repeat(64),
                  bootBasis: 'b'.repeat(64),
                  findings: [
                    {
                      key: 'hardware',
                      kind: m.AssetKind.DEVICE,
                      fields: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
                    },
                  ],
                }),
              }),
            },
          }),
        ),
      );
    await page.goto(server.url);
    await page.getByRole('button', { name: 'Import host report', exact: true }).click();
    const slowRead = await page.evaluateHandle(() => {
      const original = Object.getOwnPropertyDescriptor(Blob.prototype, 'arrayBuffer')!.value as (
        this: Blob,
      ) => Promise<ArrayBuffer>;
      const { promise: gate, resolve: release } = Promise.withResolvers<void>();
      const slow = { release, pending: undefined as Promise<ArrayBuffer> | undefined };
      File.prototype.arrayBuffer = function (this: File) {
        if (this.name !== 'earlier.omloom') return original.call(this);
        return (slow.pending = gate.then(() => original.call(this)));
      };
      return slow;
    });
    const dialog = page.getByRole('dialog');
    const file = dialog.getByLabel('Host report file');
    await file.setInputFiles({
      name: 'earlier.omloom',
      mimeType: 'application/octet-stream',
      buffer: bytes('Earlier file'),
    });
    await file.setInputFiles({
      name: 'selected.omloom',
      mimeType: 'application/octet-stream',
      buffer: bytes('Selected file'),
    });
    await expect(
      dialog.getByRole('checkbox', { name: 'device: Selected file', exact: true }),
    ).toBeVisible();
    // The replaced file was really being read, and its read has ended before the check.
    expect(
      await slowRead.evaluate(async (slow) => {
        slow.release();
        return (await slow.pending)?.byteLength;
      }),
    ).toBe(bytes('Earlier file').length);
    await expect(
      dialog.getByRole('checkbox', { name: 'device: Selected file', exact: true }),
    ).toBeVisible();
    await expect(
      dialog.getByRole('checkbox', { name: 'device: Earlier file', exact: true }),
    ).toHaveCount(0);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('optional runtime definitions and workload facts work on desktop and phone', async ({
  page,
}) => {
  // Real forms and disk-backed calls preserve separate catalog, installation,
  // deployment and runtime lifetimes without inferring launch commands or owners.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-software-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=4`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      const product = await create(page, `Private product ${width}`, 'SOFTWARE_PRODUCT');
      for (const [suffix, version] of [
        ['train A', 'Vendor 1.2 (LTS)'],
        ['train B', 'r2026 / build 7'],
      ]) {
        await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
        await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Resource kind', { exact: true }), 'software release');
        await dialog.getByLabel('Name', { exact: true }).fill(`${suffix} ${width}`);
        await choose(dialog.getByLabel('Version change', { exact: true }), 'Set');
        await dialog.getByLabel('Version', { exact: true }).fill(version);
        await expect(dialog.getByLabel('Version interpretation', { exact: true })).toHaveCount(0);
        await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
        await expect(dialog).toBeHidden();
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name: `${suffix} ${width}`, exact: true }),
        ).toBeVisible();
        const target = await openedTarget(page);
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({
            relation: { from: target, to: product, kind: m.RelationKind.RELEASE_OF },
          }),
        });
      }
      await page.reload();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        'r2026 / build 7',
      );
      await expect(page.getByRole('region', { name: 'Release comparison' })).toHaveCount(0);
      const workload = await create(page, `Research workload ${width}`, 'WORKLOAD');
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      const editor = page.getByRole('dialog');
      await choose(editor.getByLabel('Deployment kind change', { exact: true }), 'Set');
      await choose(editor.getByLabel('Deployment kind', { exact: true }), 'compose');
      await choose(
        editor.getByLabel('Ordered Compose file references (one per line) change', { exact: true }),
        'Set',
      );
      await editor
        .getByLabel('Ordered Compose file references (one per line)', { exact: true })
        .fill('/project/compose.yml\n/project/local.yml');
      await editor.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(editor).toBeHidden();
      await page.reload();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        '/project/compose.yml',
      );
      await expect(
        page
          .getByRole('region', { name: 'Ownership and responsibility' })
          .locator('dt')
          .filter({ hasText: /^Claimed owner$/ })
          .locator('+ dd'),
      ).toHaveText('unknown');
      await expect(page.getByRole('button', { name: /start workload|stop workload/i })).toHaveCount(
        0,
      );
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      expect(workload.assetId).toBeTruthy();
      await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: 'Add filter', exact: true }).click();
      const filter = page.getByRole('dialog');
      await choose(filter.getByLabel('Field', { exact: true }), 'Deployment kind');
      await choose(filter.getByRole('combobox', { name: 'Equals', exact: true }), 'compose');
      await filter.getByRole('button', { name: 'Apply filter', exact: true }).click();
      await expect(filter).toBeHidden();
      const inventory = page.getByRole('region', { name: 'Inventory', exact: true });
      await expect(
        inventory.getByRole('button', { name: `Research workload ${width}`, exact: true }),
      ).toBeVisible();
      await expect(
        inventory.getByRole('button', { name: `Private product ${width}`, exact: true }),
      ).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('runtime context creates workloads and their containers without flattening the inventory', async ({
  page,
}) => {
  // A runtime lists deployments, then each deployment lists its owned instances.
  // Runtime identity links do not pull all instances into the enclosing list.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-runtime-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const runtime = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.SOFTWARE_INSTALLATION,
            changes: [
              { name: 'name', value: { oneofKind: 'text', text: `Runtime ${width}` } },
              {
                name: 'installation_kind',
                value: { oneofKind: 'text', text: 'INSTALLATION_KIND_CONTAINER_RUNTIME' },
              },
            ],
          }),
        })
      ).mutation.targets[0];
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=4&scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`,
      );
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      let editor = page.getByRole('dialog');
      const kinds = await openOptions(editor.getByLabel('Resource kind', { exact: true }));
      await expect(kinds.getByRole('option', { name: 'workload', exact: true })).toBeVisible();
      await expect(kinds.getByRole('option', { name: 'device', exact: true })).toHaveCount(0);
      await expect(kinds.getByRole('option', { name: 'port', exact: true })).toHaveCount(0);
      await kinds.getByRole('option', { name: 'workload', exact: true }).click();
      await editor.getByLabel('Name', { exact: true }).fill(`Deployment ${width}`);
      await editor.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(editor).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Deployment ${width}`, exact: true }),
      ).toBeVisible();
      const deployment = await openedTarget(page);
      const current = await rpc({ oneofKind: 'read', read: m.Read.create({ target: deployment }) });
      await rpc({
        oneofKind: 'responsibility',
        responsibility: m.Responsibility.create({
          target: deployment,
          expected: current.detail.item.revision,
          action: m.ResponsibilityAction.APPLY,
          changes: [
            {
              facet: m.ResponsibilityFacet.CLAIMED_OWNER,
              mode: m.AssignmentMode.EXPLICIT,
              party: {
                issuer: 'fixture.company',
                subject: `team-${width}`,
                name: `Team ${width}`,
                kind: m.PartyKind.TEAM,
              },
            },
          ],
        }),
      });
      await page.reload();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Deployment ${width}`, exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).first().click();
      editor = page.getByRole('dialog');
      await choose(editor.getByLabel('Resource kind', { exact: true }), 'container');
      await editor.getByLabel('Name', { exact: true }).fill(`Instance ${width}`);
      await choose(editor.getByLabel('Runtime-local container ID change', { exact: true }), 'Set');
      await editor
        .getByLabel('Runtime-local container ID', { exact: true })
        .fill(`container-${width}`);
      await choose(editor.getByLabel('Runtime lifetime evidence change', { exact: true }), 'Set');
      await editor
        .getByLabel('Runtime lifetime evidence', { exact: true })
        .fill(`creation-${width}`);
      await editor.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(editor).toBeHidden();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        `container-${width}`,
      );
      const inheritedOwner = page
        .getByRole('region', { name: 'Ownership and responsibility' })
        .locator('dt')
        .filter({ hasText: /^Claimed owner$/ })
        .locator('+ dd');
      await expect(inheritedOwner).toContainText(`Team ${width}`);
      await expect(inheritedOwner).toContainText('inherited');
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: await openedTarget(page), to: runtime, kind: m.RelationKind.RUNS_ON },
        }),
      });
      await page.goto(
        `${server.url}/#/?view=4&scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`,
      );
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      const inventory = page.getByRole('region', { name: 'Inventory', exact: true });
      await expect(
        inventory.getByRole('button', { name: `Deployment ${width}`, exact: true }),
      ).toBeVisible();
      await expect(
        inventory.getByRole('button', { name: `Instance ${width}`, exact: true }),
      ).toHaveCount(0);
      await page
        .getByRole('navigation', { name: 'Resource categories' })
        .getByRole('button', { name: 'Workloads', exact: true })
        .click();
      await inventory
        .getByRole('button', { name: `Show resources owned by Team ${width}`, exact: true })
        .click();
      await expect(
        inventory.getByRole('button', { name: `Deployment ${width}`, exact: true }),
      ).toBeVisible();
      expect(
        JSON.parse(
          new URLSearchParams(new URL(page.url()).hash.split('?')[1]).get('responsibility')!,
        ),
      ).toMatchObject({ subject: `team-${width}` });
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('responsibility editing, inherited components and typed import work on desktop and phone', async ({
  page,
}) => {
  // A real component inherits its accepted source; an explicit stop survives parent edits and reload.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-responsibility-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      const parent = await create(page, `Server ${width}`);
      const panel = page.getByRole('region', { name: 'Ownership and responsibility' });
      await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
      let dialog = page.getByRole('dialog');
      await dialog.getByLabel('Party namespace', { exact: true }).fill('company.example');
      await dialog.getByLabel('Party identity', { exact: true }).fill('devops');
      await dialog.getByLabel('Party label', { exact: true }).fill('DevOps');
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await expect(dialog.getByRole('heading', { name: 'Review effective result' })).toBeVisible();
      await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(panel.getByText('DevOps', { exact: true })).toBeVisible();
      const child = (
        await rpc(
          {
            oneofKind: 'write',
            write: m.Write.create({
              kind: m.AssetKind.INTERFACE,
              parent,
              changes: [{ name: 'name', value: { oneofKind: 'text', text: `NIC ${width}` } }],
            }),
          },
          parent,
        )
      ).mutation.targets[0];
      await page.goto(
        `${server.url}/#/?view=1&asset=${child.assetId}&incarnation=${child.incarnation}`,
      );
      await expect(panel.getByText('DevOps', { exact: true })).toBeVisible();
      await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Assignment', { exact: true }),
        'Unassigned, stop inheritance',
      );
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
      await expect(dialog).toBeHidden();
      const current = (
        await rpc({ oneofKind: 'read', read: m.Read.create({ target: parent }) }, parent)
      ).detail.item;
      await rpc(
        {
          oneofKind: 'responsibility',
          responsibility: m.Responsibility.create({
            target: parent,
            expected: current.revision,
            action: m.ResponsibilityAction.APPLY,
            changes: [
              m.ResponsibilityAssignment.create({
                facet: m.ResponsibilityFacet.CLAIMED_OWNER,
                mode: m.AssignmentMode.EXPLICIT,
                party: m.PartyRef.create({
                  issuer: 'company.example',
                  subject: 'another',
                  kind: m.PartyKind.TEAM,
                  name: 'Another team',
                }),
              }),
            ],
          }),
        },
        parent,
      );
      await page.reload();
      await expect(panel.getByText('unassigned', { exact: true })).toBeVisible();
      await expect(panel.getByText('Another team', { exact: true })).toHaveCount(0);
      const state = (
        await rpc(
          {
            oneofKind: 'responsibility',
            responsibility: m.Responsibility.create({
              target: child,
              action: m.ResponsibilityAction.READ,
            }),
          },
          child,
        )
      ).responsibility;
      const transfer = m.ResponsibilityTransfer.create({
        entries: [
          m.Responsibility.create({
            target: child,
            expected: state.item.revision,
            action: m.ResponsibilityAction.APPLY,
            changes: [
              m.ResponsibilityAssignment.create({
                facet: m.ResponsibilityFacet.CLAIMED_OWNER,
                mode: m.AssignmentMode.EXPLICIT,
                party: m.PartyRef.create({
                  issuer: 'company.example',
                  subject: 'developer-a',
                  kind: m.PartyKind.TEAM,
                  name: 'Developer A',
                }),
              }),
            ],
          }),
        ],
      });
      await page.getByRole('button', { name: 'Import responsibility', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog
        .getByLabel('Typed JSON import', { exact: true })
        .fill(JSON.stringify(m.ResponsibilityTransfer.toJson(transfer)));
      await dialog.getByRole('button', { name: 'Review import', exact: true }).click();
      await expect(
        dialog.getByText('1 resources validated. No changes have been saved.', { exact: true }),
      ).toBeVisible();
      const bounds = await dialog.boundingBox();
      expect(bounds!.width).toBeLessThanOrEqual(width);
      await dialog.getByRole('button', { name: 'Apply import', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(panel.getByText('Developer A', { exact: true })).toBeVisible();
      await page.goto(`${server.url}/#/?view=1`);
      await page.getByRole('button', { name: 'Add filter', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Filter by effective responsibility', { exact: true }).check();
      await choose(dialog.getByLabel('Responsibility facet', { exact: true }), 'Claimed owner');
      await dialog.getByLabel('Party namespace', { exact: true }).fill('company.example');
      await dialog.getByLabel('Party identity', { exact: true }).fill('developer-a');
      await dialog.getByRole('button', { name: 'Apply filter', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page.getByRole('region', { name: 'Inventory' }).getByText(`NIC ${width}`, { exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Save view', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(`Owned NIC ${width}`);
      await dialog.getByRole('button', { name: 'Save personal view', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Remove responsibility filter', exact: true }).click();
      await openSavedView(page, `Owned NIC ${width}`);
      await expect(
        page.getByRole('button', { name: 'Remove responsibility filter', exact: true }),
      ).toBeVisible();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('personal registrar owner requests retain exact changes without claiming provider success', async ({
  page,
}) => {
  // Metadata, bindings, approval and an owner assertion traverse the real API and durable store.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-owner-request-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await create(page, `Company domain ${width}`, 'DOMAIN');
      await create(page, `Founder registrar ${width}`, 'PROVIDER_ACCOUNT');
      await page.getByRole('button', { name: 'Edit account metadata', exact: true }).click();
      let dialog = page.getByRole('dialog');
      await dialog.getByLabel('Provider namespace', { exact: true }).fill('registrar.example');
      await dialog
        .getByLabel('Provider account identity', { exact: true })
        .fill(`personal-${width}`);
      await choose(
        dialog.getByLabel('Account kind', { exact: true }),
        'Human administration account',
      );
      await choose(dialog.getByLabel('Provider delegation', { exact: true }), 'Owner action only');
      await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Bind selected resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Find resource', { exact: true }).fill(`Company domain ${width}`);
      await dialog.getByRole('button', { name: 'Find resources', exact: true }).click();
      await dialog.getByRole('radio', { name: new RegExp(`Company domain ${width}`) }).click();
      await dialog.getByRole('button', { name: 'Review binding', exact: true }).click();
      dialog = page.getByRole('dialog', { name: 'Review account binding', exact: true });
      await expect(
        dialog.getByRole('region', { name: 'Selected relationship context' }),
      ).toContainText(`Company domain ${width}`);
      await expect(
        dialog.getByRole('region', { name: 'Selected relationship context' }),
      ).toContainText(`Founder registrar ${width}`);
      await dialog.getByRole('button', { name: 'Save binding', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Edit account controller', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Party kind', { exact: true }), 'Individual');
      await dialog.getByLabel('Party namespace', { exact: true }).fill('people.example');
      await dialog.getByLabel('Party identity', { exact: true }).fill('founder');
      await dialog.getByLabel('Party label', { exact: true }).fill('Founder');
      await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
      await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Ownership and responsibility' })
          .getByText('Founder', { exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Share account view', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(`Registrar reference ${width}`);
      await dialog.getByLabel('operations', { exact: true }).check();
      await dialog.getByRole('button', { name: 'Preview publication', exact: true }).click();
      await expect(
        dialog.getByText("Data remains restricted by each reader's rights.", { exact: false }),
      ).toBeVisible();
      await dialog
        .getByRole('button', { name: 'Publish reviewed definition', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await openSavedView(page, `Registrar reference ${width}`, '♧');
      await page.getByRole('button', { name: 'Other manual owner action', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Managed resource', { exact: true }),
        `Company domain ${width}`,
      );
      await dialog.getByLabel('Requested action', { exact: true }).fill('set-description');
      await dialog
        .getByLabel('Proposed value', { exact: true })
        .fill(`Company-managed domain ${width}`);
      await dialog
        .getByLabel('Request deadline', { exact: true })
        .fill(new Date(Date.now() + 86400000).toISOString().slice(0, 16));
      await dialog.getByRole('button', { name: 'Save owner request', exact: true }).click();
      dialog = page.getByRole('dialog', { name: 'Owner action request', exact: true });
      await expect(
        dialog.getByText(`Company-managed domain ${width}`, { exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Approve requested change', exact: true }).click();
      await expect(
        dialog.getByText('Approved; waiting for the account owner.', { exact: true }),
      ).toBeVisible();
      await choose(dialog.getByLabel('Owner-reported outcome', { exact: true }), 'Confirmed');
      await dialog.getByRole('button', { name: 'Record owner report', exact: true }).click();
      await expect(
        dialog.getByText(
          'Owner-reported result. Independent provider verification is still required.',
          { exact: true },
        ),
      ).toBeVisible();
      expect((await dialog.boundingBox())!.width).toBeLessThanOrEqual(width);
      await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
      await page.reload();
      await page
        .getByRole('button', {
          name: `Company domain ${width} · Needs independent verification`,
          exact: true,
        })
        .click();
      await expect(
        page.getByRole('dialog').getByText(`Company-managed domain ${width}`, { exact: true }),
      ).toBeVisible();
      await page
        .getByRole('dialog')
        .getByRole('button', { name: 'Close dialog', exact: true })
        .click();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('partial account metadata cannot be cleared by a write-only replacement form', async ({
  page,
}) => {
  // Hidden metadata is absent from replies, so a whole-record editor must not turn it into a clear.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-account-fields-'));
  let server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const account = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.PROVIDER_ACCOUNT,
          changes: [
            { name: 'name', value: { oneofKind: 'text', text: 'Partially disclosed account' } },
          ],
        }),
      })
    ).mutation.targets[0];
    const binding = account.assetId;
    await rpc(
      {
        oneofKind: 'externalAccount',
        externalAccount: m.ExternalAccount.create({
          target: account,
          expected: 1n,
          metadata: {
            issuer: 'provider.example',
            subject: 'selected-account',
            kind: m.ExternalAccountKind.ADMINISTRATION,
            delegation: m.AccountDelegation.OWNER_ONLY,
            credentialBindingId: binding,
          },
        }),
      },
      account,
    );
    await server.stop();
    const grants = join(dir, 'grants.json');
    await writeFile(
      grants,
      JSON.stringify([
        {
          selection: { scope: 'all' },
          read: {
            mode: 'selected',
            fields: [
              'name',
              'issuer',
              'subject',
              'account_kind',
              'delegation',
              'login',
              'sender',
              'recovery_route',
              'account.bindings',
              'account.requests',
            ],
          },
          write: { mode: 'all' },
          writable: true,
        },
      ]),
    );
    server = await host(dir, 'operator', grants);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=0&asset=${account.assetId}&incarnation=${account.incarnation}`,
      );
      const panel = page.getByRole('region', { name: 'External account', exact: true });
      await expect(panel.getByText('provider.example', { exact: true })).toBeVisible();
      await expect(
        panel.getByRole('button', { name: 'Edit account metadata', exact: true }),
      ).toHaveCount(0);
      await expect(panel).not.toContainText(binding);
    }
    await server.stop();
    server = await host(dir);
    const full = workspaceClient(server.url);
    const saved = (
      await full.rpc(
        {
          oneofKind: 'externalAccount',
          externalAccount: full.m.ExternalAccount.create({ target: account }),
        },
        account,
      )
    ).externalAccount;
    expect(saved.metadata.credentialBindingId).toBe(binding);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('hidden responsibility contacts cannot be cleared through the replacement form', async ({
  page,
}) => {
  // Contact write permission is independent of disclosure; absence in a reply is not an empty value.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-contact-fields-'));
  let server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const target = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Restricted contact' } }],
        }),
      })
    ).mutation.targets[0];
    await rpc(
      {
        oneofKind: 'responsibility',
        responsibility: m.Responsibility.create({
          target,
          expected: 1n,
          action: m.ResponsibilityAction.APPLY,
          changes: [
            {
              facet: m.ResponsibilityFacet.CLAIMED_OWNER,
              mode: m.AssignmentMode.EXPLICIT,
              party: {
                issuer: 'company.example',
                subject: 'devops',
                kind: m.PartyKind.TEAM,
                name: 'DevOps',
              },
              contact: 'mailto:private@example.test',
            },
          ],
        }),
      },
      target,
    );
    await server.stop();
    const grants = join(dir, 'grants.json');
    await writeFile(
      grants,
      JSON.stringify([
        {
          selection: { scope: 'all' },
          read: { mode: 'selected', fields: ['name', 'relations', 'claimed_owner'] },
          write: { mode: 'all' },
          writable: true,
        },
      ]),
    );
    server = await host(dir, 'operator', grants);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
      const panel = page.getByRole('region', { name: 'Ownership and responsibility' });
      await expect(panel.getByText('DevOps', { exact: true })).toBeVisible();
      await expect(
        panel.getByRole('button', { name: 'Edit claimed owner', exact: true }),
      ).toHaveCount(0);
      await expect(panel).not.toContainText('private@example.test');
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('leaving hypervisor through another resource kind discards its role', async ({ page }) => {
  // A hidden draft role must not make a subsequently selected ordinary installation a hypervisor.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-kind-roundtrip-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=0`);
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      const kind = dialog.getByLabel('Resource kind', { exact: true });
      await choose(kind, 'Hypervisor (OS installation)');
      await choose(kind, 'device');
      await choose(kind, 'software installation');
      await expect(dialog.getByLabel('Virtualization role', { exact: true })).toHaveValue(
        'Unknown',
      );
      await dialog.getByLabel('Name', { exact: true }).fill(`Ordinary installation ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Ordinary installation ${width}`, exact: true }),
      ).toBeVisible();
      const target = await openedTarget(page);
      const saved = await rpc({ oneofKind: 'read', read: m.Read.create({ target }) }, target);
      expect(saved.detail.item.fields.some((f) => f.name === 'virtualization_role')).toBe(false);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('a VLAN tag requires an initial IP before a creation request is sent', async ({ page }) => {
  // Invalid local address rows must be explained before mutation, with the draft available for correction.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-vlan-only-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    let mutations = 0;
    page.on('request', (request) => {
      if (!request.url().includes('/omloom.workspace.v1.Workspace/')) return;
      if (!request.postDataBuffer()) return;
      const { command } = sentRequest(request);
      if (command.oneofKind === 'create' || command.oneofKind === 'write') mutations++;
    });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=2`);
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(`Address draft ${width}`);
      await dialog.getByLabel('VLAN tag 1', { exact: true }).fill('42');
      const before = (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page
        .revision;
      const sent = mutations;
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog.getByRole('alert')).toHaveText(
        'Enter an IP address when specifying a VLAN tag',
      );
      expect(mutations).toBe(sent);
      expect(
        (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page.revision,
      ).toBe(before);
      await expect(dialog.getByLabel('VLAN tag 1', { exact: true })).toHaveValue('42');
      await dialog.getByLabel('IP address 1', { exact: true }).fill('192.0.2.10');
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      expect(mutations).toBe(sent + 1);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Address draft ${width}`, exact: true }),
      ).toBeVisible();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('relationship review excludes ineligible hypervisors but permits removing their placements', async ({
  page,
}) => {
  // New placement qualification must not strand an existing placement when the host role changes.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-role-connections-'));
  const server = await host(dir);
  try {
    const { rpc, create: make } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const host = await make(m.AssetKind.SOFTWARE_INSTALLATION, `OS ${width}`);
      const guest = await make(m.AssetKind.VIRTUAL_MACHINE, `Guest ${width}`);
      await page.setViewportSize({ width, height: 900 });
      const address = `${server.url}/#/?view=3&asset=${guest.assetId}&incarnation=${guest.incarnation}`;
      await page.goto(address);
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog
        .getByRole('button', { name: 'Choose connection endpoints', exact: true })
        .click();
      await choose(
        dialog.getByLabel('Other endpoint', { exact: true }),
        `OS ${width} · software installation`,
      );
      await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
      await expect(dialog.getByLabel('Relationship', { exact: true })).toHaveValue('');
      expect(await optionTexts(dialog.getByLabel('Relationship', { exact: true }))).toEqual([
        'contains',
      ]);
      await dialog.getByRole('button', { name: 'Return to resource', exact: true }).click();
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target: host,
          kind: m.AssetKind.SOFTWARE_INSTALLATION,
          expected: 1n,
          changes: [
            {
              name: 'virtualization_role',
              value: { oneofKind: 'text', text: 'VIRTUALIZATION_ROLE_HYPERVISOR' },
            },
          ],
        }),
      });
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: guest, to: host, kind: m.RelationKind.RUNS_ON },
        }),
      });
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target: host,
          kind: m.AssetKind.SOFTWARE_INSTALLATION,
          expected: 2n,
          changes: [
            {
              name: 'virtualization_role',
              value: { oneofKind: 'text', text: 'VIRTUALIZATION_ROLE_NOT_HYPERVISOR' },
            },
          ],
        }),
      });
      await page.reload();
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      await dialog
        .getByRole('button', { name: 'Review existing connections', exact: true })
        .click();
      await dialog.getByRole('button', { name: 'Review removal', exact: true }).click();
      await expect(
        dialog.getByRole('button', { name: 'Remove reviewed relationship', exact: true }),
      ).toBeEnabled();
      await dialog
        .getByRole('button', { name: 'Remove reviewed relationship', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      const remaining = await rpc({ oneofKind: 'read', read: m.Read.create({ target: guest }) });
      expect(remaining.detail.relations).toHaveLength(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('a VM cannot run on its own installation through the relationship editor', async ({
  page,
}) => {
  // Rejecting the cycle must leave the containment edge and discoverable root intact.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-cycle-review-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const guest = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.VIRTUAL_MACHINE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `Cycle guest ${width}` } }],
          }),
        })
      ).mutation.targets[0];
      await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.SOFTWARE_INSTALLATION,
            parent: guest,
            changes: [
              textField('name', `Nested hypervisor ${width}`),
              textField('virtualization_role', 'VIRTUALIZATION_ROLE_HYPERVISOR'),
            ],
          }),
        },
        guest,
      );
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=3&asset=${guest.assetId}&incarnation=${guest.incarnation}`,
      );
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog
        .getByRole('button', { name: 'Choose connection endpoints', exact: true })
        .click();
      await choose(
        dialog.getByLabel('Other endpoint', { exact: true }),
        `Nested hypervisor ${width} · software installation`,
      );
      await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
      // Without a chosen meaning nothing is sent, and the field says what is missing.
      await dialog.getByRole('button', { name: 'Add relationship', exact: true }).click();
      await expect(dialog.getByRole('alert')).toHaveText('Choose a value.');
      await choose(dialog.getByLabel('Relationship', { exact: true }), 'runs on');
      const before = (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page
        .revision;
      await dialog.getByRole('button', { name: 'Add relationship', exact: true }).click();
      await expect(dialog.getByRole('alert')).toHaveText(
        'Check the selected types, fields and required values.',
      );
      expect(
        (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page.revision,
      ).toBe(before);
      const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: guest }) }))
        .detail;
      expect(detail.relations.map((r) => r.kind)).toEqual([m.RelationKind.CONTAINS]);
      const roots = (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ view: m.View.VIRTUALIZATION, levelOnly: true, limit: 100 }),
        })
      ).page;
      expect(roots.items.some((i) => i.target.assetId === guest.assetId)).toBe(true);
      await dialog.getByRole('button', { name: 'Return to resource', exact: true }).click();
      await expect(dialog).toBeHidden();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('placement defaults to unknown and description is editable immediately', async ({ page }) => {
  // Optional placement must not block creation or force a separate field-enable action.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-create-inputs-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=3`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Resource kind', { exact: true }),
        'Hypervisor (OS installation)',
      );
      await expect(
        dialog.getByRole('combobox', { name: 'Find server', exact: true }),
      ).toHaveAttribute('placeholder', 'Unknown');
      await expect(dialog.getByLabel('Description', { exact: true })).toBeEnabled();
      await dialog.getByLabel('Description', { exact: true }).fill('Direct description input');
      await dialog.getByLabel('Name', { exact: true }).fill(`Unknown placement ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      const detail = page.getByRole('region', { name: 'Resource details' });
      await expect(
        detail.getByRole('heading', { name: `Unknown placement ${width}`, exact: true }),
      ).toBeVisible();
      await expect(detail).toContainText('Direct description input');
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('observation previews remain read only and reviewed interface addresses save atomically', async ({
  page,
}) => {
  // The protocol fixture exercises the real observer, draft review and disk store together.
  const provider = createServer((request, response) => {
    const responses: Record<string, unknown> = {
      '/api2/json/version': { version: '9.2.21' },
      '/api2/json/nodes': [{ node: 'Observed node' }],
      '/api2/json/nodes/Observed%20node/status': {
        cpuinfo: { model: 'Test CPU' },
        memory: { total: 17179869184 },
      },
      '/api2/json/nodes/Observed%20node/network': [
        { iface: 'vmbr0', cidr: '192.0.2.10/24', cidr6: '2001:db8::10/64', 'vlan-id': 42 },
      ],
    };
    response.setHeader('Content-Type', 'application/json');
    response.end(JSON.stringify({ data: responses[request.url ?? ''] }));
  });
  await new Promise<void>((resolve) => provider.listen(0, '127.0.0.1', resolve));
  const endpoint = `http://127.0.0.1:${(provider.address() as AddressInfo).port}`;
  const dir = await mkdtemp(join(tmpdir(), 'omloom-observe-review-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=3`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      const before = (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page
        .revision;
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Resource kind', { exact: true }),
        'Hypervisor (OS installation)',
      );
      await dialog.getByLabel('Name', { exact: true }).fill(`Reviewed node ${width}`);
      await dialog.getByLabel('API endpoint', { exact: true }).fill(endpoint);
      await dialog.getByText('Optional one-time credentials', { exact: true }).click();
      await choose(dialog.getByLabel('Authentication', { exact: true }), 'API token');
      await dialog.getByLabel('Token ID', { exact: true }).fill('test@pve!reader');
      await dialog.getByLabel('Token secret', { exact: true }).fill('test-secret');
      await dialog.getByRole('button', { name: 'Observe', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review observed values', exact: true }),
      ).toBeVisible();
      await expect(dialog.getByLabel('Token secret', { exact: true })).toHaveValue('');
      await expect(dialog.getByLabel('Token ID', { exact: true })).toHaveValue('');
      expect(
        (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page.revision,
      ).toEqual(before);
      await dialog.getByRole('button', { name: 'Use selected values', exact: true }).click();
      await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue(
        `Reviewed node ${width}`,
      );
      await expect(dialog.getByLabel('IP address 1', { exact: true })).toHaveValue('192.0.2.10/24');
      await dialog.getByLabel('IP address 1', { exact: true }).fill('192.0.2.10');
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Reviewed node ${width}`, exact: true }),
      ).toBeVisible();
      const parent = await openedTarget(page);
      const local = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: parent }) }))
        .detail.related;
      expect(local).toHaveLength(1);
      expect(local[0].kind).toBe(m.AssetKind.INTERFACE);
      const interfaceDetail = (
        await rpc({ oneofKind: 'read', read: m.Read.create({ target: local[0].target }) })
      ).detail;
      const addresses = interfaceDetail.related.filter(
        (item) => item.kind === m.AssetKind.ADDRESS_REFERENCE,
      );
      expect(addresses).toHaveLength(2);
      const ipv4 = addresses.find((item) => textOf(item.fields, 'name') === '192.0.2.10')!;
      const fields = (
        await rpc({ oneofKind: 'read', read: m.Read.create({ target: ipv4.target }) })
      ).detail.item.fields;
      expect(fields.some((field) => field.name === 'prefix_length')).toBe(false);
      expect(fields.find((field) => field.name === 'vlan_tag')?.value).toEqual({
        oneofKind: 'integer',
        integer: 42n,
      });
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
    await new Promise((resolve) => provider.close(resolve));
  }
});

test('Enter in observation credentials never saves the resource on desktop and phone', async ({
  page,
}) => {
  // Credential Enter must run the read-only observer and leave inventory unchanged until review/save.
  const provider = createServer((request, response) => {
    const responses: Record<string, unknown> = {
      '/api2/json/access/ticket': { ticket: 'test-ticket' },
      '/api2/json/version': { version: '9.2.21' },
      '/api2/json/nodes': [{ node: 'Credential node' }],
      '/api2/json/nodes/Credential%20node/status': {},
      '/api2/json/nodes/Credential%20node/network': [],
    };
    response.setHeader('Content-Type', 'application/json');
    response.end(JSON.stringify({ data: responses[request.url ?? ''] }));
  });
  await new Promise<void>((resolve) => provider.listen(0, '127.0.0.1', resolve));
  const endpoint = `http://127.0.0.1:${(provider.address() as AddressInfo).port}`;
  const dir = await mkdtemp(join(tmpdir(), 'omloom-observe-enter-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const before = (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page
      .revision;
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const [method, field] of [
        ['login', 'User name'],
        ['login', 'Password'],
        ['token', 'Token ID'],
        ['token', 'Token secret'],
      ]) {
        await test.step(`${field} at ${width}px`, async () => {
          await page.goto(`${server.url}/#/?view=${m.View.VIRTUALIZATION}`);
          await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
          const dialog = page.getByRole('dialog');
          await choose(
            dialog.getByLabel('Resource kind', { exact: true }),
            'Hypervisor (OS installation)',
          );
          await dialog.getByLabel('Name', { exact: true }).fill('Unsaved credential draft');
          await dialog.getByLabel('API endpoint', { exact: true }).fill(endpoint);
          await dialog.getByText('Optional one-time credentials', { exact: true }).click();
          await choose(
            dialog.getByLabel('Authentication', { exact: true }),
            method === 'login' ? 'Login and password' : 'API token',
          );
          const labels =
            method === 'login' ? ['User name', 'Password'] : ['Token ID', 'Token secret'];
          await dialog
            .getByLabel(labels[0], { exact: true })
            .fill(method === 'login' ? 'root' : 'test@pve!reader');
          await dialog.getByLabel(labels[1], { exact: true }).fill('test-secret');
          await dialog.getByLabel(field, { exact: true }).press('Enter');
          await expect(
            dialog.getByRole('heading', { name: 'Review observed values', exact: true }),
          ).toBeVisible();
          await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue(
            'Unsaved credential draft',
          );
          for (const label of labels)
            await expect(dialog.getByLabel(label, { exact: true })).toHaveValue('');
          expect(
            (await rpc({ oneofKind: 'query', query: m.Query.create({ limit: 1 }) })).page.revision,
          ).toEqual(before);
          await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
          await expect(dialog).toBeHidden();
        });
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
    await new Promise((resolve) => provider.close(resolve));
  }
});

test('description edits persist for every resource kind on desktop and phone', async ({ page }) => {
  // Direct typing must leave Preserve automatically for every shared editor consumer.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-description-kinds-'));
  const server = await host(dir);
  try {
    const { rpc, create: record } = workspaceClient(server.url);
    const targets = new Map<AssetKind, AssetRef>();
    const object = (kind: AssetKind) => record(kind, `Description ${m.AssetKind[kind]}`);
    for (const kind of Object.values(m.AssetKind)
      .filter((value) => typeof value === 'number')
      .filter((value) => value !== m.AssetKind.UNSPECIFIED)) {
      if (
        [
          m.AssetKind.IP_ADDRESS,
          m.AssetKind.PREFIX,
          m.AssetKind.VLAN,
          m.AssetKind.ADDRESS_GROUP,
          m.AssetKind.ADDRESS_REFERENCE,
          m.AssetKind.PHYSICAL_POSITION,
        ].includes(kind)
      )
        continue;
      targets.set(kind, await object(kind));
    }
    // Structural positions are created through their actual owner, not as unscoped assets.
    const position = await rpc({
      oneofKind: 'physical',
      physical: m.Physical.create({
        action: {
          oneofKind: 'position',
          position: {
            owner: targets.get(m.AssetKind.DEVICE)!,
            structuralKey: 'description/slot',
            name: 'Description structural position',
            componentKind: m.PhysicalComponentKind.UNSPECIFIED,
          },
        },
      }),
    });
    targets.set(m.AssetKind.PHYSICAL_POSITION, position.physical.positions[0].target);
    for (const kind of [m.AssetKind.IP_ADDRESS, m.AssetKind.PREFIX, m.AssetKind.VLAN]) {
      const allocation =
        kind === m.AssetKind.VLAN
          ? {
              link: targets.get(m.AssetKind.L2_DOMAIN)!,
              vlanId: 42,
              sharing: m.SharedUse.EXCLUSIVE,
            }
          : {
              cidr: kind === m.AssetKind.PREFIX ? '192.0.2.0/24' : '192.0.2.10/32',
              addressSpace: targets.get(m.AssetKind.ADDRESS_SPACE)!,
              sharing: m.SharedUse.EXCLUSIVE,
            };
      targets.set(
        kind,
        (
          await rpc({
            oneofKind: 'network',
            network: m.Network.create({
              kind,
              name: `Description ${m.AssetKind[kind]}`,
              ...allocation,
            }),
          })
        ).mutation.targets[0],
      );
    }
    targets.set(
      m.AssetKind.ADDRESS_REFERENCE,
      (await rpc({ oneofKind: 'address', address: m.Address.create({ address: '198.51.100.10' }) }))
        .mutation.targets[0],
    );
    const grouped = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Grouped IP',
          cidr: '192.0.2.20/32',
          addressSpace: targets.get(m.AssetKind.ADDRESS_SPACE)!,
          sharing: m.SharedUse.ANYCAST,
          groupName: 'Description group',
        }),
      })
    ).mutation.targets[0];
    const groupDetail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: grouped }) }))
      .detail;
    targets.set(m.AssetKind.ADDRESS_GROUP, groupDetail.group.target);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const [kind, target] of targets) {
        await test.step(`${m.AssetKind[kind]} at ${width}px`, async () => {
          await page.goto(
            `${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}&view=0`,
          );
          await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
            target.assetId,
          );
          await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
          const dialog = page.getByRole('dialog');
          if (kind === m.AssetKind.ADDRESS_REFERENCE)
            await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
          await expect(dialog.getByLabel('Description change', { exact: true })).toHaveValue(
            'Preserve',
          );
          await expect(dialog.getByLabel('Description', { exact: true })).toBeEnabled();
          const description = `Updated ${m.AssetKind[kind]} at ${width}`;
          await dialog.getByLabel('Description', { exact: true }).fill(description);
          await expect(dialog.getByLabel('Description change', { exact: true })).toHaveValue('Set');
          if (kind === m.AssetKind.ADDRESS_REFERENCE)
            await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
          await dialog
            .getByRole('button', { name: /Save (resource|known address)/, exact: true })
            .click();
          await expect(dialog).toBeHidden();
          await page.reload();
          await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
            description,
          );
          const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
          expect(detail.item.fields.find((field) => field.name === 'description')?.value).toEqual({
            oneofKind: 'text',
            text: description,
          });
        });
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('role changes clear a remounted server placement on desktop and phone', async ({ page }) => {
  // A picker showing Unknown must not submit a server selected before it was unmounted.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-role-placement-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      const hardware = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `Role server ${width}` } }],
          }),
        })
      ).mutation.targets[0];
      await page.goto(`${server.url}/#/?view=${m.View.SERVICES}`);
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Resource kind', { exact: true }), 'software installation');
      await dialog.getByLabel('Name', { exact: true }).fill(`Role installation ${width}`);
      const role = dialog.getByLabel('Virtualization role', { exact: true });
      await choose(role, 'Installed and enabled');
      await dialog.getByLabel('Find server', { exact: true }).fill(`Role server ${width}`);
      await dialog
        .getByRole('option', { name: `Use server: Role server ${width}`, exact: true })
        .click();
      await expect(
        dialog.getByRole('button', { name: 'Save resource', exact: true }),
      ).toBeEnabled();
      await choose(role, 'Unknown');
      await expect(dialog.getByLabel('Find server', { exact: true })).toHaveCount(0);
      await choose(role, 'Installed and enabled');
      await expect(dialog.getByLabel('Find server', { exact: true })).toHaveValue('');
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Role installation ${width}`, exact: true }),
      ).toBeVisible();
      const target = await openedTarget(page);
      const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
      expect(
        detail.relations.some(
          (r) => r.from.assetId === hardware.assetId || r.to.assetId === hardware.assetId,
        ),
      ).toBe(false);
      await page.reload();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Role installation ${width}`, exact: true }),
      ).toBeVisible();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('hypervisor OS and VM placement work from estate and parent on desktop and phone', async ({
  page,
}) => {
  // The form must create real installations and atomic placement, including unknown hardware.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-hypervisor-placement-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      const hardware = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `Server ${width}` } }],
          }),
        })
      ).mutation.targets[0];
      await page.goto(`${server.url}/#/?view=${m.View.VIRTUALIZATION}`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      let dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Resource kind', { exact: true }),
        'Hypervisor (OS installation)',
      );
      await dialog.getByLabel('Find server', { exact: true }).fill(`Server ${width}`);
      await dialog
        .getByRole('option', { name: `Use server: Server ${width}`, exact: true })
        .click();
      await dialog.getByLabel('Name', { exact: true }).fill(`Hypervisor ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Hypervisor ${width}`, exact: true }),
      ).toBeVisible();
      const hypervisor = await openedTarget(page);
      const hostDetail = (
        await rpc({ oneofKind: 'read', read: m.Read.create({ target: hypervisor }) })
      ).detail;
      expect(hostDetail.item.kind).toBe(m.AssetKind.SOFTWARE_INSTALLATION);
      expect(
        hostDetail.relations.some(
          (r) => r.from.assetId === hardware.assetId && r.to.assetId === hypervisor.assetId,
        ),
      ).toBe(true);
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Resource kind', { exact: true }), 'virtual machine');
      await expect(
        dialog.getByText(`Hypervisor: Hypervisor ${width}`, { exact: true }),
      ).toBeVisible();
      await dialog.getByLabel('Name', { exact: true }).fill(`Guest ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Guest ${width}`, exact: true }),
      ).toBeVisible();
      await page.goto(`${server.url}/#/?view=${m.View.VIRTUALIZATION}`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await dialog.getByLabel('Find hypervisor', { exact: true }).fill(`Hypervisor ${width}`);
      await dialog
        .getByRole('option', { name: `Use hypervisor: Hypervisor ${width}`, exact: true })
        .click();
      await dialog.getByLabel('Name', { exact: true }).fill(`Estate guest ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Estate guest ${width}`, exact: true }),
      ).toBeVisible();
      await page.goto(`${server.url}/#/?view=${m.View.VIRTUALIZATION}`);
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeHidden();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Resource kind', { exact: true }),
        'Hypervisor (OS installation)',
      );
      await dialog.getByRole('button', { name: 'Use Proxmox VE defaults', exact: true }).click();
      await expect(dialog.getByLabel('Virtualization role', { exact: true })).toHaveValue(
        'Installed and enabled',
      );
      await dialog.getByLabel('Name', { exact: true }).fill(`Unplaced hypervisor ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Unplaced hypervisor ${width}`, exact: true }),
      ).toBeVisible();
      await page.reload();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Unplaced hypervisor ${width}`, exact: true }),
      ).toBeVisible();
      await page.goto(
        `${server.url}/#/?asset=${hardware.assetId}&incarnation=${hardware.incarnation}&view=${m.View.HARDWARE}`,
      );
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Server ${width}`, exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(
        dialog.getByLabel('Resource kind', { exact: true }),
        'Hypervisor (OS installation)',
      );
      await expect(dialog.getByText(`Server: Server ${width}`, { exact: true })).toBeVisible();
      await expect(dialog.getByRole('combobox', { name: 'Find server', exact: true })).toHaveCount(
        0,
      );
      await dialog.getByLabel('Name', { exact: true }).fill(`Second OS ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Second OS ${width}`, exact: true }),
      ).toBeVisible();
      await page.goto(
        `${server.url}/#/?asset=${hardware.assetId}&incarnation=${hardware.incarnation}&view=${m.View.VIRTUALIZATION}`,
      );
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Server ${width}`, exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      dialog = page.getByRole('dialog');
      await choose(dialog.getByLabel('Resource kind', { exact: true }), 'virtual machine');
      await dialog.getByLabel('Find hypervisor', { exact: true }).click();
      await dialog
        .getByRole('option', { name: `Use hypervisor: Second OS ${width}`, exact: true })
        .click();
      await dialog.getByLabel('Name', { exact: true }).fill(`Scoped guest ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `Scoped guest ${width}`, exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('phone placement pages are bounded and preserve the resource draft', async ({
  page,
}, info) => {
  // A host beyond page one must be selectable without loading the entire estate.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-placement-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (let i = 0; i < 26; i++)
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [
            {
              name: 'name',
              value: { oneofKind: 'text', text: `Node ${String(i).padStart(2, '0')}` },
            },
          ],
        }),
      });
    const queries: Query[] = [];
    page.on('request', (request) => {
      if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return;
      const { command } = sentRequest(request);
      if (command.oneofKind === 'query') queries.push(command.query);
    });
    await page.setViewportSize({ width: 390, height: 900 });
    await page.goto(`${server.url}/#/?view=${m.View.VIRTUALIZATION}`);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(
      dialog.getByLabel('Resource kind', { exact: true }),
      'Hypervisor (OS installation)',
    );
    await dialog.getByLabel('Name', { exact: true }).fill('Draft survives placement');
    await dialog.getByLabel('Find server', { exact: true }).click();
    await expect(dialog.getByRole('option', { name: /^Use server:/ })).toHaveCount(25);
    await dialog.getByRole('button', { name: 'Next placement choices', exact: true }).click();
    await dialog.getByRole('option', { name: 'Use server: Node 25', exact: true }).click();
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue(
      'Draft survives placement',
    );
    expect(queries.filter((q) => q.view === m.View.HARDWARE).every((q) => q.limit === 25)).toBe(
      true,
    );
    expect(queries.some((q) => q.view === m.View.HARDWARE && q.cursor)).toBe(true);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await expect(dialog.getByRole('button', { name: 'Save resource', exact: true })).toBeEnabled();
    await page.screenshot({ path: info.outputPath('hypervisor-placement-phone.png') });
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: 'Draft survives placement', exact: true }),
    ).toBeVisible();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('Unplaced combines with text and scoped address search in the browser', async ({ page }) => {
  // Search and namespace bindings must survive toggling the physical-placement filter.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-unplaced-search-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'needle' } }],
      }),
    });
    const space = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.ADDRESS_SPACE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'space' } }],
        }),
      })
    ).mutation.targets[0];
    await rpc({
      oneofKind: 'network',
      network: m.Network.create({
        kind: m.AssetKind.IP_ADDRESS,
        name: 'Address',
        cidr: '192.0.2.5/32',
        addressSpace: space,
        sharing: m.SharedUse.EXCLUSIVE,
      }),
    });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=${m.View.HARDWARE}`);
      await page.getByRole('checkbox', { name: 'Unplaced', exact: true }).check();
      await page.getByRole('textbox', { name: 'Search inventory', exact: true }).fill('needle');
      await page.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(page.getByRole('button', { name: 'needle', exact: true })).toBeVisible();
      await page.goto(
        `${server.url}/#/?view=${m.View.NETWORK}&unplaced=1&scope=${space.assetId}&scopeInc=${space.incarnation}`,
      );
      await page.getByRole('textbox', { name: 'Search inventory', exact: true }).fill('192.0.2.5');
      await page.getByRole('button', { name: 'Search', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'Address, ip address', exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('VLAN allocated inside an L2 domain remains visible on desktop and phone', async ({
  page,
}) => {
  // The form, namespace query and detail navigation must use the same L2 containment.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-l2-vlan-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const parent = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.L2_DOMAIN,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `LAN ${width}` } }],
          }),
        })
      ).mutation.targets[0];
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?asset=${parent.assetId}&incarnation=${parent.incarnation}&view=${m.View.NETWORK}`,
      );
      // The previous domain offers the same action, and a press on its leaving button is lost.
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `LAN ${width}`, exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(`VLAN ${width}`);
      await dialog.getByLabel('VLAN ID', { exact: true }).fill('10');
      await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: `VLAN ${width}`, exact: true }).click();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `VLAN ${width}`, exact: true }),
      ).toBeVisible();
      await page
        .getByRole('button', {
          name: width === 390 ? 'Back' : 'Close resource details',
          exact: true,
        })
        .click();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `LAN ${width}`, exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('button', { name: `VLAN ${width}`, exact: true })).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('large network evidence pages cross the real transport on desktop and phone', async ({
  page,
}) => {
  // Accepted partial batches must remain accessible without truncating facts or their evidence dates.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-evidence-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const target = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.SOFTWARE_INSTALLATION,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Observed OS' } }],
        }),
      })
    ).mutation.targets[0];
    for (let base = 0; base < 2048; base += 128)
      await rpc(
        {
          oneofKind: 'hostNetwork',
          hostNetwork: m.HostNetwork.create({
            installation: target,
            source: 'collector',
            basis: 'b'.repeat(128),
            observedAt: BigInt(100 + base),
            socketCoverage: 'not collected',
            routeCoverage: 'not collected',
            applicationCoverage: 'verified',
            packetFilterCoverage: 'not collected',
            rules: Array.from({ length: 128 }, (_, i) => ({
              subject: String(base + i).padStart(4, '0') + 'x'.repeat(96),
              action: 'allow incoming',
            })),
          }),
        },
        target,
      );
    const first = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) }, target))
      .detail;
    expect(first.networkNext).toBeDefined();
    const next = (
      await rpc(
        { oneofKind: 'read', read: m.Read.create({ target, networkCursor: first.networkNext }) },
        target,
      )
    ).detail;
    for (const detail of [first, next])
      expect(
        m.Reply.toBinary(m.Reply.create({ result: { oneofKind: 'detail', detail } })).length,
      ).toBeLessThanOrEqual(512 * 1024);
    expect(next.item).toBeUndefined();
    const facts = [...first.hostNetwork, ...next.hostNetwork].flatMap(
      (source) => source.observations,
    );
    expect(facts).toHaveLength(2048);
    expect(new Set(facts.map((o) => o.value.rule.subject)).size).toBe(2048);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await expect(page.getByRole('button', { name: 'Observed OS', exact: true })).toBeVisible();
      await page.goto(`${server.url}/#/?asset=${target.assetId}&incarnation=${target.incarnation}`);
      await page.getByRole('button', { name: /^Firewall \(/ }).click();
      await page.getByRole('button', { name: 'Next evidence page', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'First evidence page', exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole('button', { name: 'Next evidence page', exact: true }),
      ).toHaveCount(0);
      await expect(
        page.getByRole('button', {
          name: `Firewall (${next.hostNetwork[0].observations.length})`,
          exact: true,
        }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'First evidence page', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'Next evidence page', exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole('button', {
          name: `Firewall (${first.hostNetwork[0].observations.length})`,
          exact: true,
        }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('workload detail opens while the enclosing list is still loading', async ({ page }) => {
  // A selected resource is independently readable. A slow enclosing page must
  // not delay its detail or replace it when the older list request completes.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-detail-first-'));
  const server = await host(dir);
  const { promise: held, resolve: release } = Promise.withResolvers<void>();
  try {
    const { m, rpc } = workspaceClient(server.url);
    const target = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.WORKLOAD,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Selected workload' } }],
        }),
      })
    ).mutation.targets[0];
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (sentRequest(route).command.oneofKind === 'query') await held;
      await route.continue();
    });
    await page.goto(
      `${server.url}/#/?view=4&asset=${target.assetId}&incarnation=${target.incarnation}`,
    );
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: 'Selected workload', exact: true }),
    ).toBeVisible();
    release();
    await expect(page.getByRole('button', { name: 'Refresh', exact: true })).toBeEnabled();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: 'Selected workload', exact: true }),
    ).toBeVisible();
  } finally {
    release();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('saved mutation reports metadata refresh failure without an unhandled rejection', async ({
  page,
}) => {
  // Only the post-save metadata request fails; the write still reaches the real host and disk.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-save-refresh-'));
  const server = await host(dir);
  try {
    const failures: string[] = [];
    page.on('pageerror', (error) => failures.push(error.message));
    let written = false;
    let interrupted = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (request.command.oneofKind === 'write') written = true;
      if (written && !interrupted && request.command.oneofKind === 'definitions') {
        interrupted = true;
        await route.abort('failed');
      } else await route.continue();
    });
    await page.goto(server.url);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'device');
    await dialog.getByLabel('Name', { exact: true }).fill('Saved before refresh failure');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('alert')).toBeVisible();
    expect(interrupted).toBe(true);
    expect(failures).toEqual([]);
    await page.reload();
    await expect(
      page.getByRole('button', { name: 'Saved before refresh failure', exact: true }),
    ).toBeVisible();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('reload selection retries a failed query when its URL is unchanged', async ({ page }) => {
  // An identical route is not navigation; the explicit retry must still issue a real query.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-query-retry-'));
  const server = await host(dir);
  try {
    let queries = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (sentRequest(route).command.oneofKind === 'query' && ++queries === 1)
        await route.abort('failed');
      else await route.continue();
    });
    await page.goto(server.url);
    await expect(page.getByRole('alert')).toBeVisible();
    await page.getByRole('button', { name: 'Reload selection', exact: true }).click();
    await expect(page.getByRole('alert')).toHaveCount(0);
    await expect(
      page.getByRole('heading', { name: 'Start with the infrastructure you know', exact: true }),
    ).toBeVisible();
    expect(queries).toBe(2);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('reload selection discards malformed saved navigation', async ({ page }) => {
  // A damaged saved route must not prevent retrying the current inventory query.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-query-retry-'));
  const server = await host(dir);
  try {
    const query = new URLSearchParams();
    query.set('origin', '{');
    query.append('trail', '[]');
    query.append('trail', JSON.stringify({ search: 'previous', cursor: 'expired', origin: '{' }));
    await page.goto(`${server.url}/#/?${query}`);
    await expect(
      page.getByRole('heading', { name: 'Start with the infrastructure you know', exact: true }),
    ).toBeVisible();
    const refresh = page.getByRole('button', { name: 'Refresh', exact: true });
    await expect(refresh).toBeEnabled();
    // A live update may read again by itself, so every read fails until the person retries.
    let failing = true,
      retried = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (sentRequest(route).command.oneofKind !== 'query') return route.continue();
      if (failing) return route.abort('failed');
      retried++;
      await route.continue();
    });
    await refresh.click();
    await expect(page.getByRole('alert')).toBeVisible();
    failing = false;
    await page.getByRole('button', { name: 'Reload selection', exact: true }).click();
    await expect(page.getByRole('alert')).toHaveCount(0);
    await expect(
      page.getByRole('heading', { name: 'Start with the infrastructure you know', exact: true }),
    ).toBeVisible();
    const saved = new URLSearchParams(new URL(page.url()).hash.split('?')[1]);
    expect(saved.has('origin')).toBe(false);
    expect(saved.getAll('trail').map((value) => JSON.parse(value))).toEqual([
      { search: 'previous' },
    ]);
    expect(retried).toBe(1);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('saved view capacity refusal preserves desktop and phone startup', async ({ page }) => {
  // Startup must remain usable after a real durable save reaches metadata capacity.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-view-budget-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const predicates = Array.from({ length: 8 }, () => ({
      field: 'description',
      value: textField('description', 'x'.repeat(950)),
    }));
    let refused = false;
    for (let i = 0; i < 80; i++) {
      try {
        await rpc({
          oneofKind: 'saveView',
          saveView: m.SaveView.create({
            view: { name: `Large ${i}`, query: { columns: ['name'], predicates } },
          }),
        });
      } catch (error) {
        expect(error).toMatchObject({ code: 'RESOURCE_EXHAUSTED' });
        refused = true;
        break;
      }
    }
    expect(refused).toBe(true);
    const { views } = await rpc({ oneofKind: 'views', views: {} });
    expect(
      m.Reply.toBinary(m.Reply.create({ result: { oneofKind: 'views', views } })).length,
    ).toBeLessThanOrEqual(512 * 1024);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Readable inventory' } }],
      }),
    });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await page.reload();
      await expect(
        page.getByRole('button', { name: 'Readable inventory', exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('a refused view name is explained at the name', async ({ page }) => {
  // The form counts characters and the server bytes, so an accented name can pass only the form.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-view-name-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    await page.getByRole('button', { name: 'Save view', exact: true }).click();
    const dialog = page.getByRole('dialog');
    const name = dialog.getByLabel('Name', { exact: true });
    const refusal = dialog
      .locator('.q-field')
      .filter({ has: page.getByLabel('Name', { exact: true }) })
      .getByRole('alert');
    await name.fill('é'.repeat(60));
    await dialog.getByRole('button', { name: 'Save personal view', exact: true }).click();
    await expect(refusal).toHaveText('Shorten this value to at most 100 UTF-8 bytes.');
    await expect(name).toHaveValue('é'.repeat(60));
    await name.fill('é'.repeat(50));
    await expect(refusal).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Save personal view', exact: true }).click();
    await expect(dialog).toBeHidden();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('definition capacity refusal preserves desktop and phone startup', async ({ page }) => {
  // Individually valid choice sets cannot strand accepted inventory behind oversized metadata.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-schema-budget-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    let refused = false;
    for (let i = 0; i < 52; i++) {
      try {
        await rpc({
          oneofKind: 'definition',
          definition: m.Definition.create({
            name: `Choices ${i}`,
            type: m.FieldType.CHOICE,
            kinds: [m.AssetKind.DEVICE],
            choices: Array.from(
              { length: 64 },
              (_, n) => String(n).padStart(3, '0') + 'x'.repeat(157),
            ),
          }),
        });
      } catch (error) {
        expect(error).toMatchObject({ code: 'RESOURCE_EXHAUSTED' });
        refused = true;
        break;
      }
    }
    expect(refused).toBe(true);
    const { definitions } = await rpc({ oneofKind: 'definitions', definitions: {} });
    expect(
      m.Reply.toBinary(m.Reply.create({ result: { oneofKind: 'definitions', definitions } }))
        .length,
    ).toBeLessThanOrEqual(512 * 1024);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Readable inventory' } }],
      }),
    });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await page.reload();
      await expect(
        page.getByRole('button', { name: 'Readable inventory', exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('accepted wide columns remain browsable across byte-sized pages', async ({ page }) => {
  // Real binary RPC and disk fixtures prove the transport accepts every continuation.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-wide-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const columns = ['name'];
    for (let i = 0; i < 11; i++) {
      const name = `Payload ${i}`;
      const result = await rpc({
        oneofKind: 'definition',
        definition: m.Definition.create({
          name,
          kinds: [m.AssetKind.DEVICE],
          type: m.FieldType.TEXT,
        }),
      });
      columns.push(result.definitions.items.find((d) => d.name === name)!.id);
    }
    for (let i = 0; i < 25; i++)
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: columns.map((name) => ({
            name,
            value: {
              oneofKind: 'text',
              text: name === 'name' ? `wide-${String(i).padStart(2, '0')}` : 'x'.repeat(2048),
            },
          })),
        }),
      });
    await page.goto(`${server.url}/#/?columns=${columns.join(',')}`);
    await expect(page.getByRole('button', { name: 'wide-00', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Next page →', exact: true })).toBeEnabled();
    await page.getByRole('button', { name: 'Next page →', exact: true }).click();
    await expect(page.getByRole('button', { name: 'wide-24', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Next page →', exact: true })).toBeDisabled();
    await expect(page.getByRole('alert')).toHaveCount(0);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('mutations reset ordinary and local continuations on desktop and phone', async ({ page }) => {
  // A successful mutation changes the revision, so no old list or return cursor can survive it.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-mutation-cursors-'));
  const server = await host(dir);
  let release = () => {};
  try {
    const { m, rpc } = workspaceClient(server.url);
    const csv =
      'external_id,name\n' +
      Array.from({ length: 26 }, (_, i) => `${i},root-${String(i).padStart(2, '0')}`).join('\n');
    const preview = (
      await rpc({
        oneofKind: 'import',
        import: m.Import.create({
          source: 'cursor-fixture',
          kind: m.AssetKind.DEVICE,
          csv,
          mappings: [{ source: 'name', field: 'name' }],
        }),
      })
    ).preview;
    const imported = await rpc({
      oneofKind: 'import',
      import: m.Import.create({ preview: preview.id }),
    });
    const parent = imported.mutation.targets[0];
    for (let i = 0; i < 26; i++)
      await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.PORT,
            parent,
            changes: [
              {
                name: 'name',
                value: { oneofKind: 'text', text: `port-${String(i).padStart(2, '0')}` },
              },
            ],
          }),
        },
        parent,
      );
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await expect(
        page.getByRole('button', { name: '+ Create resource', exact: true }),
      ).toBeEnabled();
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      // The previous page stays visible while its replacement loads, but cannot be selected.
      let held = false;
      const resumed = new Promise<void>((resolve) => {
        release = resolve;
      });
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (!held && command.oneofKind === 'query' && command.query.cursor) {
          held = true;
          await resumed;
        }
        await route.continue();
      });
      await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      await expect.poll(() => held).toBe(true);
      const selectPage = page.getByRole('checkbox', {
        name: width === 390 ? 'Select phone page' : 'Select visible page',
        exact: true,
      });
      await expect(selectPage).toBeDisabled();
      release();
      await expect(page).toHaveURL(/cursor=/);
      await expect(page.getByRole('button', { name: 'root-25', exact: true })).toBeVisible();
      await expect(selectPage).toBeEnabled();
      await page.unrouteAll({ behavior: 'wait' });
      await selectPage.check();
      await page.getByRole('button', { name: 'Review bulk change', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await choose(dialog.getByRole('combobox', { name: 'Change', exact: true }), 'Set');
      await dialog.getByLabel('Value', { exact: true }).fill(`Reviewed at ${width}`);
      await dialog.getByRole('button', { name: 'Apply reviewed change', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page).not.toHaveURL(/cursor=/);
      await expect(page.getByRole('alert')).toHaveCount(0);
      await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      await page.getByRole('button', { name: 'root-25', exact: true }).click();
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      await choose(
        dialog.getByRole('combobox', { name: 'Description change', exact: true }),
        'Set',
      );
      await dialog.getByLabel('Description', { exact: true }).fill(`Detail reviewed at ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        `Detail reviewed at ${width}`,
      );
      await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page).not.toHaveURL(/cursor=/);
      await expect(page.getByRole('alert')).toHaveCount(0);
      await expect(page.getByRole('button', { name: 'root-01', exact: true })).toBeVisible();
      await page.goto(
        `${server.url}/#/?asset=${parent.assetId}&incarnation=${parent.incarnation}&view=${m.View.HARDWARE}`,
      );
      await expect(page.getByRole('region', { name: 'Resource details' })).toBeVisible();
      await expect(page.getByRole('button', { name: 'port-00', exact: true })).toBeVisible();
      const next = page.getByRole('button', {
        name: width === 390 ? 'Next local resources' : 'Next page →',
        exact: true,
      });
      await expect(next).toBeEnabled();
      await next.click();
      await expect(page).toHaveURL(/localCursor=/);
      await expect(page.getByRole('button', { name: 'port-25', exact: true })).toBeVisible();
      await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
      await choose(dialog.getByRole('combobox', { name: 'Name change', exact: true }), 'Set');
      await dialog.getByLabel('Name', { exact: true }).fill(`root-00 Updated parent ${width}`);
      await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page).not.toHaveURL(/localCursor=/);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: `root-00 Updated parent ${width}`, exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
    }
  } finally {
    release();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('responsibility and account mutations discard enclosing page continuations', async ({
  page,
}) => {
  // These panels mutate the same revision as resource edits; returning must never reuse an old cursor.
  for (const kindName of ['DEVICE', 'PROVIDER_ACCOUNT'] as const) {
    const dir = await mkdtemp(join(tmpdir(), 'omloom-panel-cursors-'));
    const server = await host(dir);
    try {
      const { create: record } = workspaceClient(server.url);
      for (let i = 0; i < 25; i++)
        await record(m.AssetKind[kindName], `Root ${String(i).padStart(2, '0')}`);
      const parent = await record(m.AssetKind[kindName], 'Root 25');
      if (kindName === 'DEVICE')
        for (let i = 0; i < 26; i++)
          await record(m.AssetKind.PORT, `Port ${String(i).padStart(2, '0')}`, parent);
      for (const width of [1440, 390]) {
        await page.setViewportSize({ width, height: 900 });
        await page.goto(server.url);
        await page.getByRole('button', { name: 'Next page →', exact: true }).click();
        await page.getByRole('button', { name: 'Root 25', exact: true }).click();
        const dialog = page.getByRole('dialog');
        if (kindName === 'DEVICE') {
          await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
          await dialog.getByLabel('Party namespace', { exact: true }).fill('company.example');
          await dialog.getByLabel('Party identity', { exact: true }).fill('devops');
          await dialog.getByLabel('Party label', { exact: true }).fill(`DevOps ${width}`);
          await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
          await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
        } else {
          await page.getByRole('button', { name: 'Edit account metadata', exact: true }).click();
          if (width === 1440) {
            await dialog.getByLabel('Provider namespace', { exact: true }).fill('provider.example');
            await dialog.getByLabel('Provider account identity', { exact: true }).fill('selected');
            await choose(
              dialog.getByLabel('Account kind', { exact: true }),
              'Human administration account',
            );
          }
          await dialog.getByLabel('Login label', { exact: true }).fill(`Selected ${width}`);
          await dialog.getByRole('button', { name: 'Save account metadata', exact: true }).click();
        }
        await expect(dialog).toBeHidden();
        if (kindName === 'DEVICE')
          await expect(
            page
              .getByRole('region', { name: 'Ownership and responsibility' })
              .getByText(`DevOps ${width}`, { exact: true }),
          ).toBeVisible();
        else
          await expect(
            page
              .getByRole('region', { name: 'External account', exact: true })
              .getByText(`Selected ${width}`, { exact: true }),
          ).toBeVisible();
        await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
        await expect(page).not.toHaveURL(/cursor=/);
        await expect(page.getByRole('alert')).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Root 00', exact: true })).toBeVisible();
        if (kindName === 'DEVICE') {
          await page.goto(
            `${server.url}/#/?view=${m.View.HARDWARE}&asset=${parent.assetId}&incarnation=${parent.incarnation}`,
          );
          await expect(page.getByRole('button', { name: 'Port 00', exact: true })).toBeVisible();
          await page
            .getByRole('button', {
              name: width === 390 ? 'Next local resources' : 'Next page →',
              exact: true,
            })
            .click();
          await expect(page).toHaveURL(/localCursor=/);
          await expect(page.getByRole('button', { name: 'Port 25', exact: true })).toBeVisible();
          await page.getByRole('button', { name: 'Edit claimed owner', exact: true }).click();
          await dialog.getByLabel('Party label', { exact: true }).fill(`Local ${width}`);
          await dialog.getByRole('button', { name: 'Review assignment', exact: true }).click();
          await dialog.getByRole('button', { name: 'Apply assignment', exact: true }).click();
          await expect(dialog).toBeHidden();
          await expect(page).not.toHaveURL(/localCursor=/);
          await expect(page.getByRole('button', { name: 'Port 00', exact: true })).toBeVisible();
          await expect(page.getByRole('alert')).toHaveCount(0);
        }
      }
    } finally {
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  }
});

test('reordering field applicability saves without a migration on desktop and phone', async ({
  page,
}) => {
  // Checkbox interaction order cannot turn an unchanged applicability set into a value migration.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-field-order-'));
  const server = await host(dir);
  try {
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      const fields = page.getByRole('button', { name: 'Company fields', exact: true });
      await expect(
        page.getByRole('button', { name: '+ Create resource', exact: true }),
      ).toBeVisible();
      if (!(await fields.isVisible()))
        await page.getByRole('button', { name: 'More', exact: true }).click();
      await fields.click();
      const dialog = page.getByRole('dialog');
      const name = `Purpose ${width}`;
      await dialog.getByLabel('Name', { exact: true }).fill(name);
      // The refusal stands at the list that needs a correction, and goes with it.
      await dialog.getByRole('button', { name: 'Review / save definition', exact: true }).click();
      const missingKinds = dialog
        .getByRole('group', { name: 'Applies to', exact: true })
        .getByRole('alert');
      await expect(missingKinds).toHaveText('Choose at least one resource kind.');
      await dialog.getByRole('checkbox', { name: 'device', exact: true }).check();
      await expect(missingKinds).toHaveCount(0);
      await dialog.getByRole('checkbox', { name: 'virtual machine', exact: true }).check();
      await dialog.getByRole('button', { name: 'Review / save definition', exact: true }).click();
      await expect(dialog).toBeHidden();
      if (!(await fields.isVisible()))
        await page.getByRole('button', { name: 'More', exact: true }).click();
      await fields.click();
      await choose(dialog.getByRole('combobox', { name: 'Definition', exact: true }), name);
      await dialog.getByRole('checkbox', { name: 'device', exact: true }).uncheck();
      await dialog.getByRole('checkbox', { name: 'device', exact: true }).check();
      await dialog.getByRole('button', { name: 'Review / save definition', exact: true }).click();
      await expect(dialog).toBeHidden();
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('loopback host rejects foreign authorities before API and static routes', async ({ page }) => {
  // A foreign browser origin must not obtain fixture authority by rebinding DNS to loopback.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-authority-'));
  const server = await host(dir);
  try {
    const port = new URL(server.url).port;
    for (const authority of [
      `rebind.example:${port}`,
      `127.0.0.1:${port === '80' ? '81' : '80'}`,
      `user@127.0.0.1:${port}`,
    ]) {
      const headers = { Host: authority };
      expect((await page.request.get(server.url, { headers })).status()).toBe(421);
      expect(
        (
          await page.request.post(`${server.url}/omloom.workspace.v1.Workspace/Call`, {
            headers,
            data: Buffer.alloc(5),
          })
        ).status(),
      ).toBe(421);
    }
    for (const authority of [`127.0.0.1:${port}`, `localhost:${port}`]) {
      expect((await page.request.get(server.url, { headers: { Host: authority } })).status()).toBe(
        200,
      );
    }
    const { connect } = await import('node:http2');
    const client = connect(server.url);
    try {
      for (const [authority, status] of [
        [`localhost:${port}`, 200],
        [`rebind.example:${port}`, 421],
      ]) {
        const response = await new Promise((resolve, reject) => {
          const request = client.request({ ':path': '/', ':authority': authority });
          request.on('response', (headers) => resolve(headers[':status']));
          request.on('error', reject);
          request.resume();
          request.end();
        });
        expect(response).toBe(status);
      }
    } finally {
      client.close();
    }
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      await create(page, `Accepted loopback resource ${width}`);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('network rename preserves scopes beyond the bounded options window', async ({ page }) => {
  // Real disk/API fixtures place accepted references after 1,000 choices; rename must never clear them.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-options-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(kind: AssetKind, name: string) {
      return (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        })
      ).mutation.targets[0];
    }
    const space = await object(m.AssetKind.ADDRESS_SPACE, 'A namespace');
    for (let offset = 0; offset < 1000; offset += 100) {
      const csv =
        'external_id,name\n' +
        Array.from(
          { length: 100 },
          (_, i) => `${offset + i},A option ${String(offset + i).padStart(4, '0')}`,
        ).join('\n');
      const preview = (
        await rpc({
          oneofKind: 'import',
          import: m.Import.create({
            source: 'option-fixture',
            kind: m.AssetKind.VRF,
            csv,
            mappings: [{ source: 'name', field: 'name' }],
          }),
        })
      ).preview;
      expect(preview.id).toBeDefined();
      expect(preview.rows.every((row) => row.change !== undefined)).toBe(true);
      await rpc({ oneofKind: 'import', import: m.Import.create({ preview: preview.id }) });
    }
    const link = await object(m.AssetKind.L2_DOMAIN, 'Z selected L2');
    const routing = await object(m.AssetKind.VRF, 'Z selected VRF');
    const target = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Scoped address',
          cidr: '192.0.2.10/32',
          addressSpace: space,
          link,
          routing,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const url = `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`;
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await expect(
        dialog.getByRole('button', { name: 'More scope options', exact: true }),
      ).toBeVisible();
      await expect(dialog.getByLabel('L2 domain', { exact: true })).toHaveValue(
        `Z selected L2 · ${link.assetId.slice(-8)}`,
      );
      await expect(dialog.getByLabel('Routing context', { exact: true })).toHaveValue(
        `Z selected VRF · ${routing.assetId.slice(-8)}`,
      );
      const name = `Renamed address ${width}`;
      await dialog.getByLabel('Name', { exact: true }).fill(name);
      await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
      await expect(dialog).toBeHidden();
      const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
      const field = (key: string) => textOf(item.fields, key);
      expect(field('name')).toBe(name);
      expect(field('link_scope')).toBe(`${link.assetId}/${link.incarnation}`);
      expect(field('routing_context')).toBe(`${routing.assetId}/${routing.incarnation}`);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('local network evidence keeps service ownership, coverage and phone navigation', async ({
  page,
}) => {
  // Actual API/storage setup exercises the same inspector on desktop and phone, without personal fixtures.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-evidence-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(kind: AssetKind, name: string, parent?: AssetRef) {
      const result = await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            kind,
            ...(parent && { parent }),
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        },
        parent,
      );
      return result.mutation.targets[0];
    }
    const device = await object(m.AssetKind.DEVICE, 'Observed host');
    const os = await object(m.AssetKind.SOFTWARE_INSTALLATION, 'Observed OS', device);
    const service = await object(m.AssetKind.SERVICE, 'Observed tunnel', os);
    const tunnel = await object(m.AssetKind.INTERFACE, 'tunnel-local', service);
    await rpc(
      {
        oneofKind: 'interfaceAddresses',
        interfaceAddresses: m.InterfaceAddresses.create({
          interface: tunnel,
          source: 'Fixture collector',
          observedAt: 1000n,
          complete: true,
          addresses: [
            {
              address: '192.0.2.50',
              stability: m.AddressStability.STABLE,
              state: m.AddressState.PREFERRED,
            },
          ],
        }),
      },
      tunnel,
    );
    const otherHost = await object(m.AssetKind.DEVICE, 'Other host');
    const otherOS = await object(m.AssetKind.SOFTWARE_INSTALLATION, 'Other OS', otherHost);
    const otherService = await object(m.AssetKind.SERVICE, 'Observed tunnel', otherOS);
    const otherInterface = await object(m.AssetKind.INTERFACE, 'other-tunnel', otherService);
    await object(m.AssetKind.PORT, 'Direct physical port', device);
    const board = await object(m.AssetKind.DEVICE, 'Installed board', device);
    await object(m.AssetKind.PORT, 'Nested physical port', board);
    await rpc(
      {
        oneofKind: 'interfaceAddresses',
        interfaceAddresses: m.InterfaceAddresses.create({
          interface: otherInterface,
          source: 'Fixture collector',
          observedAt: 1000n,
          complete: true,
          addresses: [
            {
              address: '198.51.100.50',
              stability: m.AddressStability.STABLE,
              state: m.AddressState.PREFERRED,
            },
          ],
        }),
      },
      otherInterface,
    );
    // Ordinary browsing selects a level on the server, including count and pagination.
    // Opening one host must not materialize components of other hosts or deeper boards.
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=2`);
      await expect(page.getByRole('button', { name: 'Observed host', exact: true })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Other host', exact: true })).toBeVisible();
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).not.toContainText(
        'Direct physical port',
      );
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).not.toContainText(
        'Installed board',
      );
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).not.toContainText(
        'Nested physical port',
      );
      await page.getByRole('button', { name: 'Observed host', exact: true }).click();
      await page.getByRole('button', { name: 'Use as scope', exact: true }).click();
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).toContainText(
        'Direct physical port',
      );
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).toContainText(
        'Installed board',
      );
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).not.toContainText(
        'Nested physical port',
      );
      await expect(page.getByRole('region', { name: 'Inventory', exact: true })).not.toContainText(
        'Other host',
      );
      const requested = await rpc({
        oneofKind: 'query',
        query: m.Query.create({
          view: m.View.HARDWARE,
          levelOnly: true,
          roots: [device],
          limit: 25,
          includeContext: true,
        }),
      });
      expect(requested.page.total).toBe(2n);
      expect(requested.page.contexts.every((c) => c.addresses.length === 0)).toBe(true);
    }
    // An unaddressed interface must not borrow another interface's addresses from its OS.
    const osInterface = await object(m.AssetKind.INTERFACE, 'addressed sibling', os);
    await object(m.AssetKind.INTERFACE, 'unaddressed sibling', os);
    await rpc(
      {
        oneofKind: 'interfaceAddresses',
        interfaceAddresses: m.InterfaceAddresses.create({
          interface: osInterface,
          source: 'Fixture collector',
          observedAt: 1000n,
          complete: true,
          addresses: [
            {
              address: '192.0.2.99',
              stability: m.AddressStability.STABLE,
              state: m.AddressState.PREFERRED,
            },
          ],
        }),
      },
      osInterface,
    );
    await page.goto(`${server.url}/#/?view=1&search=unaddressed`);
    await page.getByRole('button', { name: 'Table', exact: true }).click();
    const unaddressed = page
      .getByRole('region', { name: 'Inventory', exact: true })
      .locator('tbody tr, .q-item')
      .filter({ has: page.getByRole('button', { name: 'unaddressed sibling', exact: true }) });
    await expect(unaddressed).toContainText('Address not known');
    await expect(unaddressed).not.toContainText('192.0.2.99');
    await expect(unaddressed).not.toContainText('Host address');
    await object(m.AssetKind.VIRTUAL_MACHINE, 'Fixture guest');
    await page.goto(`${server.url}/#/?view=3`);
    await expect(page.getByRole('button', { name: 'Fixture guest', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Observed host', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Other host', exact: true })).toHaveCount(0);
    const categories = page.getByRole('navigation', { name: 'Resource categories' });
    await categories.getByRole('button', { name: 'Hypervisors', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Fixture guest', exact: true })).toHaveCount(0);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    await expect(page.getByRole('dialog').getByLabel('Resource kind', { exact: true })).toHaveValue(
      'Hypervisor (OS installation)',
    );
    await expect(
      page.getByRole('dialog').getByLabel('Virtualization role', { exact: true }),
    ).toHaveValue('Installed and enabled');
    await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
    await categories.getByRole('button', { name: 'Virtual machines', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Fixture guest', exact: true })).toBeVisible();
    await page.reload();
    await expect(
      categories.getByRole('button', { name: 'Virtual machines', exact: true }),
    ).toHaveAttribute('aria-pressed', 'true');
    await page.goto(`${server.url}/#/?view=4&search=Observed%20tunnel`);
    // Services of one name are told apart by their hosts, for a listener too.
    for (const owner of ['Observed host / Observed OS', 'Other host / Other OS'])
      await expect(
        page.getByRole('button', { name: `Observed tunnel, ${owner}`, exact: true }),
      ).toBeVisible();
    await expect(
      page.getByRole('button', { name: 'Open owner Observed host / Observed OS', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('button', { name: 'Open owner Other host / Other OS', exact: true }),
    ).toBeVisible();
    await expect(page.getByText('Address: 192.0.2.50', { exact: true })).toBeVisible();
    await expect(page.getByText('Address: 198.51.100.50', { exact: true })).toBeVisible();
    await page.goto(`${server.url}/#/?asset=${tunnel.assetId}&incarnation=${tunnel.incarnation}`);
    const current = page.getByRole('region', { name: 'Current interface addresses' });
    await expect(current).toContainText('192.0.2.50');
    await expect(current).toContainText('stable · preferred');
    // A partial collection must leave the first address's date intact in the actual UI.
    await rpc(
      {
        oneofKind: 'interfaceAddresses',
        interfaceAddresses: m.InterfaceAddresses.create({
          interface: tunnel,
          source: 'Fixture collector',
          observedAt: 2000n,
          complete: false,
          addresses: [
            {
              address: '192.0.2.51',
              stability: m.AddressStability.STABLE,
              state: m.AddressState.PREFERRED,
            },
          ],
        }),
      },
      tunnel,
    );
    await page.reload();
    await expect(
      current.getByRole('listitem').filter({ hasText: '192.0.2.50' }).locator('time'),
    ).toHaveAttribute('datetime', new Date(1000).toISOString());
    await expect(
      current.getByRole('listitem').filter({ hasText: '192.0.2.51' }).locator('time'),
    ).toHaveAttribute('datetime', new Date(2000).toISOString());
    const listener = await object(m.AssetKind.SERVICE, 'Plain listener', os);
    await rpc(
      {
        oneofKind: 'hostNetwork',
        hostNetwork: m.HostNetwork.create({
          installation: os,
          source: 'Test collection',
          observedAt: 1000n,
          basis: 'test-boot',
          socketCoverage: 'Kernel verified; process coverage partial',
          routeCoverage: 'Local IPv4 table',
          applicationCoverage: 'verified',
          packetFilterCoverage: 'not run or blocked: permission denied',
          firewallEnabled: true,
          blockAll: false,
          sockets: [
            { service, protocol: 'udp', family: 'IPv4', bind: '*', port: 51820 },
            { service, protocol: 'tcp', family: 'IPv4', bind: '127.0.0.1', port: 9000 },
            { service: listener, protocol: 'tcp', family: 'IPv4', bind: '192.0.2.60', port: 8080 },
            { service, protocol: 'udp', family: 'IPv6', bind: '*', port: 51821 },
          ],
          routes: [
            {
              destination: 'default',
              gateway: '192.0.2.1',
              interface: 'en0',
              flags: 'UGSc',
              family: 'IPv4',
              linkLayer: false,
            },
          ],
          rules: [{ subject: '/Applications/Example.app', action: 'allow incoming' }],
        }),
      },
      os,
    );
    const address = `${server.url}/#/?asset=${os.assetId}&incarnation=${os.incarnation}`;
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=4&search=Plain%20listener`);
      const listenerRow = page
        .getByRole('region', { name: 'Inventory', exact: true })
        .locator('tbody tr, .q-item')
        .filter({ has: page.getByRole('button', { name: 'Plain listener', exact: true }) });
      await expect(listenerRow).toContainText('192.0.2.60:8080/tcp');
      await expect(listenerRow).toContainText('Observed host / Observed OS');
      await page.goto(address);
      const section = page.getByRole('region', { name: 'Local network observations', exact: true });
      await expect(section).toContainText('*:51820');
      await expect(section).toContainText('*:51821');
      await expect(section).not.toContainText('[*]');
      const ownerBox = await section
        .getByRole('button', { name: 'Observed tunnel', exact: true })
        .first()
        .boundingBox();
      expect(ownerBox!.width).toBeGreaterThan(100);
      expect(ownerBox!.height).toBeLessThan(80);
      await expect(section).not.toContainText('127.0.0.1:9000');
      await expect(section.getByLabel('Non-loopback binds only')).toHaveCount(0);
      await expect(section).not.toContainText('127.0.0.1:9000');
      await section.getByRole('button', { name: 'Routes (1)', exact: true }).click();
      await expect(section).toContainText('192.0.2.1');
      await section.getByRole('button', { name: 'Firewall (1)', exact: true }).click();
      await expect(section).toContainText('permission denied');
      await expect(section).toContainText('Effective per-port decision: unknown');
      await expect(section).toContainText('/Applications/Example.app');
      await section.getByRole('button', { name: 'Endpoints (3)', exact: true }).click();
      await section.getByRole('button', { name: 'Observed tunnel', exact: true }).first().click();
      await expect(
        page.getByRole('heading', { name: 'Observed tunnel', exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
        'tunnel-local',
      );
      await expect(section.getByRole('button', { name: /^Routes/ })).toHaveCount(0);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await page.screenshot({ path: `test-results/network-service-${width}.png`, fullPage: true });
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('phone creates local components and returns through the original context', async ({
  page,
}) => {
  // Child creation must not become a global peer or require upstream network knowledge.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-local-phone-'));
  const server = await host(dir);
  try {
    await page.setViewportSize({ width: 390, height: 844 });
    await page.goto(server.url);
    const vm = await create(page, 'Guest under review', 'VIRTUAL_MACHINE');
    await choose(
      page.getByRole('combobox', { name: 'Resource perspective', exact: true }),
      'Network',
    );
    await expect(
      page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }),
    ).toHaveCount(0);
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Inside Guest under review');
    const kinds = await openOptions(dialog.getByLabel('Resource kind', { exact: true }));
    await expect(kinds.getByRole('option', { name: 'interface', exact: true })).toBeVisible();
    await expect(kinds.getByRole('option', { name: 'virtual machine', exact: true })).toHaveCount(
      0,
    );
    await kinds.getByRole('option', { name: 'interface', exact: true }).click();
    await dialog.getByLabel('Name', { exact: true }).fill('eth0');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText('eth0');
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
    await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.10');
    await expect(dialog.getByLabel('Address space', { exact: true })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
    await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      '192.0.2.10',
    );
    await page.reload();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      '192.0.2.10',
    );
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText('eth0');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    expect(new URLSearchParams(new URL(page.url()).hash.split('?')[1]).get('asset')).toBe(
      vm.assetId,
    );
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Guest under review',
    );
    expect(
      await page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth),
    ).toBe(true);
    await page.screenshot({ path: 'test-results/local-components-phone.png', fullPage: true });
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('inventory choices apply together, cancel cleanly and keep the list compact', async ({
  page,
}) => {
  // Native multi-selects clipped options and consumed the search area; choices need a deliberate review step.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-choices-ui-'));
  const server = await host(dir);
  try {
    await page.setViewportSize({ width: 1024, height: 768 });
    await page.goto(server.url);
    // Medium-width layouts keep secondary actions reachable without pushing
    // the first resource below the working area.
    await expect(page.getByRole('button', { name: 'Import CSV', exact: true })).toBeHidden();
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Import CSV', exact: true })).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('button', { name: 'More', exact: true })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
    await create(page, 'Rack host');
    await create(page, 'Build guest', 'VIRTUAL_MACHINE');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('button', { name: 'Resource kinds', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('checkbox', { name: 'device', exact: true }).check();
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Build guest', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Resource kinds', exact: true }).click();
    await dialog.getByRole('checkbox', { name: 'device', exact: true }).check();
    await dialog.getByRole('button', { name: 'Apply selection', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Build guest', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Rack host', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Columns', exact: true }).click();
    await dialog.getByRole('checkbox', { name: 'Serial number', exact: true }).check();
    await dialog.getByRole('button', { name: 'Apply selection', exact: true }).click();
    await expect(page.getByRole('columnheader', { name: 'serial', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Columns', exact: true }).click();
    for (const name of ['Name', 'Description', 'Serial number'])
      await dialog.getByRole('checkbox', { name, exact: true }).uncheck();
    await expect(
      dialog.getByRole('button', { name: 'Apply selection', exact: true }),
    ).toBeDisabled();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('button', { name: 'Columns', exact: true })).toBeFocused();
    await expect(page.locator('select[multiple]')).toHaveCount(0);
    const searchBox = await page.getByLabel('Search inventory').boundingBox();
    const table = await page.locator('table').boundingBox();
    expect(searchBox!.width).toBeGreaterThan(280);
    expect(table!.y).toBeLessThan(380);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.getByRole('button', { name: 'Rack host', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toBeVisible();
    const inventory = await page
      .getByRole('region', { name: 'Inventory', exact: true })
      .boundingBox();
    const detail = await page.getByRole('region', { name: 'Resource details' }).boundingBox();
    expect(detail!.x).toBeGreaterThanOrEqual(inventory!.x + inventory!.width);
    await page.screenshot({ path: 'test-results/inventory-wide-inspector.png', fullPage: true });
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('broader connections page beyond 25 peers and remove a later relationship', async ({
  page,
}) => {
  // A focused inspector hides peer links; the broader dialog must expose every authorized page.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-peer-pages-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(name: string) {
      return (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.SERVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        })
      ).mutation.targets[0];
    }
    const anchor = await object('Application');
    for (let i = 0; i < 30; i++) {
      const peer = await object(`Peer ${i}`);
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: anchor, to: peer, kind: m.RelationKind.DEPENDS_ON },
        }),
      });
    }
    for (const [index, width] of [1440, 390].entries()) {
      const first = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: anchor }) }))
        .detail;
      expect(first.relations).toHaveLength(25);
      const second = (
        await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: anchor, relationsCursor: first.relationsNext }),
        })
      ).detail;
      const relation = second.relations[0];
      const item = second.related.find((i) => i.target.assetId === relation.to.assetId)!;
      const name = textOf(item.fields, 'name')!;
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?asset=${anchor.assetId}&incarnation=${anchor.incarnation}`);
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      const dialog = page.getByRole('dialog', {
        name: 'Connections in broader scope',
        exact: true,
      });
      await dialog
        .getByRole('button', { name: 'Review existing connections', exact: true })
        .click();
      await expect(dialog.getByRole('listitem')).toHaveCount(25);
      await expect(
        dialog.getByRole('button', { name: 'Next connections', exact: true }),
      ).toBeVisible();
      await dialog.getByRole('button', { name: 'Next connections', exact: true }).click();
      await expect(dialog.getByRole('listitem')).toHaveCount(5 - index);
      await dialog
        .getByRole('listitem')
        .filter({ has: page.getByText(name, { exact: true }) })
        .getByRole('button', { name: 'Review removal', exact: true })
        .click();
      await dialog
        .getByRole('button', { name: 'Remove reviewed relationship', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      const remaining = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: anchor }) }))
        .detail;
      const last = (
        await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: anchor, relationsCursor: remaining.relationsNext }),
        })
      ).detail;
      const all = [...remaining.relations, ...last.relations];
      expect(all).toHaveLength(29 - index);
      expect(all.some((r) => r.relationId === relation.relationId)).toBe(false);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('visible relationship removal keeps its endpoints during navigation on desktop and phone', async ({
  page,
}) => {
  // A pending detail navigation must not change the context of an action still shown on screen.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-relation-navigation-'));
  const server = await host(dir);
  let release = () => {};
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const parent = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: `Parent ${width}` } }],
          }),
        })
      ).mutation.targets[0];
      const child = (
        await rpc(
          {
            oneofKind: 'write',
            write: m.Write.create({
              parent,
              kind: m.AssetKind.PORT,
              changes: [{ name: 'name', value: { oneofKind: 'text', text: `Port ${width}` } }],
            }),
          },
          parent,
        )
      ).mutation.targets[0];
      let held = false;
      const gate = new Promise<void>((resolve) => {
        release = resolve;
      });
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const { command } = sentRequest(route);
        if (
          !held &&
          command.oneofKind === 'read' &&
          command.read.target?.assetId === child.assetId
        ) {
          held = true;
          await gate;
        }
        await route.continue();
      });
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?asset=${parent.assetId}&incarnation=${parent.incarnation}`);
      const details = page.getByRole('region', { name: 'Resource details' });
      await details.getByRole('button', { name: `has port · Port ${width}`, exact: true }).click();
      await expect.poll(() => held).toBe(true);
      await expect(
        details.getByRole('heading', { name: `Parent ${width}`, exact: true }),
      ).toBeVisible();
      await details.getByRole('button', { name: 'Remove relationship', exact: true }).click();
      await expect(
        details.getByRole('heading', { name: `Port ${width}`, exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
      const result = await rpc({ oneofKind: 'read', read: m.Read.create({ target: parent }) });
      expect(result.detail.relations).toHaveLength(0);
      release();
      await page.unrouteAll({ behavior: 'wait' });
    }
  } finally {
    release();
    await page.unrouteAll({ behavior: 'wait' });
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('peer connection review preserves the resource context through edit and removal', async ({
  page,
}) => {
  // Local details must never silently expose peers or edit an unseen old endpoint.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-peer-ui-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Application', 'SERVICE');
    await create(page, 'Backup', 'SERVICE');
    await create(page, 'Archive', 'SERVICE');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByLabel('Search inventory').fill('Application');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await page.getByRole('button', { name: 'Application', exact: true }).click();
    const original = page.url();
    await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByRole('button', { name: 'Choose connection endpoints', exact: true }).click();
    await choose(dialog.getByLabel('Other endpoint', { exact: true }), 'Backup · service');
    await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
    await choose(dialog.getByLabel('Relationship', { exact: true }), 'depends on');
    await dialog.getByRole('button', { name: 'Back', exact: true }).click();
    await expect(dialog.getByLabel('Other endpoint', { exact: true })).toHaveValue(
      'Backup · service',
    );
    await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
    await dialog.getByRole('button', { name: 'Add relationship', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page).toHaveURL(original);
    await expect(page.getByRole('region', { name: 'Resource details' })).not.toContainText(
      'Backup',
    );
    await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
    await dialog.getByRole('button', { name: 'Review existing connections', exact: true }).click();
    await expect(dialog).toContainText('Backup');
    await dialog.getByRole('button', { name: 'Change connection', exact: true }).click();
    await choose(dialog.getByLabel('Other endpoint', { exact: true }), 'Archive · service');
    await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
    await dialog.getByRole('button', { name: 'Save reviewed relationship', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
    await dialog.getByRole('button', { name: 'Review existing connections', exact: true }).click();
    await expect(dialog).toContainText('Archive');
    await expect(dialog).not.toContainText('Backup');
    await dialog.getByRole('button', { name: 'Review removal', exact: true }).click();
    await dialog.getByRole('button', { name: 'Remove reviewed relationship', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page.reload();
    await expect(page).toHaveURL(original);
    await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
    await dialog.getByRole('button', { name: 'Review existing connections', exact: true }).click();
    await expect(dialog).toContainText('No connections are visible');
    await page.screenshot({ path: 'test-results/peer-context-desktop.png', fullPage: true });
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('assigned allocations identify interfaces and services on desktop and phone', async ({
  page,
}) => {
  // A real participant assignment must supply row hints without an address reference or observation.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-assignment-hints-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(kind: AssetKind, name: string, parent?: AssetRef) {
      return (
        await rpc(
          {
            oneofKind: 'write',
            write: m.Write.create({
              kind,
              ...(parent && { parent }),
              changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
            }),
          },
          parent,
        )
      ).mutation.targets[0];
    }
    const space = await object(m.AssetKind.ADDRESS_SPACE, 'Assignment namespace');
    const service = await object(m.AssetKind.SERVICE, 'Assigned service');
    const iface = await object(m.AssetKind.INTERFACE, 'Assigned interface', service);
    const address = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Canonical allocation',
          cidr: '192.0.2.51/32',
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: address }) }))
      .detail;
    await rpc({
      oneofKind: 'member',
      member: m.Member.create({ address, interface: iface, expected: detail.item.revision }),
    });
    for (const parent of [iface, service]) {
      await rpc(
        {
          oneofKind: 'address',
          address: m.Address.create({
            parent,
            address: '203.0.113.44',
            meaning: m.AddressMeaning.DESTINATION,
          }),
        },
        parent,
      );
    }
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const name of ['Assigned service', 'Assigned interface']) {
        await page.goto(`${server.url}/#/?view=0&search=${encodeURIComponent(name)}`);
        const row = page
          .getByRole('region', { name: 'Inventory', exact: true })
          .locator('tbody tr, .q-item')
          .filter({ has: page.getByRole('button', { name, exact: true }) });
        await expect(row).toContainText('192.0.2.51');
        await expect(row).not.toContainText('203.0.113.44');
        await page.getByRole('button', { name, exact: true }).click();
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name, exact: true }),
        ).toBeVisible();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('VRRP reconciliation submits intended priority for existing and prepared allocations', async ({
  page,
}) => {
  // All three reconciliation paths commit real membership, including a prepared address in an existing group.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-vrrp-binding-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(kind: AssetKind, name: string) {
      return (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        })
      ).mutation.targets[0];
    }
    const space = await object(m.AssetKind.ADDRESS_SPACE, 'VRRP namespace');
    const link = await object(m.AssetKind.L2_DOMAIN, 'VRRP link');
    const iface = await object(m.AssetKind.INTERFACE, 'Gateway eth0');
    const existing = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Existing VRRP',
          cidr: '192.0.2.81/32',
          addressSpace: space,
          link,
          sharing: m.SharedUse.VRRP,
          vrid: 41,
          groupName: 'Existing gateway group',
        }),
      })
    ).mutation.targets[0];
    const group = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: existing }) }))
      .detail.group;
    for (const [index, mode] of ['existing', 'new', 'group'].entries()) {
      const address = `192.0.2.${81 + index}`;
      const fact = (
        await rpc({
          oneofKind: 'address',
          address: m.Address.create({ address, meaning: m.AddressMeaning.CONFIGURED }),
        })
      ).mutation.targets[0];
      await page.setViewportSize({ width: index === 0 ? 1440 : 390, height: 900 });
      await page.goto(`${server.url}/#/?asset=${fact.assetId}&incarnation=${fact.incarnation}`);
      await page
        .getByRole('button', { name: 'Resolve address in broader scope', exact: true })
        .click();
      const dialog = page.getByRole('dialog', {
        name: 'Resolve address in broader scope',
        exact: true,
      });
      await dialog.getByRole('button', { name: 'Choose allocation context', exact: true }).click();
      if (mode === 'existing') {
        await choose(
          dialog.getByLabel('Canonical allocation', { exact: true }),
          /^Existing VRRP · 192\.0\.2\.81\/32/,
        );
        await dialog.getByRole('button', { name: 'Review address mapping', exact: true }).click();
      } else {
        await dialog.getByRole('button', { name: 'Prepare new allocation', exact: true }).click();
        const allocation = page.getByRole('dialog', {
          name: 'Allocate network resource',
          exact: true,
        });
        // Reconciliation maps this exact address; next-available allocation cannot satisfy it.
        await expect(
          allocation.getByRole('checkbox', {
            name: 'Atomically allocate next available host in the supplied prefix',
            exact: true,
          }),
        ).toHaveCount(0);
        await allocation.getByLabel('Name', { exact: true }).fill(`Prepared ${mode}`);
        await allocation.getByLabel('Address / prefix', { exact: true }).fill(`${address}/32`);
        await choose(
          allocation.getByLabel('Address space', { exact: true }),
          `VRRP namespace · ${space.assetId.slice(-8)}`,
        );
        await choose(allocation.getByLabel('Address use', { exact: true }), 'Explicit VRRP group');
        if (mode === 'group') {
          await choose(
            allocation.getByLabel('Group selection', { exact: true }),
            'Use an existing group',
          );
          await choose(
            allocation.getByLabel('Shared address group', { exact: true }),
            `Existing gateway group · ${group.target.assetId.slice(-8)}`,
          );
        } else {
          await choose(
            allocation.getByLabel('L2 domain', { exact: true }),
            `VRRP link · ${link.assetId.slice(-8)}`,
          );
          await allocation.getByLabel('VRID', { exact: true }).fill('42');
          await allocation.getByLabel('New group name', { exact: true }).fill('New gateway group');
        }
        await allocation.getByRole('button', { name: 'Review allocation', exact: true }).click();
        await expect(allocation).toBeHidden();
      }
      await choose(dialog.getByLabel('Intended assignment', { exact: true }), 'Gateway eth0');
      await expect(dialog.getByLabel('Intended priority', { exact: true })).toBeVisible();
      await dialog.getByLabel('Intended priority', { exact: true }).fill(String(150 + index));
      await dialog.getByRole('button', { name: 'Apply reviewed mapping', exact: true }).click();
      await expect(dialog).toBeHidden();
      const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target: fact }) })).detail
        .item;
      const binding = textOf(item.fields, 'binding')!.split('/');
      const detail = (
        await rpc({
          oneofKind: 'read',
          read: m.Read.create({ target: { assetId: binding[0], incarnation: binding[1] } }),
        })
      ).detail;
      expect(detail.participants).toHaveLength(1);
      expect(detail.participants[0].interface).toEqual(iface);
      expect(detail.participants[0].priority).toBe(150 + index);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('address mapping reviews a new allocation and commits its explicit assignment together', async ({
  page,
}) => {
  // Preparing a new canonical address must not allocate before the final mapping review.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-binding-ui-'));
  let server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Real namespace', 'ADDRESS_SPACE');
    const iface = await create(page, 'Guest eth0', 'INTERFACE');
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    let dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Resource kind', { exact: true }), 'address reference');
    await dialog.getByLabel('IP address', { exact: true }).fill('192.0.2.80');
    await dialog.getByRole('button', { name: 'More known details', exact: true }).click();
    await choose(dialog.getByLabel('Address meaning change', { exact: true }), 'Set');
    await choose(dialog.getByLabel('Address meaning', { exact: true }), 'configured');
    await dialog.getByRole('button', { name: 'Review known address', exact: true }).click();
    await dialog.getByRole('button', { name: 'Save known address', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page
      .getByRole('button', { name: 'Resolve address in broader scope', exact: true })
      .click();
    dialog = page.getByRole('dialog', { name: 'Resolve address in broader scope', exact: true });
    await dialog.getByRole('button', { name: 'Choose allocation context', exact: true }).click();
    await dialog.getByRole('button', { name: 'Prepare new allocation', exact: true }).click();
    const allocation = page.getByRole('dialog', { name: 'Allocate network resource', exact: true });
    await allocation.getByLabel('Name', { exact: true }).fill('Guest allocation');
    await allocation.getByLabel('Address / prefix', { exact: true }).fill('192.0.2.80/32');
    await choose(allocation.getByLabel('Address space', { exact: true }), /^Real namespace · /);
    await allocation.getByRole('button', { name: 'Review allocation', exact: true }).click();
    await expect(allocation).toBeHidden();
    await expect(dialog).toContainText('commit together');
    await choose(dialog.getByLabel('Intended assignment', { exact: true }), 'Guest eth0');
    await dialog.getByRole('button', { name: 'Apply reviewed mapping', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .locator('dt')
        .filter({ hasText: /^binding$/ }),
    ).toHaveCount(1);
    const hash = new URL(page.url()).hash;
    await server.stop();
    server = await host(dir);
    await page.goto(server.url + hash);
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      '192.0.2.80',
    );
    await page.goto(server.url);
    await page.getByRole('button', { name: 'Guest allocation', exact: true }).click();
    await expect(
      page.getByRole('button', { name: `Interface ${iface.assetId.slice(-8)}`, exact: true }),
    ).toBeVisible();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('prefix context allocates and retrieves children without reselecting its namespace', async ({
  page,
}) => {
  // The containing prefix is an explicit allocation context, not an inherited VRF.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-prefix-ui-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Namespace under review', 'ADDRESS_SPACE');
    await page
      .getByRole('navigation', { name: 'Views' })
      .getByRole('button', { name: 'Network', exact: true })
      .click();
    await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await expect(dialog).toContainText('Within Namespace under review');
    await expect(dialog.getByLabel('Address space', { exact: true })).toHaveCount(0);
    await choose(dialog.getByLabel('Kind', { exact: true }), 'Prefix');
    await dialog.getByLabel('Name (optional)', { exact: true }).fill('Guest subnet');
    await dialog.getByLabel('Address / prefix', { exact: true }).fill('2001:db8:1::/64');
    await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page.getByRole('button', { name: 'Guest subnet', exact: true }).click();
    await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
    await expect(dialog).toContainText('Within Guest subnet');
    await dialog.getByLabel('Name', { exact: true }).fill('Guest address');
    await dialog.getByLabel('Address / prefix', { exact: true }).fill('2001:db8:1::10/128');
    await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page.getByLabel('Search inventory').fill('2001:db8:1::10');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Guest address', exact: true })).toBeVisible();
    await page.reload();
    await expect(page.getByRole('button', { name: 'Guest address', exact: true })).toBeVisible();
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('scoped allocation edits review their enclosing network references', async ({ page }) => {
  // A prefix scope excludes its namespace; an edit must explicitly review both.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-review-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    const space = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.ADDRESS_SPACE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Reviewed namespace' } }],
        }),
      })
    ).mutation.targets[0];
    const prefix = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          name: 'Reviewed subnet',
          cidr: '192.0.2.0/24',
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const target = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Reviewed IP',
          cidr: '192.0.2.10/32',
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=1&scope=${prefix.assetId}&scopeInc=${prefix.incarnation}&asset=${target.assetId}&incarnation=${target.incarnation}`,
      );
      await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(`Reviewed IP ${width}`);
      // The initial submission must not mutate in an incomplete context.
      await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
      await expect(dialog).toBeVisible();
      // Delay the real prepare reply while the user edits; it must not certify the new values.
      const { promise: pending, resolve: received } = Promise.withResolvers<void>();
      const { promise: gate, resolve: release } = Promise.withResolvers<void>();
      const delayed = async (route: Route) => {
        if (sentRequest(route).command.oneofKind !== 'prepare') return route.continue();
        const response = await route.fetch();
        received();
        await gate;
        await route.fulfill({ response });
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', delayed);
      await dialog
        .getByRole('button', { name: 'Review broader network context', exact: true })
        .click();
      await pending;
      await dialog.getByLabel('Name', { exact: true }).fill(`Reviewed IP changed ${width}`);
      const replied = page.waitForResponse((response) =>
        response.url().endsWith('/omloom.workspace.v1.Workspace/Call'),
      );
      release();
      await replied;
      await page.evaluate(
        () => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))),
      );
      // The late reply has been rendered by now, so one look is enough.
      expect(
        await dialog
          .getByText('Context reviewed. Changing the settings requires a new review.', {
            exact: true,
          })
          .isVisible(),
      ).toBe(false);
      await page.unroute('**/omloom.workspace.v1.Workspace/Call', delayed);
      await dialog.getByLabel('Name', { exact: true }).fill(`Reviewed IP ${width}`);
      await dialog
        .getByRole('button', { name: 'Review broader network context', exact: true })
        .click();
      await expect(dialog.getByRole('region', { name: 'Reviewed network context' })).toContainText(
        'Reviewed namespace',
      );
      await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
      await expect(dialog).toBeHidden();
      const item = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.item;
      expect(textOf(item.fields, 'name')).toBe(`Reviewed IP ${width}`);
      expect(textOf(item.fields, 'address_space')).toBe(`${space.assetId}/${space.incarnation}`);
      expect(new URL(page.url()).hash).toContain(`scope=${prefix.assetId}`);
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('network replacement cannot clear undisclosed references', async ({ page }) => {
  // A host field projection must not turn hidden VRF/L2 settings into clears.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-network-projection-'));
  let server = await host(dir);
  try {
    const { rpc, create: object } = workspaceClient(server.url);
    const space = await object(m.AssetKind.ADDRESS_SPACE, 'Visible namespace');
    const routing = await object(m.AssetKind.VRF, 'Private routing');
    const link = await object(m.AssetKind.L2_DOMAIN, 'Private link');
    const target = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.IP_ADDRESS,
          name: 'Protected allocation',
          cidr: '192.0.2.20/32',
          addressSpace: space,
          link,
          routing,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    await server.stop();
    const grants = join(dir, 'grants.json');
    await writeFile(
      grants,
      JSON.stringify([
        {
          selection: { scope: 'all' },
          read: { mode: 'selected', fields: ['name', 'cidr', 'address_space', 'sharing'] },
          write: { mode: 'all' },
          writable: true,
        },
      ]),
    );
    server = await host(dir, 'operator', grants);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(
        `${server.url}/#/?view=1&asset=${target.assetId}&incarnation=${target.incarnation}`,
      );
      await expect(page.getByRole('region', { name: 'Resource details' })).not.toContainText(
        'Private routing',
      );
      await page.getByRole('button', { name: 'Review network settings', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill('Must not replace');
      await dialog.getByRole('button', { name: 'Apply reviewed settings', exact: true }).click();
      await expect(dialog.getByRole('alert')).toHaveText(
        'This request is unavailable or outside your current permissions.',
      );
      await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(dialog).toBeHidden();
    }
    await page.goto('about:blank');
    await server.stop();
    server = await host(dir);
    const client = workspaceClient(server.url);
    const item = (await client.rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail
      .item;
    const field = (name: string) => textOf(item.fields, name);
    expect(field('name')).toBe('Protected allocation');
    expect(field('routing_context')).toBe(`${routing.assetId}/${routing.incarnation}`);
    expect(field('link_scope')).toBe(`${link.assetId}/${link.incarnation}`);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('workspace creation starts with the relevant resource type', async ({ page }) => {
  // Views share inventory but should not make every creation start as a physical device.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-context-ui-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    for (const [view, kind] of [
      ['Virtualization', 'virtual machine'],
      ['Software & services', 'service'],
      ['Hardware', 'device'],
    ]) {
      await page
        .getByRole('navigation', { name: 'Views' })
        .getByRole('button', { name: view, exact: true })
        .click();
      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      await expect(
        page.getByRole('dialog').getByLabel('Resource kind', { exact: true }),
      ).toHaveValue(kind);
      await page.getByRole('dialog').getByRole('button', { name: 'Cancel', exact: true }).click();
    }
    await page
      .getByRole('navigation', { name: 'Views' })
      .getByRole('button', { name: 'Network', exact: true })
      .click();
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    await expect(
      page.getByRole('dialog').getByRole('heading', { name: 'Record known address', exact: true }),
    ).toBeVisible();
    await page.getByRole('dialog').getByLabel('IP address', { exact: true }).fill('192.0.2.17');
    await expect(page.getByRole('dialog').getByLabel('Address space', { exact: true })).toHaveCount(
      0,
    );
    await expect(
      page.getByRole('dialog').getByLabel('Routing context', { exact: true }),
    ).toHaveCount(0);
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Review known address', exact: true })
      .click();
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Save known address', exact: true })
      .click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      '192.0.2.17',
    );
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
    await expect(
      page
        .getByRole('dialog')
        .getByRole('heading', { name: 'Allocate network resource', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('dialog').getByRole('checkbox', {
        name: 'Atomically allocate next available host in the supplied prefix',
        exact: true,
      }),
    ).toBeVisible();
    await page.getByRole('dialog').getByLabel('Name', { exact: true }).fill('Pending address');
    await page
      .getByRole('dialog')
      .getByRole('button', { name: 'Create address space', exact: true })
      .click();
    await page
      .getByRole('dialog', { name: 'Create resource', exact: true })
      .getByLabel('Name', { exact: true })
      .fill('Local network scope');
    await page
      .getByRole('dialog', { name: 'Create resource', exact: true })
      .getByRole('button', { name: 'Save resource', exact: true })
      .click();
    await expect(
      page
        .getByRole('dialog')
        .getByRole('heading', { name: 'Allocate network resource', exact: true }),
    ).toBeVisible();
    await expect
      .poll(() =>
        optionTexts(page.getByRole('dialog').getByLabel('Address space', { exact: true })),
      )
      .toEqual([expect.stringMatching(/^Local network scope · /)]);
    await expect(page.getByRole('dialog').getByLabel('Name', { exact: true })).toHaveValue(
      'Pending address',
    );
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('scope transitions discard enclosing pagination and preserve back navigation', async ({
  page,
}) => {
  // A cursor belongs to its original selector, including when a detail switches to a new root.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-scope-page-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    let chassis!: AssetRef;
    for (let i = 0; i < 26; i++)
      chassis = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [
              {
                name: 'name',
                value: { oneofKind: 'text', text: `Chassis ${String(i).padStart(2, '0')}` },
              },
            ],
          }),
        })
      ).mutation.targets[0];
    const port = (
      await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.PORT,
            parent: chassis,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Scoped port' } }],
          }),
        },
        chassis,
      )
    ).mutation.targets[0];
    const params = () => new URLSearchParams(new URL(page.url()).hash.split('?')[1]);
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?view=2&columns=name&sort=name`);
      await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Chassis 25', exact: true })).toBeVisible();
      const cursor = params().get('cursor');
      expect(cursor).toBeTruthy();
      await page.getByRole('button', { name: 'Chassis 25', exact: true }).click();
      const detail = page.getByRole('region', { name: 'Resource details', exact: true });
      await detail.getByRole('button', { name: 'Use as scope', exact: true }).click();
      await expect.poll(() => params().get('scope')).toBe(chassis.assetId);
      expect(params().get('cursor')).toBeNull();
      await expect(page.getByRole('alert')).toHaveCount(0);
      await expect(page.getByRole('button', { name: 'Scoped port', exact: true })).toBeVisible();
      await page.goBack();
      await detail.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Chassis 25', exact: true })).toBeVisible();
      expect(params().get('cursor')).toBe(cursor);
      if (width === 1440) {
        await page.getByRole('button', { name: 'Chassis 25', exact: true }).click();
        await page.getByRole('checkbox', { name: 'Select Scoped port', exact: true }).check();
        await page.getByRole('button', { name: 'Use selected as scope', exact: true }).click();
        await expect.poll(() => params().get('scope')).toBe(port.assetId);
        expect(params().get('cursor')).toBeNull();
        await expect(page.getByRole('alert')).toHaveCount(0);
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('dense containers paginate and restore the enclosing view on desktop and phone', async ({
  page,
}) => {
  // More components than one page holds must stay reachable, and closing returns to the exact earlier view.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-dense-ui-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    async function object(kind: AssetKind, name: string, parent?: AssetRef) {
      return (
        await rpc(
          {
            oneofKind: 'write',
            write: m.Write.create({
              kind,
              ...(parent && { parent }),
              changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
            }),
          },
          parent,
        )
      ).mutation.targets[0];
    }
    const device = await object(m.AssetKind.DEVICE, 'Dense chassis');
    for (let i = 0; i < 129; i++)
      await object(m.AssetKind.PORT, `Port ${String(i).padStart(3, '0')}`, device);
    const root = `${server.url}/#/?view=2&search=Dense&sort=name&desc=1&columns=name,serial`;
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 844 });
      await page.goto(root);
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      await page.getByRole('checkbox', { name: 'Select Dense chassis', exact: true }).check();
      await page.getByRole('button', { name: 'Dense chassis', exact: true }).click();
      const details = page.getByRole('region', { name: 'Resource details', exact: true });
      await expect(
        details.getByRole('heading', { name: 'Dense chassis', exact: true }),
      ).toBeVisible();
      await expect(page.getByRole('alert')).toHaveCount(0);
      await expect(
        details.getByRole('button', { name: 'Next relationships', exact: true }),
      ).toBeVisible();
      const relations = details.getByRole('list', { name: 'Typed relationships', exact: true });
      const firstRelations = await relations.innerText();
      await details.getByRole('button', { name: 'Next relationships', exact: true }).click();
      await expect.poll(() => relations.innerText()).not.toBe(firstRelations);
      if (width < 700)
        await choose(
          page.getByRole('combobox', { name: 'Resource perspective', exact: true }),
          'Software & services',
        );
      else
        await page
          .getByRole('navigation', { name: 'Views', exact: true })
          .getByRole('button', { name: 'Software & services', exact: true })
          .click();
      await details.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Hardware', exact: true })).toBeVisible();
      await expect(page.getByLabel('Search inventory', { exact: true })).toHaveValue('Dense');
      await expect(
        page.getByRole('checkbox', { name: 'Select Dense chassis', exact: true }),
      ).toBeChecked();
      await page.getByRole('button', { name: 'Dense chassis', exact: true }).click();
      // The click can finish before the router commits the detail URL.
      expect(await openedTarget(page)).toEqual(device);
      await page.reload();
      expect(await openedTarget(page)).toEqual(device);
      await details.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(page.getByRole('heading', { name: 'Hardware', exact: true })).toBeVisible();
      await expect(page.getByLabel('Search inventory', { exact: true })).toHaveValue('Dense');
      expect(new URL(page.url()).hash).toContain('desc=1');
      expect(new URL(page.url()).hash).toContain('columns=name,serial');
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await page.screenshot({ path: `test-results/dense-container-${width}.png`, fullPage: true });
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('phone inventory opens a dedicated detail and returns to the same search', async ({
  page,
}) => {
  // A phone should not require scrolling past the desktop table to inspect or edit its selected asset.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-phone-ui-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Field router');
    for (const name of ['Field node A', 'Field node B', 'Field node C', 'Field node D'])
      await create(page, name);
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByRole('button', { name: 'More', exact: true })).toBeVisible();
    // Navigation and actions use one control template, even across the two
    // layout containers. A page-specific override must not change their shape.
    const controls = [
      page
        .getByRole('navigation', { name: 'Views' })
        .getByRole('button', { name: 'Overview', exact: true }),
      page.getByRole('button', { name: '+ Create resource', exact: true }),
      page.getByRole('button', { name: 'More', exact: true }),
    ];
    const styles = await Promise.all(
      controls.map((control) =>
        control.evaluate((element) => {
          const style = getComputedStyle(element);
          return {
            radius: style.borderRadius,
            size: style.fontSize,
            weight: style.fontWeight,
            height: element.getBoundingClientRect().height,
          };
        }),
      ),
    );
    expect(styles[0]).toEqual(styles[1]);
    expect(styles[1]).toEqual(styles[2]);
    expect(styles[0].height).toBeGreaterThanOrEqual(44);
    await expect(page.getByRole('button', { name: 'Import CSV', exact: true })).toBeHidden();
    await page.getByRole('button', { name: 'More', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Import CSV', exact: true })).toBeVisible();
    await expect(
      page.getByRole('button', { name: 'Refresh inventory', exact: true }),
    ).toBeVisible();
    await page.keyboard.press('Escape');
    await expect(page.getByRole('button', { name: 'More', exact: true })).toHaveAttribute(
      'aria-expanded',
      'false',
    );
    expect(
      (await page
        .getByRole('region', { name: 'Inventory', exact: true })
        .getByRole('listitem')
        .first()
        .boundingBox())!.y,
    ).toBeLessThan(560);
    await page.getByLabel('Search inventory').fill('Field');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(
      page.getByRole('checkbox', { name: 'Select Field router', exact: true }),
    ).toBeHidden();
    await page.getByRole('button', { name: 'Select', exact: true }).click();
    await page.getByRole('checkbox', { name: 'Select Field router', exact: true }).check();
    await page.getByRole('button', { name: 'Field router', exact: true }).scrollIntoViewIfNeeded();
    const listPosition = await page.evaluate(() => scrollY);
    expect(listPosition).toBeGreaterThan(0);
    await page.getByRole('button', { name: 'Field router', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Inventory', exact: true })).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toBeVisible();
    await page.screenshot({ path: 'test-results/phone-resource-detail.png', fullPage: true });
    await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Description change', { exact: true }), 'Set');
    await dialog.getByLabel('Description', { exact: true }).fill('Checked on site');
    await page.screenshot({ path: 'test-results/phone-edit-resource.png', fullPage: true });
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Checked on site',
    );
    // Changing representation inside a detail must not replace its return destination.
    await choose(
      page.getByRole('combobox', { name: 'Resource perspective', exact: true }),
      'Software & services',
    );
    await page.getByRole('button', { name: 'Back to inventory', exact: true }).click();
    await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible();
    await expect(page.getByLabel('Search inventory')).toHaveValue('Field');
    // The edit made the selection stale, which shortens its panel; a list left at its end returns to the new end.
    await expect
      .poll(() =>
        page.evaluate(
          (position) =>
            scrollY - Math.min(position, document.documentElement.scrollHeight - innerHeight),
          listPosition,
        ),
      )
      .toBe(0);
    await expect(page.getByRole('button', { name: 'Field router', exact: true })).toBeInViewport();
    await expect(
      page.getByRole('checkbox', { name: 'Select Field router', exact: true }),
    ).toBeChecked();
    await expect(page.getByRole('button', { name: 'Field router', exact: true })).toBeVisible();
    await choose(page.getByRole('combobox', { name: 'Sort resources', exact: true }), 'Name Z–A');
    await page.getByLabel('Select phone page', { exact: true }).check();
    await expect(page.getByText('5 selected', { exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Clear selection', exact: true }).click();
    await page.screenshot({ path: 'test-results/phone-inventory-list.png', fullPage: true });
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
      true,
    );
    await page.reload();
    await expect(page.getByLabel('Search inventory')).toHaveValue('Field');
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('known address display names work as typed name filters', async ({ page }) => {
  // The rendered label and typed name filter must agree without inventing an intent field.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-address-name-'));
  const server = await host(dir);
  try {
    const { m, rpc } = workspaceClient(server.url);
    for (const address of ['192.0.2.10', '2001:db8::10'])
      await rpc({ oneofKind: 'address', address: m.Address.create({ address }) });
    for (const width of [1440, 390]) {
      await page.setViewportSize({ width, height: 900 });
      for (const address of ['192.0.2.10', '2001:db8::10']) {
        await page.goto(`${server.url}/#/?view=1&kind=${m.AssetKind.ADDRESS_REFERENCE}`);
        await page.getByRole('button', { name: 'Add filter', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await choose(dialog.getByLabel('Field', { exact: true }), 'Name');
        await dialog.getByLabel('Equals', { exact: true }).fill(address);
        await dialog.getByRole('button', { name: 'Apply filter', exact: true }).click();
        await expect(dialog).toBeHidden();
        const card = page.getByRole('button', {
          name: `${address}, address reference`,
          exact: true,
        });
        await expect(card).toBeVisible();
        await page.reload();
        await expect(card).toBeVisible();
        await card.click();
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name: address, exact: true }),
        ).toBeVisible();
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('scoped participants explicitly review allocation group and interface', async ({ page }) => {
  // Namespace membership is not interface containment; assignment needs a reviewed peer context.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-member-context-'));
  const server = await host(dir);
  try {
    const { rpc, create: object } = workspaceClient(server.url);
    const space = await object(m.AssetKind.ADDRESS_SPACE, 'Participant namespace');
    const prefix = (
      await rpc({
        oneofKind: 'network',
        network: m.Network.create({
          kind: m.AssetKind.PREFIX,
          name: 'Participant subnet',
          cidr: '192.0.2.0/24',
          addressSpace: space,
          sharing: m.SharedUse.EXCLUSIVE,
        }),
      })
    ).mutation.targets[0];
    const link = await object(m.AssetKind.L2_DOMAIN, 'Participant LAN');
    const iface = await object(m.AssetKind.INTERFACE, 'Reviewed uplink');
    for (const sharing of [m.SharedUse.EXCLUSIVE, m.SharedUse.VRRP]) {
      const target = (
        await rpc({
          oneofKind: 'network',
          network: m.Network.create({
            kind: m.AssetKind.IP_ADDRESS,
            name: `Participant allocation ${sharing}`,
            cidr: `192.0.2.${10 + sharing}/32`,
            addressSpace: space,
            sharing,
            ...(sharing === m.SharedUse.VRRP && { link, vrid: 7, groupName: 'Reviewed routers' }),
          }),
        })
      ).mutation.targets[0];
      for (const [index, root] of [space, prefix].entries()) {
        await page.setViewportSize({ width: index ? 390 : 1440, height: 900 });
        await page.goto(
          `${server.url}/#/?view=1&scope=${root.assetId}&scopeInc=${root.incarnation}&asset=${target.assetId}&incarnation=${target.incarnation}`,
        );
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name: `Participant allocation ${sharing}`, exact: true }),
        ).toBeVisible();
        await page.getByRole('button', { name: 'Assign participant', exact: true }).click();
        const dialog = page.getByRole('dialog');
        await expect(
          dialog.getByText('No matching interfaces here.', { exact: true }),
        ).toBeVisible();
        await dialog
          .getByRole('button', { name: 'Choose across permitted inventory', exact: true })
          .click();
        await expect(
          dialog.getByText('No matching interfaces here.', { exact: true }),
        ).toBeHidden();
        const uplink = `Reviewed uplink · ${iface.assetId.slice(-8)}`;
        await choose(dialog.getByLabel('Interface', { exact: true }), uplink);
        if (sharing === m.SharedUse.VRRP)
          await dialog.getByLabel('Intended priority', { exact: true }).fill('150');
        await dialog
          .getByRole('button', { name: 'Review participant assignment', exact: true })
          .click();
        const review = dialog.getByRole('region', { name: 'Reviewed participant context' });
        await expect(review).toContainText('Reviewed uplink');
        if (sharing === m.SharedUse.VRRP) await expect(review).toContainText('Reviewed routers');
        // Changing the endpoint invalidates the reviewed tuple, even if reselected.
        await dialog.getByRole('button', { name: 'Clear', exact: true }).click();
        await expect(review).toBeHidden();
        await choose(dialog.getByLabel('Interface', { exact: true }), uplink);
        await dialog
          .getByRole('button', { name: 'Review participant assignment', exact: true })
          .click();
        await expect(review).toBeVisible();
        await dialog.getByRole('button', { name: 'Assign participant', exact: true }).click();
        await expect(dialog).toBeHidden();
        const detail = (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail;
        expect(detail.participants.map((p) => p.interface)).toEqual([iface]);
        expect(new URL(page.url()).hash).toContain(`scope=${root.assetId}`);
        // Undo uses the same explicit peer review, without widening the browsing scope.
        await page.getByRole('button', { name: 'Remove participant', exact: true }).click();
        await dialog
          .getByRole('button', { name: 'Review participant removal', exact: true })
          .click();
        await expect(
          dialog.getByRole('region', { name: 'Reviewed participant context' }),
        ).toContainText('Reviewed uplink');
        await dialog.getByRole('button', { name: 'Remove participant', exact: true }).click();
        await expect(dialog).toBeHidden();
        expect(
          (await rpc({ oneofKind: 'read', read: m.Read.create({ target }) })).detail.participants,
        ).toEqual([]);
        expect(new URL(page.url()).hash).toContain(`scope=${root.assetId}`);
      }
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('shared gateway addresses use one durable group and intended participant set', async ({
  page,
}) => {
  // One group spans two IPs; the UI must send its revision when editing through either address.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-ipam-ui-'));
  let server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Tenant addresses', 'ADDRESS_SPACE');
    await create(page, 'Edge LAN', 'L2_DOMAIN');
    await create(page, 'Router uplink', 'INTERFACE');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page
      .getByRole('navigation', { name: 'Views' })
      .getByRole('button', { name: 'Network', exact: false })
      .click();
    for (const [index, name] of ['Gateway A', 'Gateway B'].entries()) {
      await page.getByRole('button', { name: 'Allocate IP / prefix', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill(name);
      await dialog.getByLabel('Address / prefix', { exact: true }).fill(`192.0.2.${index + 1}/24`);
      await choose(dialog.getByLabel('Address space', { exact: true }), /^Tenant addresses · /);
      await choose(dialog.getByLabel('Address use', { exact: true }), 'Explicit VRRP group');
      if (index === 0) {
        await choose(dialog.getByLabel('L2 domain', { exact: true }), /^Edge LAN · /);
        await dialog.getByLabel('New group name', { exact: true }).fill('Edge routers');
        await dialog.getByLabel('VRID', { exact: true }).fill('7');
      } else {
        await choose(
          dialog.getByLabel('Group selection', { exact: true }),
          'Use an existing group',
        );
        await choose(
          dialog.getByLabel('Shared address group', { exact: true }),
          /^Edge routers · /,
        );
      }
      await dialog.getByRole('button', { name: 'Allocate', exact: true }).click();
      await expect(dialog).toBeHidden();
    }
    await page.getByRole('button', { name: 'Gateway A, ip address', exact: true }).click();
    await page.getByRole('button', { name: 'Assign participant', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Interface', { exact: true }), /^Router uplink · /);
    await dialog.getByLabel('Intended priority', { exact: true }).fill('256');
    await dialog
      .getByRole('button', { name: 'Review participant assignment', exact: true })
      .click();
    await expect(dialog.getByRole('alert')).toHaveText('Enter a whole number from 1 to 255.');
    await expect(dialog.getByRole('region', { name: 'Reviewed participant context' })).toBeHidden();
    await dialog.getByLabel('Intended priority', { exact: true }).fill('255');
    await dialog
      .getByRole('button', { name: 'Review participant assignment', exact: true })
      .click();
    await dialog.getByRole('button', { name: 'Assign participant', exact: true }).click();
    await expect(dialog).toBeHidden();
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('button', { name: 'Gateway B, ip address', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Intended priority 255',
    );
    const hash = new URL(page.url()).hash;
    await server.stop();
    server = await host(dir);
    await page.goto(server.url + hash);
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Intended priority 255',
    );
    await page.getByRole('button', { name: 'Remove participant', exact: true }).click();
    await dialog.getByRole('button', { name: 'Review participant removal', exact: true }).click();
    await expect(
      dialog.getByRole('region', { name: 'Reviewed participant context' }),
    ).toContainText('Router uplink');
    await dialog.getByRole('button', { name: 'Remove participant', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('button', { name: 'Remove participant', exact: true })).toHaveCount(
      0,
    );
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('button', { name: 'Gateway A, ip address', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Shared group:',
    );
    await expect(page.getByRole('button', { name: 'Remove participant', exact: true })).toHaveCount(
      0,
    );
    await page.screenshot({ path: 'test-results/shared-address-group.png', fullPage: true });
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('removing a saved audience also removes its editor grant on desktop and phone', async ({
  page,
}) => {
  // Hidden editor grants must not prevent narrowing publication or returning a definition to personal use.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-view-audience-'));
  const server = await host(dir);
  try {
    const { m, read: rpc } = workspaceClient(server.url);
    for (const width of [1440, 390]) {
      const view = (
        await rpc({
          oneofKind: 'saveView',
          saveView: m.SaveView.create({
            publish: true,
            view: m.SavedView.create({
              name: `Shared selection ${width}`,
              query: m.Query.create({ columns: ['name'], limit: 25 }),
              audiences: ['operations', 'engineering'],
              editors: ['operations', 'engineering'],
            }),
          }),
        })
      ).views.items[0];
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${server.url}/#/?saved=${view.id}`);
      await page.reload();
      await expect(
        page.getByRole('button', { name: 'Reset adjustments', exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Save view', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByRole('checkbox', { name: 'operations', exact: true }).uncheck();
      await expect(
        dialog.getByRole('checkbox', { name: 'operations may edit this definition', exact: true }),
      ).toHaveCount(0);
      await expect(
        dialog.getByRole('checkbox', { name: 'engineering may edit this definition', exact: true }),
      ).toBeChecked();
      await dialog.getByRole('button', { name: 'Preview publication', exact: true }).click();
      await expect(dialog).toContainText(
        'Publish the name, selected roots, predicates and columns to engineering',
      );
      await dialog
        .getByRole('button', { name: 'Publish reviewed definition', exact: true })
        .click();
      await expect(dialog).toBeHidden();
      const saved = async () =>
        (await rpc({ oneofKind: 'views', views: {} })).views.items.find((v) => v.id === view.id);
      expect(await saved()).toMatchObject({ audiences: ['engineering'], editors: ['engineering'] });
      await page.reload();
      await expect(
        page.getByRole('button', { name: 'Reset adjustments', exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Save view', exact: true }).click();
      await dialog.getByRole('checkbox', { name: 'engineering', exact: true }).uncheck();
      await dialog.getByRole('button', { name: 'Save personal view', exact: true }).click();
      await expect(dialog).toBeHidden();
      expect(await saved()).toMatchObject({ audiences: [], editors: [] });
    }
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('team publication previews its audience and saved adjustments reset without granting data', async ({
  page,
}) => {
  // The publication preview has no durable effect until confirmed; a different fixture sees only its own data scope.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-view-ui-'));
  let server = await host(dir);
  try {
    await page.goto(server.url);
    await create(page, 'Private hypervisor');
    await create(page, 'Team VM', 'VIRTUAL_MACHINE');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByLabel('Search inventory').fill('Private');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await page.getByRole('button', { name: 'Save view', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name', { exact: true }).fill('Hypervisor selection');
    await dialog.getByRole('checkbox', { name: 'operations', exact: true }).check();
    await dialog
      .getByRole('checkbox', { name: 'operations may edit this definition', exact: true })
      .check();
    await dialog.getByRole('button', { name: 'Preview publication', exact: true }).click();
    await expect(dialog).toContainText(
      'Publish the name, selected roots, predicates and columns to operations',
    );
    const { rpc } = workspaceClient(server.url);
    const published = async () =>
      (await rpc({ oneofKind: 'views', views: {} })).views.items.map((view) => view.name);
    expect(await published()).not.toContain('Hypervisor selection');
    await dialog.getByRole('button', { name: 'Publish reviewed definition', exact: true }).click();
    await expect(dialog).toBeHidden();
    expect(await published()).toContain('Hypervisor selection');
    await openSavedView(page, 'Hypervisor selection', '♧');
    await page.getByLabel('Search inventory').fill('Team');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Team VM', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Reset adjustments', exact: true }).click();
    await expect(page.getByLabel('Search inventory')).toHaveValue('Private');
    await savedViews(page).click();
    await expect(
      page.getByRole('button', { name: '♧ Hypervisor selection', exact: true }),
    ).toBeVisible();
    await page.getByLabel('Find saved views').fill('missing');
    await expect(
      page.getByRole('button', { name: '♧ Hypervisor selection', exact: true }),
    ).toHaveCount(0);
    await page.getByLabel('Find saved views').fill('Hypervisor');
    await expect(
      page.getByRole('button', { name: '♧ Hypervisor selection', exact: true }),
    ).toBeVisible();
    const limited = join(dir, 'view-reader.json');
    await writeFile(
      limited,
      JSON.stringify([
        {
          selection: { scope: 'kinds', kinds: ['ASSET_KIND_VIRTUAL_MACHINE'] },
          read: { mode: 'all' },
          write: { mode: 'all' },
          writable: true,
        },
      ]),
    );
    await server.stop();
    server = await host(dir, 'devops', limited);
    await page.goto(server.url);
    await openSavedView(page, 'Hypervisor selection', '♧');
    await expect(page.getByRole('button', { name: 'Private hypervisor', exact: true })).toHaveCount(
      0,
    );
    await expect(page.getByRole('region', { name: 'Inventory' })).toContainText('0 resources');
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('real disk inventory supports editing, context, private saves and restart', async ({
  page,
}) => {
  // Exercise the actual UI and grpc-web host, then reopen the same database.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-ui-'));
  let server = await host(dir);
  try {
    await page.goto(server.url);
    await expect(
      page.getByRole('heading', { name: 'Start with the infrastructure you know' }),
    ).toBeVisible();
    await create(page, 'Edge router');
    await create(page, 'Build worker', 'VIRTUAL_MACHINE');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('button', { name: 'Edge router', exact: true }).click();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Stable identity',
    );
    const originalUrl = page.url();
    await page.getByRole('button', { name: 'Edit resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await choose(dialog.getByLabel('Name change', { exact: true }), 'Set');
    await dialog.getByLabel('Name', { exact: true }).fill('Edge primary');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Edge primary',
    );
    await page.reload();
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Edge primary',
    );
    await page.getByLabel('Search inventory').fill('Edge');
    await page.getByRole('button', { name: 'Search', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Build worker', exact: true })).toHaveCount(0);
    await page.getByRole('button', { name: 'Save view', exact: true }).click();
    await page.getByRole('dialog').getByLabel('Name', { exact: true }).fill('Network ownership');
    await page.getByRole('button', { name: 'Save personal view', exact: true }).click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await savedViewRead(page, 'Network ownership');
    await server.stop();
    server = await host(dir);
    await page.goto(server.url + new URL(originalUrl).hash);
    await expect(page.getByRole('region', { name: 'Resource details' })).toContainText(
      'Edge primary',
    );
    await savedViewRead(page, 'Network ownership');
    await page.setViewportSize({ width: 390, height: 844 });
    await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible();
    await page.screenshot({ path: 'test-results/inventory-mobile.png', fullPage: true });
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('departments share one backup host while namespace and host projections remain separate', async ({
  page,
}) => {
  // Grant files are generated from actual returned IDs and selected by the host,
  // never by browser headers, query parameters or synthetic copies of a host.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-departments-'));
  let server = await host(join(dir, 'db'));
  try {
    await page.goto(server.url);
    const backup = await create(page, 'Shared backup host');
    const devops = await create(page, 'DevOps hypervisor');
    const engineer = await create(page, 'Service engineering host');
    const vm = await create(page, 'Development VM', 'VIRTUAL_MACHINE');
    const support = await create(page, 'Service VM', 'VIRTUAL_MACHINE');
    const devopsStorage = await create(page, 'Operations backup namespace', 'STORAGE');
    const serviceStorage = await create(page, 'Engineering backup namespace', 'STORAGE');
    for (const storage of [devopsStorage, serviceStorage]) {
      await page.goto(
        `${server.url}/#/?asset=${storage.assetId}&incarnation=${storage.incarnation}`,
      );
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog
        .getByRole('button', { name: 'Choose connection endpoints', exact: true })
        .click();
      await choose(
        dialog.getByRole('combobox', { name: 'Other endpoint', exact: true }),
        'Shared backup host · device',
      );
      await dialog.getByRole('button', { name: 'Review connection', exact: true }).click();
      await choose(dialog.getByRole('combobox', { name: 'Relationship', exact: true }), 'on');
      await dialog.getByRole('button', { name: 'Add relationship', exact: true }).click();
      await expect(dialog).toBeHidden();
      await page.getByRole('button', { name: 'Connections in broader scope', exact: true }).click();
      await dialog
        .getByRole('button', { name: 'Review existing connections', exact: true })
        .click();
      await expect(dialog).toContainText('Shared backup host');
      await dialog.getByRole('button', { name: 'Return to resource', exact: true }).click();
    }
    const grant = (targets: AssetRef[]) => ({
      selection: {
        scope: 'targets',
        targets: targets.map(({ assetId, incarnation }) => ({ asset_id: assetId, incarnation })),
      },
      read: { mode: 'all' },
      write: { mode: 'all' },
      writable: true,
    });
    const operationsFile = join(dir, 'operations.json');
    const engineeringFile = join(dir, 'engineering.json');
    const developerFile = join(dir, 'developer.json');
    await writeFile(operationsFile, JSON.stringify([grant([backup, devops, vm, devopsStorage])]));
    await writeFile(
      engineeringFile,
      JSON.stringify([grant([backup, engineer, support, serviceStorage])]),
    );
    await writeFile(developerFile, JSON.stringify([grant([vm])]));
    await server.stop();
    server = await host(join(dir, 'db'), 'devops', operationsFile);
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'Shared backup host', exact: true })).toHaveCount(
      1,
    );
    await expect(
      page.getByRole('button', { name: 'Operations backup namespace', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('button', { name: 'Engineering backup namespace', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('button', { name: 'Service engineering host', exact: true }),
    ).toHaveCount(0);
    await page.getByRole('button', { name: 'Shared backup host', exact: true }).click();
    expect(new URLSearchParams(new URL(page.url()).hash.split('?')[1]).get('asset')).toBe(
      backup.assetId,
    );
    await expect(
      page.getByRole('button', { name: 'on · Operations backup namespace', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('region', { name: 'Resource details' })).not.toContainText(
      'Engineering backup namespace',
    );
    await server.stop();
    server = await host(join(dir, 'db'), 'engineer', engineeringFile);
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'Shared backup host', exact: true })).toHaveCount(
      1,
    );
    await expect(
      page.getByRole('button', { name: 'Engineering backup namespace', exact: true }),
    ).toHaveCount(0);
    await expect(
      page.getByRole('button', { name: 'Operations backup namespace', exact: true }),
    ).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'DevOps hypervisor', exact: true })).toHaveCount(
      0,
    );
    await page.getByRole('button', { name: 'Shared backup host', exact: true }).click();
    await expect(
      page.getByRole('button', { name: 'on · Engineering backup namespace', exact: true }),
    ).toBeVisible();
    await expect(page.getByRole('region', { name: 'Resource details' })).not.toContainText(
      'Operations backup namespace',
    );
    await server.stop();
    server = await host(join(dir, 'db'), 'developer', developerFile);
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'Development VM', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Shared backup host', exact: true })).toHaveCount(
      0,
    );
    await page.goto(`${server.url}/#/?kind=3&actor=fixture-operator`);
    await expect(page.getByRole('button', { name: 'Shared backup host', exact: true })).toHaveCount(
      0,
    );
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('CSV draft revisions survive repeated previews on desktop and phone', async ({ page }) => {
  // Preview writes advance the revision; editing a draft must retain that fence and detect unrelated writes.
  for (const width of [1440, 390]) {
    const dir = await mkdtemp(join(tmpdir(), 'omloom-import-revision-'));
    const server = await host(dir);
    try {
      await page.setViewportSize({ width, height: 900 });
      await page.goto(server.url);
      if (width === 390) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Import inventory', exact: true });
      await dialog.getByLabel('Source name', { exact: true }).fill('first source');
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,name,other\nedge-1,Original name,Original alternative');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await expect(dialog).toContainText('Original name');
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,name,other\nedge-1,Revised name,Final name');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await expect(dialog).toContainText('Name: Revised name');
      await dialog.getByLabel('Source name', { exact: true }).fill('revised source');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await expect(dialog).toContainText('Name: Revised name');
      await dialog.getByLabel('CSV column', { exact: true }).fill('other');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      await expect(dialog).toContainText('Name: Final name');
      // Repeated valid drafts must not hit the former four-preview retention ceiling.
      for (let index = 0; index < 3; index++) {
        await dialog.getByLabel('Source name', { exact: true }).fill(`additional source ${index}`);
        await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
        await expect(
          dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
        ).toBeVisible();
        await expect(dialog).toContainText('Name: Final name');
      }
      await expect(page.getByRole('button', { name: 'Final name', exact: true })).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(page.getByRole('button', { name: 'Final name', exact: true })).toBeVisible();
      await expect(page.getByRole('button', { name: 'Original name', exact: true })).toHaveCount(0);
      await expect(page.getByRole('button', { name: 'Revised name', exact: true })).toHaveCount(0);
      if (!(await page.getByRole('button', { name: 'Import CSV', exact: true }).isVisible()))
        await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
      await dialog.getByLabel('Source name', { exact: true }).fill('concurrent source');
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,name\nedge-2,Before other edit');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(
        dialog.getByRole('heading', { name: 'Review 1 rows', exact: true }),
      ).toBeVisible();
      const other = await page.context().newPage();
      try {
        await other.goto(server.url);
        await create(other, 'Unrelated edit');
      } finally {
        await other.close();
      }
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,name\nedge-2,Conflicting draft');
      await dialog.getByRole('button', { name: 'Prepare preview', exact: true }).click();
      await expect(dialog.getByRole('alert')).toHaveText(
        'State changed or the allocation is already held. Reload and review your changes.',
      );
      await expect(
        dialog.getByRole('button', { name: 'Accept reviewed rows', exact: true }),
      ).toHaveCount(0);
    } finally {
      await server.stop();
      await rm(dir, { recursive: true, force: true });
    }
  }
});

test('CSV preview validates before acceptance and scope is selected by the server', async ({
  page,
}) => {
  // No browser login mock or API interception: both fixture hosts open real disk state.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-import-ui-'));
  let server = await host(dir);
  try {
    await page.goto(server.url);
    await expect(page.getByRole('heading', { name: 'Overview', exact: true })).toBeVisible();
    await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Source name').fill('rack-register');
    await dialog
      .getByLabel('CSV', { exact: true })
      .fill('external_id,name\nrouter-1,Imported edge');
    await dialog.getByRole('button', { name: 'Prepare preview' }).click();
    await expect(dialog).toContainText('Create new identity');
    await expect(page.getByRole('button', { name: 'Imported edge', exact: true })).toHaveCount(0);
    await dialog.getByRole('button', { name: 'Accept reviewed rows' }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole('button', { name: 'Imported edge', exact: true })).toBeVisible();
    await create(page, 'App VM', 'VIRTUAL_MACHINE');
    await server.stop();
    server = await host(dir, 'developer');
    await page.goto(server.url);
    await expect(page.getByRole('button', { name: 'App VM', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Imported edge', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Company fields', exact: true })).toHaveCount(0);
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});

test('selected roots survive view changes, personal save and reload', async ({ page }) => {
  // Saving a set of roots must not discard every root after the first or broaden scope.
  const dir = await mkdtemp(join(tmpdir(), 'omloom-root-set-'));
  const server = await host(dir);
  try {
    await page.goto(server.url);
    const firstRoot = await create(page, 'First scope host');
    const secondRoot = await create(page, 'Second scope VM', 'VIRTUAL_MACHINE');
    await create(page, 'Outside selection');
    await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
    await page.getByRole('checkbox', { name: 'Select First scope host', exact: true }).check();
    await page.getByRole('checkbox', { name: 'Select Second scope VM', exact: true }).check();
    await page.getByRole('button', { name: 'Use selected as scope', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Outside selection', exact: true })).toHaveCount(
      0,
    );
    await page
      .getByRole('navigation', { name: 'Views' })
      .getByRole('button', { name: 'Software & services', exact: true })
      .click();
    await expect(
      page.getByRole('heading', { name: 'No resources at this level in this view', exact: true }),
    ).toBeVisible();
    const scope = page.getByRole('button', {
      name: 'Selected scope: First scope host, Second scope VM',
      exact: true,
    });
    await expect(scope).toBeVisible();
    await page.getByRole('button', { name: 'Save view', exact: true }).click();
    await page.getByRole('dialog').getByLabel('Name', { exact: true }).fill('Two selected roots');
    await page.getByRole('button', { name: 'Save personal view', exact: true }).click();
    await expect(page.getByRole('dialog')).toBeHidden();
    await page.goto(server.url);
    await expect(
      page.getByRole('button', { name: 'Outside selection', exact: true }),
    ).toBeVisible();
    await openSavedView(page, 'Two selected roots');
    await expect(page).toHaveURL(/(?:\?|&)saved=/);
    await page.reload();
    await expect(
      page.getByRole('heading', { name: 'Software & services', exact: true }),
    ).toBeVisible();
    await expect(
      page.getByRole('heading', { name: 'No resources at this level in this view', exact: true }),
    ).toBeVisible();
    await expect(scope).toBeVisible();
    await page
      .getByRole('navigation', { name: 'Views' })
      .getByRole('button', { name: 'Overview', exact: true })
      .click();
    // Selected roots define the enclosing level; they are not their own children.
    await expect(
      page.getByRole('heading', { name: 'No resources at this level in this view', exact: true }),
    ).toBeVisible();
    const restored = new URLSearchParams(new URL(page.url()).hash.split('?')[1]);
    expect(restored.getAll('scope').sort()).toEqual([firstRoot.assetId, secondRoot.assetId].sort());
    expect(restored.getAll('scopeInc').sort()).toEqual(
      [firstRoot.incarnation, secondRoot.incarnation].sort(),
    );
    await expect(page.getByRole('button', { name: 'First scope host', exact: true })).toHaveCount(
      0,
    );
    await expect(page.getByRole('button', { name: 'Second scope VM', exact: true })).toHaveCount(0);
    await expect(page.getByRole('button', { name: 'Outside selection', exact: true })).toHaveCount(
      0,
    );
  } finally {
    await server.stop();
    await rm(dir, { recursive: true, force: true });
  }
});
