import { test, expect, type Page } from '@playwright/test';
import { choose } from './choose.ts';
import { withFieldHost } from './field-host.ts';
import type { AssetRef, PhysicalComponentKind } from './messages.ts';
import { treeRow } from './navigation.ts';
import { reportedRevision } from './reported-revision.ts';
import { sentRequest, textField, textOf, workspaceClient } from './workspace-client.ts';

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

test('a restored connection brings the current list and submits nothing again', async ({
  page,
}) => {
  // Sending an interrupted change again without the person could record it twice.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    await page.route('**/omloom.workspace.v1.Workspace/Watch', (route) =>
      route.abort('connectionrefused'),
    );
    await page.goto(url);
    const lost = page.getByRole('status').filter({ hasText: 'Connection lost.' });
    await expect(lost).toBeVisible();

    let submitted = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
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
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.DEVICE,
        changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Foreign host' } }],
      }),
    });

    await page.unroute('**/omloom.workspace.v1.Workspace/Watch');
    await expect(lost).toHaveCount(0);
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Interrupted host');
    await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Foreign host', exact: true })).toBeVisible();
    await expect(page.getByRole('button', { name: 'Interrupted host', exact: true })).toHaveCount(
      0,
    );
    expect(submitted).toBe(1);
  });
});

test('a hidden page closes its connection and catches up when shown', async ({ page }) => {
  // Forgotten tabs would otherwise use up the streams the host can hold.
  await withFieldHost(async (url) => {
    const { m, rpc } = workspaceClient(url);
    const show = (visible: boolean) =>
      page.evaluate((hidden) => {
        Object.defineProperty(document, 'hidden', { configurable: true, value: hidden });
        document.dispatchEvent(new Event('visibilitychange'));
      }, !visible);
    const add = (name: string) =>
      rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
        }),
      });
    await add('Known host');
    let opened = 0;
    page.on('request', (request) => {
      if (request.url().endsWith('/Watch')) opened++;
    });
    const connected = page.waitForResponse((response) => response.url().endsWith('/Watch'));
    await page.clock.install();
    await page.goto(url);
    await connected;
    await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();
    const closed = page.waitForEvent('requestfailed', (request) =>
      request.url().endsWith('/Watch'),
    );
    await show(false);
    await closed;
    await add('Host added meanwhile');
    // Any planned reconnection comes due, and its request would precede this one.
    await page.clock.fastForward('10:00');
    await page.evaluate(() => fetch('/').then((response) => response.text()));
    expect(opened).toBe(1);
    await expect(
      page.getByRole('button', { name: 'Host added meanwhile', exact: true }),
    ).toHaveCount(0);
    await show(true);
    await expect(
      page.getByRole('button', { name: 'Host added meanwhile', exact: true }),
    ).toBeVisible();
    expect(opened).toBe(2);
  });
});

/** Another person's change to the description of a resource. */
async function describe(
  { m, rpc, read }: ReturnType<typeof workspaceClient>,
  target: AssetRef,
  text: string,
) {
  const { revision } = (await read({ oneofKind: 'read', read: m.Read.create({ target }) }, target))
    .detail.item;
  await rpc(
    {
      oneofKind: 'write',
      write: m.Write.create({
        target,
        expected: revision,
        kind: m.AssetKind.DEVICE,
        changes: [textField('description', text)],
      }),
    },
    target,
  );
}

/** Neither the page nor an open form says that it is behind the inventory. */
const outdated = (page: Page) =>
  page.getByRole('status').filter({ hasText: 'The inventory changed' });

