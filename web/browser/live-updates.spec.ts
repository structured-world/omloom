import { test, expect, type Page } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
import { reportedRevision } from './reported-revision.ts';
import { workspaceClient } from './workspace-client.ts';

const CHANGED = 'The inventory changed. Your input is kept; review it before saving.';

async function record(page: Page, name: string) {
  await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
  const dialog = page.getByRole('dialog');
  await dialog.getByLabel('Name', { exact: true }).fill(name);
  await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
  await expect(dialog).toBeHidden();
  await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
  await expect(page.getByRole('button', { name, exact: true })).toBeVisible();
}

test('a restored connection brings the current list and submits nothing again', async ({ page }) => {
  // Sending an interrupted change again without the person could record it twice.
  await withFieldHost(async url => {
    const { m, rpc } = await workspaceClient(url);
    await page.route('**/omloom.workspace.v1.Workspace/Watch', route => route.abort('connectionrefused'));
    await page.goto(url);
    const lost = page.getByRole('status').filter({ hasText: 'Connection lost.' });
    await expect(lost).toBeVisible();

    let submitted = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      const bytes = route.request().postDataBuffer()!;
      const { command } = m.Request.fromBinary(bytes.subarray(5, 5 + bytes.readUInt32BE(1)));
      if (command.oneofKind !== 'write') return route.continue();
      submitted++;
      await route.abort('connectionreset');
    });
    await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
    const dialog = page.getByRole('dialog');
    await dialog.getByLabel('Name', { exact: true }).fill('Interrupted host');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    await rpc({ oneofKind: 'write', write: m.Write.create({ kind: m.AssetKind.DEVICE, changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Foreign host' } }] }) });

    await page.unroute('**/omloom.workspace.v1.Workspace/Watch');
    await expect(lost).toHaveCount(0, { timeout: 15_000 });
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Interrupted host');
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Foreign host', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Interrupted host', exact: true })).toHaveCount(0);
    expect(submitted).toBe(1);
  });
});

test('a hidden page closes its connection and catches up when shown', async ({ page }) => {
  // Forgotten tabs would otherwise use up the streams the host can hold.
  await withFieldHost(async url => {
    const { m, rpc } = await workspaceClient(url);
    const show = (visible: boolean) => page.evaluate(hidden => {
      Object.defineProperty(document, 'hidden', { configurable: true, value: hidden });
      document.dispatchEvent(new Event('visibilitychange'));
    }, !visible);
    const add = (name: string) => rpc({ oneofKind: 'write', write: m.Write.create({ kind: m.AssetKind.DEVICE, changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }] }) });
    await add('Known host');
    let opened = 0;
    page.on('request', request => { if (request.url().endsWith('/Watch')) opened++; });
    const connected = page.waitForResponse(response => response.url().endsWith('/Watch'));
    await page.goto(url);
    await connected;
    await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();
    const closed = page.waitForEvent('requestfailed', request => request.url().endsWith('/Watch'));
    await show(false);
    await closed;
    await add('Host added meanwhile');
    // Longer than the first reconnection delay.
    await page.waitForTimeout(2500);
    expect(opened).toBe(1);
    await expect(page.getByRole('button', { name: 'Host added meanwhile', exact: true })).toHaveCount(0);
    await show(true);
    await expect(page.getByRole('button', { name: 'Host added meanwhile', exact: true })).toBeVisible();
    expect(opened).toBe(2);
  });
});

for (const width of [1440, 390]) {
  test(`a form reports only changes made after its page was read at ${width}px`, async ({ page }) => {
    // The report of a person's own save can arrive after they opened the next form.
    await withFieldHost(async (url: string) => {
      const { m, rpc, revision } = await workspaceClient(url);
      const report = await reportedRevision(page, revision => m.InventoryRevision.toBinary({ revision }), revision);
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await record(page, 'Own host');

      const dialog = page.getByRole('dialog');
      await page.getByRole('button', { name: 'Add filter', exact: true }).click();
      await expect(dialog).toBeVisible();
      await report();
      await expect(dialog.getByText(CHANGED, { exact: true })).toHaveCount(0);
      await page.getByRole('button', { name: 'Close dialog', exact: true }).click();

      // The server records an import preview, which moves the revision as well.
      if (width === 390) await page.getByRole('button', { name: 'More', exact: true }).click();
      await page.getByRole('button', { name: 'Import CSV', exact: true }).click();
      await dialog.getByLabel('Source name').fill('rack-register');
      await dialog.getByLabel('CSV', { exact: true }).fill('external_id,name\nrouter-1,Imported edge');
      const before = await revision();
      await dialog.getByRole('button', { name: 'Prepare preview' }).click();
      await expect(dialog).toContainText('Create new identity');
      expect(await revision()).toBeGreaterThan(before);
      await report();
      await expect(dialog.getByText(CHANGED, { exact: true })).toHaveCount(0);

      await rpc({ oneofKind: 'write', write: m.Write.create({ kind: m.AssetKind.DEVICE, changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Foreign host' } }] }) });
      await report();
      await expect(dialog.getByText(CHANGED, { exact: true })).toBeVisible();
    });
  });

  test(`a list that could not be refreshed says so at ${width}px`, async ({ page }) => {
    // Nobody asked for the background read, so its failure has no other sign.
    await withFieldHost(async (url: string) => {
      const { m, rpc } = await workspaceClient(url);
      const add = (name: string) => rpc({ oneofKind: 'write', write: m.Write.create({ kind: m.AssetKind.DEVICE, changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }] }) });
      await add('Known host');
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();

      let refused = 0;
      await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
        const bytes = route.request().postDataBuffer()!;
        const { command } = m.Request.fromBinary(bytes.subarray(5, 5 + bytes.readUInt32BE(1)));
        if (command.oneofKind !== 'query') return route.continue();
        refused++;
        await route.fulfill({ headers: { 'content-type': 'application/grpc-web+proto', 'grpc-status': '8', 'grpc-message': 'busy' } });
      });
      await add('Missed host');
      const outdated = page.getByRole('status').filter({ hasText: 'The inventory changed after this page was read.' });
      await expect(outdated).toBeVisible();
      expect(refused).toBeGreaterThan(0);
      await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();

      await page.unrouteAll({ behavior: 'wait' });
      await outdated.getByRole('button', { name: 'Show current inventory', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Missed host', exact: true })).toBeVisible();
      await expect(outdated).toHaveCount(0);
    });
  });

  test(`another person's change appears without a refresh and leaves an open form alone at ${width}px`, async ({ page }) => {
    // The list waits for the form: replacing it would pull the page from under the input.
    await withFieldHost(async (url: string) => {
      const { m, rpc } = await workspaceClient(url);
      const add = (name: string) => rpc({ oneofKind: 'write', write: m.Write.create({ kind: m.AssetKind.DEVICE, changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }] }) });
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await record(page, 'Own host');
      await add('First foreign host');
      await expect(page.getByRole('button', { name: 'First foreign host', exact: true })).toBeVisible();

      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill('Unfinished host');
      await add('Second foreign host');
      await expect(dialog.getByText(CHANGED, { exact: true })).toBeVisible();
      await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Unfinished host');
      await expect(page.getByText('Second foreign host', { exact: true })).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Second foreign host', exact: true })).toBeVisible();
    });
  });
}
