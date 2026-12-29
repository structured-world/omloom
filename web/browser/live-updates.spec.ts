import { test, expect, type Page } from '@playwright/test';
import { choose } from './choose.ts';
import { withFieldHost } from './field-host.ts';
import type { AssetRef, PhysicalComponentKind } from './messages.ts';
import { reportedRevision } from './reported-revision.ts';
import { sentRequest, textField, workspaceClient } from './workspace-client.ts';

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
    const { m, rpc } = workspaceClient(url);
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
    const { m, rpc } = workspaceClient(url);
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

/** Another person's change to the description of a resource. */
async function describe({ m, rpc, read }: ReturnType<typeof workspaceClient>, target: AssetRef, text: string) {
  const { revision } = (await read({ oneofKind: 'read', read: m.Read.create({ target }) }, target)).detail.item;
  await rpc({ oneofKind: 'write', write: m.Write.create({ target, expected: revision, kind: m.AssetKind.DEVICE, changes: [textField('description', text)] }) }, target);
}

test('a choice made without typing outlives another change to the same resource', async ({ page }) => {
  // Lists and checkboxes send no input event, and a newer revision builds the panel again.
  await withFieldHost(async url => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    const kept = page.getByRole('status').filter({ hasText: CHANGED });
    const open = () => details.getByText('Usable enclosure space and physical constraints', { exact: true }).click();
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await open();

    const kind = details.getByRole('combobox', { name: 'Known physical class', exact: true });
    await choose(kind, 'chassis');
    await describe(client, device, 'First foreign note');
    await expect(kept).toBeVisible();
    await expect(kind).toHaveValue('chassis');

    // Showing the current inventory gives the input up, so later changes appear by themselves.
    await kept.getByRole('button', { name: 'Show current inventory', exact: true }).click();
    await expect(details.getByText('First foreign note', { exact: true })).toBeVisible();
    await expect(kept).toHaveCount(0);
    await open();
    await expect(kind).toHaveValue('unspecified');
    await describe(client, device, 'Second foreign note');
    await expect(details.getByText('Second foreign note', { exact: true })).toBeVisible();

    await open();
    const dimensions = details.getByRole('checkbox', { name: 'Usable enclosure dimensions are known', exact: true });
    await dimensions.click();
    await describe(client, device, 'Third foreign note');
    await expect(kept).toBeVisible();
    await expect(dimensions).toBeChecked();
  });
});