test('a choice made without typing outlives another change to the same resource', async ({
  page,
}) => {
  // Lists and checkboxes send no input event, and the newer resource is shown around them.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details
      .getByText('Usable enclosure space and physical constraints', { exact: true })
      .click();

    const kind = details.getByRole('combobox', { name: 'Known physical class', exact: true });
    await choose(kind, 'chassis');
    await describe(client, device, 'First foreign note');
    await expect(details.getByText('First foreign note', { exact: true })).toBeVisible();
    await expect(kind).toHaveValue('chassis');

    const dimensions = details.getByRole('checkbox', {
      name: 'Usable enclosure dimensions are known',
      exact: true,
    });
    await dimensions.click();
    await describe(client, device, 'Second foreign note');
    await expect(details.getByText('Second foreign note', { exact: true })).toBeVisible();
    await expect(dimensions).toBeChecked();
    await expect(kind).toHaveValue('chassis');
    await expect(outdated(page)).toHaveCount(0);
  });
});

test('unfinished input takes in what another person records around it', async ({ page }) => {
  // The form saves whole facts, so a value it never showed would be overwritten unseen.
  await withFieldHost(async (url) => {
    const { m, rpc, read, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const Kind = m.PhysicalComponentKind;
    const facts = async () =>
      (
        await read(
          {
            oneofKind: 'physical',
            physical: m.Physical.create({
              action: { oneofKind: 'read', read: { enclosure: device, occupants: false } },
            }),
          },
          device,
        )
      ).physical.definitions;
    const define = async (
      basis: string,
      componentKind: PhysicalComponentKind,
      mounting: string,
    ) => {
      const definition = m.PhysicalDefinition.create({
        target: device,
        basis,
        componentKind,
        mounting,
      });
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({ action: { oneofKind: 'define', define: { definition } } }),
      });
    };
    await define('First survey', Kind.CHASSIS, 'rail');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details
      .getByText('Usable enclosure space and physical constraints', { exact: true })
      .click();
    const basis = details.getByLabel('Measurement or specification source', { exact: true });
    const kind = details.getByRole('combobox', { name: 'Known physical class', exact: true });
    await expect(basis).toHaveValue('First survey');
    await basis.fill('My own survey');

    await define('First survey', Kind.DISK, 'rail');
    await expect(kind).toHaveValue('disk');
    await expect(basis).toHaveValue('My own survey');
    await expect(basis).toBeFocused();
    await expect(details.getByText('These fields were also changed elsewhere.')).toHaveCount(0);

    // The same field from two people is a decision, and later changes elsewhere keep it open.
    await define('Second survey', Kind.DISK, 'rail');
    const recorded = details.getByText(
      'Measurement or specification source is now recorded as: Second survey',
    );
    await expect(recorded).toBeVisible();
    await define('Second survey', Kind.DOCK, 'rail');
    await expect(kind).toHaveValue('dock');
    await expect(recorded).toBeVisible();
    await expect(basis).toHaveValue('My own survey');
    await expect(basis).toBeFocused();

    await details
      .getByRole('button', {
        name: 'Use recorded value for Measurement or specification source',
        exact: true,
      })
      .click();
    await expect(basis).toHaveValue('Second survey');
    await expect(recorded).toHaveCount(0);

    await basis.fill('Agreed survey');
    await details.getByRole('button', { name: 'Save physical facts', exact: true }).click();
    await expect(
      page.getByRole('status').filter({ hasText: 'Physical facts saved' }),
    ).toBeVisible();
    const [saved] = await facts();
    expect([saved?.basis, saved?.componentKind, saved?.mounting]).toEqual([
      'Agreed survey',
      Kind.DOCK,
      'rail',
    ]);
  });
});

