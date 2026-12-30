import { test, expect } from '@playwright/test';
import { readFile } from 'node:fs/promises';
import { withFieldHost } from './field-host.ts';
import { sentRequest, workspaceClient } from './workspace-client.ts';

for (const width of [1440, 390])
  test(`refresh selected preview after an independent inventory change at ${width}px`, async ({
    page,
  }) => {
    // An explicit refresh must obtain current bytes even when the list is stale.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      const target = (
        await rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Before change' } }],
          }),
        })
      ).mutation.targets[0];
      if (width === 390) {
        for (let index = 0; index < 25; index++)
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              kind: m.AssetKind.DEVICE,
              changes: [{ name: 'name', value: { oneofKind: 'text', text: `A filler ${index}` } }],
            }),
          });
      }
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      if (width === 390) {
        await page.getByRole('button', { name: 'Select', exact: true }).click();
        await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      }
      await page.getByRole('checkbox', { name: 'Select Before change', exact: true }).check();
      await page.getByRole('button', { name: 'Fields and preview', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Fields and preview' });
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          target,
          expected: 1n,
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'After change' } }],
        }),
      });
      await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
      await expect(dialog.getByRole('alert')).toBeVisible();
      await expect(
        dialog.getByRole('button', { name: 'Download CSV', exact: true }),
      ).toBeDisabled();
      await dialog.getByRole('button', { name: 'Refresh preview', exact: true }).click();
      await expect(dialog.getByLabel('CSV preview')).toContainText('After change');
      await expect(dialog.getByRole('alert')).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
      await expect(dialog.getByLabel('CSV preview')).toContainText('After change');
      await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'Download selected (1)', exact: true }),
      ).toBeDisabled();
      await page.getByRole('button', { name: 'Refresh selection', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'Download selected (1)', exact: true }),
      ).toBeEnabled();
      if (width === 390)
        await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      await expect(
        page.getByRole('checkbox', { name: 'Select After change', exact: true }),
      ).toBeChecked();
      const refreshed = page.waitForEvent('download');
      await page.getByRole('button', { name: 'Download selected (1)', exact: true }).click();
      expect(await readFile(await (await refreshed).path(), 'utf8')).toContain('After change');
    });
  });

test('plain preview keeps prepared bytes after inventory changes', async ({ page }) => {
  // Only an explicit refresh or changed settings may replace prepared bytes.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const target = (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Original name' } }],
        }),
      })
    ).mutation.targets[0];
    await page.goto(url);
    await page.getByRole('checkbox', { name: 'Select Original name', exact: true }).check();
    await page.getByRole('button', { name: 'Fields and preview', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Fields and preview' });
    await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
    await expect(dialog.getByLabel('CSV preview')).toContainText('Original name');
    const original = (await dialog.getByLabel('CSV preview').textContent())!;
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        target,
        expected: 1n,
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Updated name' } }],
      }),
    });
    let reruns = 0;
    page.on('request', (request) => {
      if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return;
      // The tree beside the list reads its open levels again after any change.
      if (sentRequest(request).command.oneofKind !== 'browse') reruns++;
    });
    await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
    await expect(dialog.getByLabel('CSV preview')).toHaveText(original.trimEnd());
    const download = page.waitForEvent('download');
    await dialog.getByRole('button', { name: 'Download CSV', exact: true }).click();
    expect(await readFile(await (await download).path(), 'utf8')).toBe(original);
    expect(reruns).toBe(0);
    await dialog.getByRole('button', { name: 'Refresh preview', exact: true }).click();
    await expect(dialog.getByLabel('CSV preview')).toContainText('Updated name');
  });
});