test('an open panel shows what another person recorded in it', async ({ page }) => {
  // These records have their own revisions, so the resource itself stays unchanged.
  await withFieldHost(async url => {
    const { m, rpc, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const define = (basis: string, componentKind: PhysicalComponentKind) => rpc({ oneofKind: 'physical', physical: m.Physical.create({ action: { oneofKind: 'define', define: { definition: m.PhysicalDefinition.create({ target: device, basis, componentKind }) } } }) });
    const position = (structuralKey: string, name: string) => rpc({ oneofKind: 'physical', physical: m.Physical.create({ action: { oneofKind: 'position', position: { owner: device, structuralKey, name, componentKind: m.PhysicalComponentKind.DISK } } }) });
    await define('First survey', m.PhysicalComponentKind.CHASSIS);
    await position('bay/1', 'First bay');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details.getByText('Usable enclosure space and physical constraints', { exact: true }).click();
    const basis = details.getByLabel('Measurement or specification source', { exact: true });
    await expect(basis).toHaveValue('First survey');
    await details.getByText('Component positions and bays', { exact: true }).click();
    await expect(details.getByRole('button', { name: 'First bay', exact: true })).toBeVisible();

    await define('Second survey', m.PhysicalComponentKind.CHASSIS);
    await expect(basis).toHaveValue('Second survey');
    await position('bay/2', 'Second bay');
    await expect(details.getByRole('button', { name: 'Second bay', exact: true })).toBeVisible();
    await expect(basis).toBeVisible();
  });
});

test('an opened cable shows the end another person recorded', async ({ page }) => {
  // The list is read by a button, so nothing else would replace it.
  await withFieldHost(async url => {
    const { m, rpc, create } = workspaceClient(url);
    const cable = await create(m.AssetKind.CABLE, 'Shared cable');
    const end = (name: string) => rpc({ oneofKind: 'physical', physical: m.Physical.create({ action: { oneofKind: 'cableEnd', cableEnd: { cable, end: m.PhysicalCableEnd.create({ key: name, name, basis: 'Read from the label' }) } } }) });
    await end('near');
    const ends = page.getByRole('region', { name: 'Cable ends', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${cable.assetId}&incarnation=${cable.incarnation}`);
    await ends.getByRole('button', { name: 'Inspect named cable ends', exact: true }).click();
    await expect(ends.getByRole('button', { name: 'Edit end: near', exact: true })).toBeVisible();

    await end('far');
    await expect(ends.getByRole('button', { name: 'Edit end: far', exact: true })).toBeVisible();
  });
});

test('shown memberships include the one another person recorded', async ({ page }) => {
  await withFieldHost(async url => {
    const { m, rpc, create } = workspaceClient(url);
    const vm = await create(m.AssetKind.VIRTUAL_MACHINE, 'Shared VM');
    const join = (name: string) => rpc({ oneofKind: 'segment', segment: m.Segment.create({ name, participants: [{ subject: vm }] }) });
    await join('First segment');
    const panel = page.getByRole('region', { name: 'L2 participation', exact: true });
    await page.goto(`${url}/#/?asset=${vm.assetId}&incarnation=${vm.incarnation}`);
    await panel.getByRole('button', { name: 'Show memberships', exact: true }).click();
    await expect(panel.getByRole('button', { name: 'First segment', exact: true })).toBeVisible();

    await join('Second segment');
    await expect(panel.getByRole('button', { name: 'Second segment', exact: true })).toBeVisible();
  });
});

test('an open scene gains the device another person installed', async ({ page }) => {
  await withFieldHost(async url => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'Shared rack');
    const install = async (name: string) => {
      const device = await create(m.AssetKind.DEVICE, name);
      await rpc({ oneofKind: 'relation', relation: m.Relationship.create({ relation: { from: device, to: rack, kind: m.RelationKind.INSTALLED_IN } }) });
    };
    await install('First server');
    await page.goto(`${url}/#/?view=2&scope=${rack.assetId}&scopeInc=${rack.incarnation}`);
    await page.getByRole('button', { name: '3D scene', exact: true }).click();
    const scene = page.getByRole('region', { name: 'Physical 3D workspace', exact: true });
    await scene.getByRole('button', { name: 'First server', exact: true }).click();

    await install('Second server');
    await expect(scene.getByRole('button', { name: 'Second server', exact: true })).toBeVisible();
    await expect(scene.getByRole('button', { name: 'First server', exact: true })).toHaveAttribute('aria-pressed', 'true');
  });
});

test('a checked power path answers for the inventory on the page', async ({ page }) => {
  await withFieldHost(async url => {
    const { m, rpc, create, revision } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Server with two inputs');
    const connect = async (name: string) => {
      const input = await create(m.AssetKind.PORT, name);
      await rpc({ oneofKind: 'relation', relation: m.Relationship.create({ relation: { from: device, to: input, kind: m.RelationKind.POWERED_BY } }) });
    };
    await connect('PSU connector one');
    await connect('PSU connector two');
    const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
    const result = panel.getByRole('region', { name: 'Power path result', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await panel.getByText('Compare recorded power paths', { exact: true }).click();
    for (const [index, name] of ['PSU connector one', 'PSU connector two'].entries()) {
      const change = panel.getByRole('button', { name: `Change input ${'AB'[index]}`, exact: true });
      if (await change.isVisible()) continue;
      await panel.getByRole('region', { name: `Input feed ${index + 1}`, exact: true }).getByRole('button', { name, exact: true }).click();
    }
    await panel.getByRole('button', { name: 'Check power path separation', exact: true }).click();
    await expect(result).toContainText(`Inventory revision ${await revision()}`);

    // An unrelated resource leaves the panel in place, and its answer may still have changed.
    await create(m.AssetKind.DEVICE, 'Unrelated server');
    await expect(result).toContainText(`Inventory revision ${await revision()}`);
  });
});

test('a position keeps the class chosen before another change', async ({ page }) => {
  // The list sends no input event, so the page learns of the choice only from the form.
  await withFieldHost(async url => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    const kept = page.getByRole('status').filter({ hasText: CHANGED });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details.getByText('Component positions and bays', { exact: true }).click();
    const kind = details.getByRole('combobox', { name: 'Declared component class', exact: true });
    await choose(kind, 'disk');
    await describe(client, device, 'Foreign note');
    await expect(kept).toBeVisible();
    await expect(kind).toHaveValue('disk');
  });
});

test('input that began during a background read is kept', async ({ page }) => {
  // The read starts without unsaved input, and its answer would replace the panel being edited.
  await withFieldHost(async url => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    const kept = page.getByRole('status').filter({ hasText: CHANGED });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details.getByText('Usable enclosure space and physical constraints', { exact: true }).click();
    const kind = details.getByRole('combobox', { name: 'Known physical class', exact: true });
    await expect(kind).toHaveValue('unspecified');

    let answer = () => {};
    const released = new Promise<void>(resolve => { answer = resolve; });
    let delayed = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      if (sentRequest(route).command.oneofKind === 'read') {
        delayed++;
        await released;
      }
      await route.continue();
    });
    await describe(client, device, 'Foreign note');
    await expect.poll(() => delayed).toBe(1);
    await choose(kind, 'chassis');
    const answered = page.waitForResponse(response => response.url().endsWith('/Call') && sentRequest(response.request()).command.oneofKind === 'read');
    answer();
    await (await answered).finished();
    await expect(kept).toBeVisible();
    await expect(kind).toHaveValue('chassis');
    await expect(details.getByText('Foreign note', { exact: true })).toHaveCount(0);

    await kept.getByRole('button', { name: 'Show current inventory', exact: true }).click();
    await expect(details.getByText('Foreign note', { exact: true })).toBeVisible();
    await expect(kept).toHaveCount(0);
  });
});