test('saving one panel or refreshing keeps unfinished input in the others', async ({ page }) => {
  // The page reads the resource again after a save, and the other panels stay open meanwhile.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details
      .getByText('Usable enclosure space and physical constraints', { exact: true })
      .click();
    const basis = details.getByLabel('Measurement or specification source', { exact: true });
    await basis.fill('Unfinished survey');
    await details.getByText('Component positions and bays', { exact: true }).click();
    await details
      .getByRole('textbox', { name: 'Structural position key', exact: true })
      .fill('bay/1');
    await details.getByRole('textbox', { name: 'Position name', exact: true }).fill('First bay');
    await choose(
      details.getByRole('combobox', { name: 'Declared component class', exact: true }),
      'disk',
    );
    await details.getByRole('button', { name: 'Create structural position', exact: true }).click();
    await expect(
      page.getByRole('status').filter({ hasText: 'Physical position saved.' }),
    ).toBeVisible();
    await expect(details.getByRole('button', { name: 'First bay', exact: true })).toBeVisible();
    await expect(basis).toHaveValue('Unfinished survey');

    const read = page.waitForResponse(
      (response) =>
        response.url().endsWith('/Call') &&
        sentRequest(response.request()).command.oneofKind === 'read',
    );
    await page.getByRole('button', { name: 'Refresh', exact: true }).click();
    await (await read).finished();
    await expect(page.getByRole('button', { name: 'Refresh', exact: true })).toBeEnabled();
    await expect(basis).toHaveValue('Unfinished survey');
  });
});

test('an edited resource takes in what another person records in it', async ({ page }) => {
  // Saving against the revision the dialog was opened on would refuse the whole input.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, rpc, read, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const current = async () =>
      (await read({ oneofKind: 'read', read: m.Read.create({ target: device }) }, device)).detail
        .item;
    const change = async (...changes: ReturnType<typeof textField>[]) => {
      const { revision } = await current();
      await rpc(
        {
          oneofKind: 'write',
          write: m.Write.create({
            target: device,
            expected: revision,
            kind: m.AssetKind.DEVICE,
            changes,
          }),
        },
        device,
      );
    };
    await page.goto(`${url}/#/?asset=${device.assetId}&incarnation=${device.incarnation}`);
    await page
      .getByRole('region', { name: 'Resource details', exact: true })
      .getByRole('button', { name: 'Edit resource', exact: true })
      .click();
    const dialog = page.getByRole('dialog', { name: 'Edit resource', exact: true });
    const name = dialog.getByLabel('Name', { exact: true });
    await choose(dialog.getByRole('combobox', { name: 'Name change', exact: true }), 'Set');
    await name.fill('Typed name');

    await change(textField('serial', 'SN-1'), textField('description', 'Foreign note'));
    await expect(dialog.getByLabel('Serial number', { exact: true })).toHaveValue('SN-1');
    await expect(dialog.getByLabel('Description', { exact: true })).toHaveValue('Foreign note');
    await expect(name).toHaveValue('Typed name');
    await expect(outdated(page)).toHaveCount(0);

    await change(textField('name', 'Foreign name'));
    await expect(dialog.getByText('Name is now recorded as: Foreign name')).toBeVisible();
    await expect(name).toHaveValue('Typed name');
    await dialog.getByRole('button', { name: 'Save resource', exact: true }).click();
    await expect(dialog).toBeHidden();
    const { fields } = await current();
    expect(['name', 'serial', 'description'].map((field) => textOf(fields, field))).toEqual([
      'Typed name',
      'SN-1',
      'Foreign note',
    ]);
  });
});

test('a burst of changes is read once at a time', async ({ page }) => {
  // The host answers few requests at once, and a dropped one still holds its place there.
  await withFieldHost(async (url) => {
    const { m, create, revision } = workspaceClient(url);
    await create(m.AssetKind.DEVICE, 'Known host');
    const report = await reportedRevision(
      page,
      (revision) => m.InventoryRevision.toBinary({ revision }),
      revision,
    );
    await page.goto(url);
    await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();

    const gate = Promise.withResolvers<void>();
    let queries = 0;
    let dropped = 0;
    page.on('requestfailed', (request) => {
      if (request.url().endsWith('/Call')) dropped++;
    });
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (sentRequest(route).command.oneofKind === 'query') {
        queries++;
        await gate.promise;
      }
      await route.continue();
    });
    for (let number = 1; number <= 4; number++) {
      await create(m.AssetKind.DEVICE, `Foreign host ${number}`);
      await report();
    }
    expect(queries).toBe(1);
    gate.resolve();
    await expect(page.getByRole('button', { name: 'Foreign host 4', exact: true })).toBeVisible();
    expect(queries).toBeLessThanOrEqual(2);
    expect(dropped).toBe(0);
  });
});