for (const width of [1440, 390])
  test(`exact selected export across pages at ${width}px`, async ({ page }) => {
    // Two equal names and a third resource on the next page must retain their
    // identities; preview and repeated download must reuse the prepared file.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      async function create(name: string) {
        return (
          await rpc({
            oneofKind: 'write',
            write: m.Write.create({
              kind: m.AssetKind.DEVICE,
              changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
            }),
          })
        ).mutation.targets[0];
      }
      const first = await create('A duplicate');
      const second = await create('A duplicate');
      for (let index = 0; index < 24; index++)
        await create(`Middle ${String(index).padStart(2, '0')}`);
      const last = await create('Z selected');
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await expect(page.getByText('27 resources', { exact: false })).toBeVisible();
      if (width === 390) await page.getByRole('button', { name: 'Select', exact: true }).click();
      const duplicates = page.getByRole('checkbox', { name: /^Select A duplicate/ });
      await expect(duplicates).toHaveCount(2);
      await duplicates.nth(0).check();
      await duplicates.nth(1).check();
      await page.getByRole('button', { name: 'Next page →', exact: true }).click();
      await page.getByRole('checkbox', { name: /^Select Z selected/ }).check();
      await expect(page.getByText('3 selected', { exact: true })).toBeVisible();
      await page.getByText('Inspect selection (3)', { exact: true }).click();
      await expect(page.getByRole('button', { name: /^Remove A duplicate/ })).toHaveCount(2);
      const direct = page.waitForEvent('download');
      await page.getByRole('button', { name: 'Download selected (3)', exact: true }).click();
      const csv = await readFile(await (await direct).path(), 'utf8');
      for (const target of [first, second, last])
        expect(csv).toContain(`${target.assetId},${target.incarnation},`);
      expect(csv).not.toContain('Middle ');
      expect(csv.trimEnd().split('\n')).toHaveLength(4);
      const settings = page.getByRole('button', { name: 'Fields and preview', exact: true });
      await settings.click();
      const dialog = page.getByRole('dialog', { name: 'Fields and preview' });
      await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
      await expect(dialog.getByText(/^Prepared 3 resources/)).toBeVisible();
      const preview = await dialog.getByLabel('CSV preview').textContent();
      expect(preview).toBe(csv);
      let reruns = 0;
      page.on('request', (request) => {
        if (request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) reruns++;
      });
      for (let attempt = 0; attempt < 2; attempt++) {
        const event = page.waitForEvent('download');
        await dialog.getByRole('button', { name: 'Download CSV', exact: true }).click();
        expect(await readFile(await (await event).path(), 'utf8')).toBe(preview);
      }
      expect(reruns).toBe(0);
      await dialog.getByRole('checkbox', { name: 'Description', exact: true }).uncheck();
      await expect(
        dialog.getByRole('button', { name: 'Download CSV', exact: true }),
      ).toBeDisabled();
      await dialog.getByRole('button', { name: 'Preview CSV', exact: true }).click();
      await expect(dialog.getByLabel('CSV preview')).toBeVisible();
      expect((await dialog.getByLabel('CSV preview').textContent())!.split('\n')[0]).not.toContain(
        'description',
      );
      await dialog.getByRole('button', { name: 'Close dialog', exact: true }).click();
      await expect(dialog).toBeHidden();
      await expect(settings).toBeFocused();
      await page.getByRole('button', { name: 'First page', exact: true }).click();
      await expect(
        page.getByRole('checkbox', { name: /^Select A duplicate/ }).nth(0),
      ).toBeChecked();
      await expect(
        page.getByRole('checkbox', { name: /^Select A duplicate/ }).nth(1),
      ).toBeChecked();
      await page.getByRole('button', { name: 'Use selected as scope', exact: true }).click();
      await expect(page.getByRole('button', { name: /^Download selected/ })).toHaveCount(0);
      await page.goto(url);
      await expect(page.getByText('27 resources', { exact: false })).toBeVisible();
      if (width === 390) {
        await page.getByRole('button', { name: 'Select', exact: true }).click();
      }
      await page
        .getByRole('checkbox', { name: /^Select A duplicate/ })
        .nth(0)
        .check();
      await page.getByRole('button', { name: 'Clear selection', exact: true }).click();
      await expect(page.getByRole('button', { name: /^Download selected/ })).toHaveCount(0);
    });
  });

test('a late selected export cannot download after its selection is cleared', async ({ page }) => {
  // The actual server prepares the bytes, but a delayed response must not
  // download once the user removes the selection that authorized the request.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Selected device' } }],
      }),
    });
    await page.goto(url);
    await page.getByRole('checkbox', { name: /^Select Selected device/ }).check();
    const ready = Promise.withResolvers<void>();
    const gate = Promise.withResolvers<void>();
    const done = Promise.withResolvers<void>();
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (request.command.oneofKind !== 'export') return route.continue();
      const response = await route.fetch();
      ready.resolve();
      await gate.promise;
      try {
        await route.fulfill({ response });
      } catch (error) {
        if (!route.request().failure()) throw error;
      } finally {
        done.resolve();
      }
    });
    let downloads = 0;
    page.on('download', () => downloads++);
    await page.getByRole('button', { name: 'Download selected (1)', exact: true }).click();
    await ready.promise;
    await page.getByRole('button', { name: 'Clear selection', exact: true }).click();
    gate.resolve();
    await done.promise;
    await expect(page.getByRole('button', { name: /^Download selected/ })).toHaveCount(0);
    expect(downloads).toBe(0);
  });
});