test('a chosen power input outlives another change until the paths are checked', async ({ page }) => {
  // The inputs are chosen with buttons, and only a checked pair is restored afterwards.
  await withFieldHost(async url => {
    const client = workspaceClient(url);
    const { m, rpc, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Server with two inputs');
    for (const name of ['PSU connector one', 'PSU connector two']) {
      const input = await create(m.AssetKind.PORT, name);
      await rpc({ oneofKind: 'relation', relation: m.Relationship.create({ relation: { from: device, to: input, kind: m.RelationKind.POWERED_BY } }) });
    }
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    const kept = page.getByRole('status').filter({ hasText: CHANGED });
    const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
    const input = (number: number, name: string) => panel.getByRole('region', { name: `Input feed ${number}`, exact: true }).getByRole('button', { name, exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await panel.getByText('Compare recorded power paths', { exact: true }).click();

    await input(1, 'PSU connector one').click();
    await describe(client, device, 'First foreign note');
    await expect(kept).toBeVisible();
    await expect(input(1, 'Change input A')).toBeVisible();

    await input(2, 'PSU connector two').click();
    await panel.getByRole('button', { name: 'Check power path separation', exact: true }).click();
    await expect(details.getByText('First foreign note', { exact: true })).toBeVisible();
    await expect(kept).toHaveCount(0);
    await expect(input(1, 'Change input A')).toBeVisible();
    await expect(input(2, 'Change input B')).toBeVisible();
  });
});

for (const width of [1440, 390]) {
  test(`a form reports only changes made after its page was read at ${width}px`, async ({ page }) => {
    // The report of a person's own save can arrive after they opened the next form.
    await withFieldHost(async (url: string) => {
      const { m, rpc, revision } = workspaceClient(url);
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
      const { m, rpc } = workspaceClient(url);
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
      const { m, rpc } = workspaceClient(url);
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