test('an open panel shows what another person recorded in it', async ({ page }) => {
  // These records have their own revisions, so the resource itself stays unchanged.
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const define = (basis: string, componentKind: PhysicalComponentKind) =>
      rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'define',
            define: {
              definition: m.PhysicalDefinition.create({ target: device, basis, componentKind }),
            },
          },
        }),
      });
    const position = (structuralKey: string, name: string) =>
      rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'position',
            position: {
              owner: device,
              structuralKey,
              name,
              componentKind: m.PhysicalComponentKind.DISK,
            },
          },
        }),
      });
    await define('First survey', m.PhysicalComponentKind.CHASSIS);
    await position('bay/1', 'First bay');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details
      .getByText('Usable enclosure space and physical constraints', { exact: true })
      .click();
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
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const cable = await create(m.AssetKind.CABLE, 'Shared cable');
    const end = (name: string) =>
      rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'cableEnd',
            cableEnd: {
              cable,
              end: m.PhysicalCableEnd.create({ key: name, name, basis: 'Read from the label' }),
            },
          },
        }),
      });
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
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const vm = await create(m.AssetKind.VIRTUAL_MACHINE, 'Shared VM');
    const join = (name: string) =>
      rpc({
        oneofKind: 'segment',
        segment: m.Segment.create({ name, participants: [{ subject: vm }] }),
      });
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
  await withFieldHost(async (url) => {
    const { m, rpc, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'Shared rack');
    const install = async (name: string) => {
      const device = await create(m.AssetKind.DEVICE, name);
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: device, to: rack, kind: m.RelationKind.INSTALLED_IN },
        }),
      });
    };
    await install('First server');
    await page.goto(`${url}/#/?view=2&scope=${rack.assetId}&scopeInc=${rack.incarnation}`);
    await page.getByRole('button', { name: '3D scene', exact: true }).click();
    const scene = page.getByRole('region', { name: 'Physical 3D workspace', exact: true });
    await scene.getByRole('button', { name: 'First server', exact: true }).click();

    await install('Second server');
    await expect(scene.getByRole('button', { name: 'Second server', exact: true })).toBeVisible();
    await expect(scene.getByRole('button', { name: 'First server', exact: true })).toHaveAttribute(
      'aria-pressed',
      'true',
    );
  });
});

test('a checked power path answers for the inventory on the page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create, revision } = workspaceClient(url);
    const device = await create(m.AssetKind.DEVICE, 'Server with two inputs');
    const connect = async (name: string) => {
      const input = await create(m.AssetKind.PORT, name);
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: device, to: input, kind: m.RelationKind.POWERED_BY },
        }),
      });
    };
    await connect('PSU connector one');
    await connect('PSU connector two');
    const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
    const result = panel.getByRole('region', { name: 'Power path result', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await panel.getByText('Compare recorded power paths', { exact: true }).click();
    for (const [index, name] of ['PSU connector one', 'PSU connector two'].entries()) {
      const change = panel.getByRole('button', {
        name: `Change input ${'AB'[index]}`,
        exact: true,
      });
      if (await change.isVisible()) continue;
      await panel
        .getByRole('region', { name: `Input feed ${index + 1}`, exact: true })
        .getByRole('button', { name, exact: true })
        .click();
    }
    await panel.getByRole('button', { name: 'Check power path separation', exact: true }).click();
    await expect(result).toContainText(`Inventory revision ${await revision()}`);

    // An unrelated resource leaves the panel in place, and its answer may still have changed.
    await create(m.AssetKind.DEVICE, 'Unrelated server');
    await expect(result).toContainText(`Inventory revision ${await revision()}`);
  });
});

