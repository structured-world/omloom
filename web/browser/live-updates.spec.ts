import { test, expect, type Page } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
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

/** One gRPC-Web message and an OK trailer, after which the browser connects again. */
function streamed(message: Uint8Array) {
  const frame = (flag: number, body: Uint8Array) => {
    const head = Buffer.alloc(5);
    head.writeUInt8(flag, 0);
    head.writeUInt32BE(body.length, 1);
    return Buffer.concat([head, body]);
  };
  return Buffer.concat([frame(0, message), frame(0x80, Buffer.from('grpc-status:0\r\n'))]);
}

for (const width of [1440, 390]) {
  test(`a form reports only changes made after its page was read at ${width}px`, async ({ page }) => {
    // The report of a person's own save can arrive after they opened the next form.
    await withFieldHost(async (url: string) => {
      const { m, rpc, revision } = await workspaceClient(url);
      let reported = await revision();
      await page.route('**/omloom.workspace.v1.Workspace/Watch', route => route.fulfill({
        contentType: 'application/grpc-web+proto',
        body: streamed(m.InventoryRevision.toBinary(m.InventoryRevision.create({ revision: reported })))
      }));
      const report = async () => {
        reported = await revision();
        // The second answer proves that the first one was handled.
        for (let i = 0; i < 2; i++) await page.waitForResponse(response => response.url().endsWith('/Watch'));
      };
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