test('a checked requirement answers from the observation another person loaded', async ({
  page,
}) => {
  // An observation leaves the revision of the resource itself unchanged.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, rpc, read, revision } = client;
    const report = (observedAt: number) =>
      m.HostReport.create({
        version: 1,
        platform: 'linux',
        sourceBasis: 'a'.repeat(64),
        bootBasis: 'b'.repeat(64),
        observedAt: BigInt(observedAt),
        findings: [
          {
            key: 'hardware',
            kind: m.AssetKind.DEVICE,
            fields: [textField('description', 'Observed note')],
          },
        ],
      });
    const [first, second] = [Date.UTC(2026, 0, 1), Date.UTC(2026, 1, 2)];
    const adoption = await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({
        source: 'Shared source',
        report: report(first),
        selection: [{ key: 'hardware' }],
      }),
    });
    const [host] = (
      await rpc({
        oneofKind: 'hostImport',
        hostImport: m.HostImport.create({ preview: adoption.preview.id }),
      })
    ).mutation.targets;
    const load = async (observedAt: number) => {
      const { sources } = (
        await read(
          {
            oneofKind: 'hostSources',
            hostSources: m.HostSources.create({ host, report: report(observedAt) }),
          },
          host,
        )
      ).hostSourceOptions;
      const refresh = m.HostImport.create({
        report: report(observedAt),
        selection: [{ key: 'hardware', target: host }],
        refresh: { host, sourceRef: sources[0].reference },
      });
      const { preview } = await rpc({ oneofKind: 'hostImport', hostImport: refresh }, host);
      await rpc(
        { oneofKind: 'hostImport', hostImport: m.HostImport.create({ preview: preview.id }) },
        host,
      );
    };
    const recorded = async () =>
      (await read({ oneofKind: 'read', read: m.Read.create({ target: host }) }, host)).detail.item
        .revision;
    const sampled = (at: number) => page.evaluate((ms) => new Date(ms).toLocaleString(), at);
    await load(first + 1000);

    await page.goto(`${url}/#/?asset=${host.assetId}&incarnation=${host.incarnation}`);
    const panel = page.locator('.requirements-panel');
    const result = panel.getByRole('region', { name: 'Requirement result', exact: true });
    await panel.getByText('Check recorded requirements', { exact: true }).click();
    await choose(
      panel.getByRole('combobox', { name: 'Required fact', exact: true }),
      'description',
    );
    await choose(
      panel.getByRole('combobox', { name: 'Evidence layer', exact: true }),
      'Dated observations',
    );
    await panel.getByRole('textbox', { name: 'Required value', exact: true }).fill('Observed note');
    await panel.getByRole('button', { name: 'Check requirement', exact: true }).click();
    await expect(result).toContainText(await sampled(first + 1000));

    const before = await recorded();
    await load(second);
    expect(await recorded()).toBe(before);
    await expect(result).toContainText(await sampled(second));
    await expect(result).toContainText(`Inventory revision ${await revision()}`);

    // A question that is still being written neither holds the page nor loses its text.
    const value = panel.getByRole('textbox', { name: 'Required value', exact: true });
    await expect(value).toHaveValue('Observed note');
    await value.fill('Another note');
    await describe(client, host, 'Foreign note');
    await expect(
      page
        .getByRole('region', { name: 'Resource details', exact: true })
        .getByText('Foreign note', { exact: true }),
    ).toBeVisible();
    await expect(value).toHaveValue('Another note');
    await expect(result).toHaveCount(0);
  });
});

test('a position keeps the class chosen before another change', async ({ page }) => {
  // The person has recorded nothing yet, so the new position exists only in the form.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details.getByText('Component positions and bays', { exact: true }).click();
    const kind = details.getByRole('combobox', { name: 'Declared component class', exact: true });
    await choose(kind, 'disk');
    await describe(client, device, 'Foreign note');
    await expect(details.getByText('Foreign note', { exact: true })).toBeVisible();
    await expect(kind).toHaveValue('disk');
    await expect(outdated(page)).toHaveCount(0);
  });
});

test('input that began during a background read is kept', async ({ page }) => {
  // The read starts without unsaved input, and its answer must not replace what was entered since.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Shared server');
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await details
      .getByText('Usable enclosure space and physical constraints', { exact: true })
      .click();
    const kind = details.getByRole('combobox', { name: 'Known physical class', exact: true });
    await expect(kind).toHaveValue('unspecified');

    let answer = () => {};
    const released = new Promise<void>((resolve) => {
      answer = resolve;
    });
    let delayed = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      if (sentRequest(route).command.oneofKind === 'read') {
        delayed++;
        await released;
      }
      await route.continue();
    });
    await describe(client, device, 'Foreign note');
    await expect.poll(() => delayed).toBe(1);
    await choose(kind, 'chassis');
    answer();
    await expect(details.getByText('Foreign note', { exact: true })).toBeVisible();
    await expect(kind).toHaveValue('chassis');
    await expect(outdated(page)).toHaveCount(0);
  });
});

for (const opening of [true, false]) {
  test(`a change between the reads of the resource and its list is shown ${opening ? 'when it opens' : 'by a live refresh'}`, async ({
    page,
  }) => {
    // The list alone reaches the reported revision, so nothing would read the older resource again.
    await withFieldHost(async (url) => {
      const client = workspaceClient(url);
      const { m, create } = client;
      const device = await create(m.AssetKind.DEVICE, 'Shared server');
      const details = page.getByRole('region', { name: 'Resource details', exact: true });
      const open = () =>
        page.goto(`${url}/#/?asset=${device.assetId}&incarnation=${device.incarnation}`);
      if (!opening) {
        await open();
        await expect(
          details.getByRole('button', { name: 'Edit resource', exact: true }),
        ).toBeEnabled();
      }

      const changed = Promise.withResolvers<void>();
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        if (sentRequest(route).command.oneofKind === 'query') await changed.promise;
        await route.continue();
      });
      const read = page.waitForResponse(
        (response) =>
          response.url().endsWith('/Call') &&
          sentRequest(response.request()).command.oneofKind === 'read',
      );
      if (opening) await open();
      else await describe(client, device, 'Earlier note');
      await (await read).finished();
      await describe(client, device, 'Note between the reads');
      changed.resolve();
      await expect(details.getByText('Note between the reads', { exact: true })).toBeVisible();
      await expect(outdated(page)).toHaveCount(0);
    });
  });
}

test('a chosen power input outlives another change until the paths are checked', async ({
  page,
}) => {
  // The inputs are chosen with buttons, and an unchecked choice exists only in the panel.
  await withFieldHost(async (url) => {
    const client = workspaceClient(url);
    const { m, rpc, create } = client;
    const device = await create(m.AssetKind.DEVICE, 'Server with two inputs');
    for (const name of ['PSU connector one', 'PSU connector two']) {
      const input = await create(m.AssetKind.PORT, name);
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({
          relation: { from: device, to: input, kind: m.RelationKind.POWERED_BY },
        }),
      });
    }
    const details = page.getByRole('region', { name: 'Resource details', exact: true });
    const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
    const input = (number: number, name: string) =>
      panel
        .getByRole('region', { name: `Input feed ${number}`, exact: true })
        .getByRole('button', { name, exact: true });
    await page.goto(`${url}/#/?view=2&asset=${device.assetId}&incarnation=${device.incarnation}`);
    await panel.getByText('Compare recorded power paths', { exact: true }).click();

    await input(1, 'PSU connector one').click();
    await describe(client, device, 'First foreign note');
    await expect(details.getByText('First foreign note', { exact: true })).toBeVisible();
    await expect(input(1, 'Change input A')).toBeVisible();

    await input(2, 'PSU connector two').click();
    await panel.getByRole('button', { name: 'Check power path separation', exact: true }).click();
    await describe(client, device, 'Second foreign note');
    await expect(details.getByText('Second foreign note', { exact: true })).toBeVisible();
    await expect(outdated(page)).toHaveCount(0);
    await expect(input(1, 'Change input A')).toBeVisible();
    await expect(input(2, 'Change input B')).toBeVisible();
  });
});

for (const width of [1440, 390]) {
  test(`a form reports only changes made after its page was read at ${width}px`, async ({
    page,
  }) => {
    // The report of a person's own save can arrive after they opened the next form.
    await withFieldHost(async (url: string) => {
      const { m, rpc, revision } = workspaceClient(url);
      const report = await reportedRevision(
        page,
        (revision) => m.InventoryRevision.toBinary({ revision }),
        revision,
      );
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
      await dialog
        .getByLabel('CSV', { exact: true })
        .fill('external_id,name\nrouter-1,Imported edge');
      const before = await revision();
      await dialog.getByRole('button', { name: 'Prepare preview' }).click();
      await expect(dialog).toContainText('Create new identity');
      expect(await revision()).toBeGreaterThan(before);
      await report();
      await expect(dialog.getByText(CHANGED, { exact: true })).toHaveCount(0);

      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [{ name: 'name', value: { oneofKind: 'text', text: 'Foreign host' } }],
        }),
      });
      await report();
      await expect(dialog.getByText(CHANGED, { exact: true })).toBeVisible();
    });
  });

  test(`a list that could not be refreshed says so at ${width}px`, async ({ page }) => {
    // Nobody asked for the background read, so its failure has no other sign.
    await withFieldHost(async (url: string) => {
      const { m, rpc } = workspaceClient(url);
      const add = (name: string) =>
        rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        });
      await add('Known host');
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();

      let refused = 0;
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const bytes = route.request().postDataBuffer()!;
        const { command } = m.Request.fromBinary(bytes.subarray(5, 5 + bytes.readUInt32BE(1)));
        if (command.oneofKind !== 'query') return route.continue();
        refused++;
        await route.fulfill({
          headers: {
            'content-type': 'application/grpc-web+proto',
            'grpc-status': '8',
            'grpc-message': 'busy',
          },
        });
      });
      await add('Missed host');
      const outdated = page
        .getByRole('status')
        .filter({ hasText: 'The inventory changed after this page was read.' });
      await expect(outdated).toBeVisible();
      expect(refused).toBeGreaterThan(0);
      await expect(page.getByRole('button', { name: 'Known host', exact: true })).toBeVisible();

      await page.unrouteAll({ behavior: 'wait' });
      await outdated.getByRole('button', { name: 'Show current inventory', exact: true }).click();
      await expect(page.getByRole('button', { name: 'Missed host', exact: true })).toBeVisible();
      await expect(outdated).toHaveCount(0);
    });
  });

  test(`another person's change appears without a refresh and leaves an open form alone at ${width}px`, async ({
    page,
  }) => {
    // The list waits for the form: replacing it would pull the page from under the input.
    await withFieldHost(async (url: string) => {
      const { m, rpc } = workspaceClient(url);
      const add = (name: string) =>
        rpc({
          oneofKind: 'write',
          write: m.Write.create({
            kind: m.AssetKind.DEVICE,
            changes: [{ name: 'name', value: { oneofKind: 'text', text: name } }],
          }),
        });
      await page.setViewportSize({ width, height: 900 });
      await page.goto(url);
      await record(page, 'Own host');
      await add('First foreign host');
      await expect(
        page.getByRole('button', { name: 'First foreign host', exact: true }),
      ).toBeVisible();

      await page.getByRole('button', { name: '+ Create resource', exact: true }).click();
      const dialog = page.getByRole('dialog');
      await dialog.getByLabel('Name', { exact: true }).fill('Unfinished host');
      await add('Second foreign host');
      await expect(dialog.getByText(CHANGED, { exact: true })).toBeVisible();
      await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Unfinished host');
      // The tree beside the page keeps following the inventory; it holds no input.
      if (width > 700) await expect(treeRow(page, 'Second foreign host')).toBeVisible();
      await expect(
        page
          .getByRole('region', { name: 'Inventory', exact: true })
          .getByText('Second foreign host', { exact: true }),
      ).toHaveCount(0);
      await dialog.getByRole('button', { name: 'Cancel', exact: true }).click();
      await expect(
        page.getByRole('button', { name: 'Second foreign host', exact: true }),
      ).toBeVisible();
    });
  });
}
