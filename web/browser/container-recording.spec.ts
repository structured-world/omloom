import { test, expect, type Route } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
import type { AssetKind, Field } from './messages.ts';
import { sentRequest, textField as field, textOf, workspaceClient } from './workspace-client.ts';

for (const width of [1440, 390])
  test(`record container recreation and recover lost response at ${width}px`, async ({ page }) => {
    // The server commits before the response is lost. Reload reads its accepted
    // result without resubmitting the command.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      async function create(kind: AssetKind, changes: Field[]) {
        return (await rpc({ oneofKind: 'write', write: m.Write.create({ kind, changes }) }))
          .mutation.targets[0];
      }
      const workload = await create(m.AssetKind.WORKLOAD, [field('name', 'Deployment')]);
      const runtime = await create(m.AssetKind.SOFTWARE_INSTALLATION, [
        field('name', 'Docker runtime'),
        field('installation_kind', 'INSTALLATION_KIND_CONTAINER_RUNTIME'),
      ]);
      const old = await create(m.AssetKind.CONTAINER, [
        field('name', 'Worker'),
        field('runtime_object_id', 'old-id'),
        field('runtime_lifetime', 'before'),
      ]);
      for (const [from, to, kind] of [
        [workload, old, m.RelationKind.CONTAINS],
        [workload, runtime, m.RelationKind.RUNS_ON],
        [old, runtime, m.RelationKind.RUNS_ON],
      ] as const) {
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({ relation: { from, to, kind } }),
        });
      }
      await page.setViewportSize({ width, height: 900 });
      await page.goto(`${url}/#/?asset=${old.assetId}&incarnation=${old.incarnation}`);
      const record = page.getByRole('button', { name: 'Record recreation' });
      await expect(record).toBeEnabled();
      await record.press('Enter');
      const dialog = page.getByRole('dialog', { name: 'Record recreation' });
      await expect(dialog.getByText('Docker runtime', { exact: true })).toBeVisible();
      await expect(dialog.getByText('Deployment', { exact: true })).toBeVisible();
      await expect(dialog.getByLabel('Runtime object ID (optional)')).toHaveValue('');
      await dialog.getByLabel('Name', { exact: true }).fill('Worker');
      await dialog.getByLabel('Runtime object ID (optional)').fill('new-id');
      await dialog.getByLabel('Created at or lifetime evidence (optional)').fill('after');
      await dialog.getByLabel('Record former instance as retired').check();
      let lost = false;
      let submissions = 0;
      const lose = async (route: Route) => {
        const request = sentRequest(route);
        if (request.command.oneofKind === 'recordContainer') {
          submissions++;
          if (!lost) {
            lost = true;
            await route.fetch();
          }
          await route.abort('failed');
          return;
        }
        await route.continue();
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', lose);
      await dialog.getByRole('button', { name: 'Save', exact: true }).click();
      await expect(dialog.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
      expect(submissions).toBe(1);
      await page.unroute('**/omloom.workspace.v1.Workspace/Call', lose);
      await page.reload();
      await page.getByRole('button', { name: 'Record recreation' }).click();
      await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
      const instances = (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({
            kinds: [m.AssetKind.CONTAINER],
            columns: ['name', 'runtime_object_id', 'lifecycle'],
            limit: 25,
          }),
        })
      ).page.items;
      expect(instances).toHaveLength(2);
      expect(
        textOf(instances.find((item) => item.target.assetId === old.assetId)!.fields, 'lifecycle'),
      ).toBe('ASSET_LIFECYCLE_RETIRED');
      expect(
        instances.filter((item) =>
          item.fields.some((f) => f.name === 'runtime_object_id' && f.value.text === 'new-id'),
        ),
      ).toHaveLength(1);
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await page
        .getByRole('dialog')
        .getByRole('button', { name: 'Open recorded instance' })
        .click();
      await page.getByRole('button', { name: 'Record new instance' }).click();
      const next = page.getByRole('dialog', { name: 'Record new instance' });
      await next.getByLabel('Name', { exact: true }).fill('Replica');
      await next.getByRole('button', { name: 'Record and next' }).click();
      // The dialog may also report that this record changed the inventory behind it.
      await expect(
        next.getByRole('status').filter({ hasText: 'Ready for the next instance' }),
      ).toBeVisible();
      await expect(next.getByLabel('Name', { exact: true })).toHaveValue('');
      await expect(next.getByLabel('Runtime object ID (optional)')).toHaveValue('');
      await expect(next.getByText('Docker runtime', { exact: true })).toBeVisible();
    });
  });

async function recordingFixture(url: string) {
  const { m, rpc, revision } = workspaceClient(url);
  const create = async (kind: AssetKind, changes: Field[]) =>
    (await rpc({ oneofKind: 'write', write: m.Write.create({ kind, changes }) })).mutation
      .targets[0];
  const workload = await create(m.AssetKind.WORKLOAD, [field('name', 'Deployment')]);
  const runtime = await create(m.AssetKind.SOFTWARE_INSTALLATION, [
    field('name', 'Runtime'),
    field('installation_kind', 'INSTALLATION_KIND_CONTAINER_RUNTIME'),
  ]);
  await rpc({
    oneofKind: 'relation',
    relation: m.Relationship.create({
      relation: { from: workload, to: runtime, kind: m.RelationKind.RUNS_ON },
    }),
  });
  return {
    m,
    rpc,
    revision,
    create,
    workload,
    runtime,
    target: `${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`,
  };
}

test('a complete runtime identity can find an existing instance without retyping its name', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create, workload, runtime, target } = await recordingFixture(url);
    const existing = await create(m.AssetKind.CONTAINER, [
      field('name', 'Recorded worker'),
      field('runtime_object_id', 'existing-id'),
      field('runtime_lifetime', 'existing-lifetime'),
    ]);
    for (const [from, to, kind] of [
      [workload, existing, m.RelationKind.CONTAINS],
      [existing, runtime, m.RelationKind.RUNS_ON],
    ] as const)
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({ relation: { from, to, kind } }),
      });
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('');
    await expect(dialog.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    await dialog.getByLabel('Runtime object ID (optional)').fill('unrecorded-id');
    await dialog.getByLabel('Created at or lifetime evidence (optional)').fill('existing-lifetime');
    await expect(dialog.getByRole('button', { name: 'Save', exact: true })).toBeEnabled();
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByRole('alert')).toContainText('enter a name for a new instance');
    await dialog.getByLabel('Runtime object ID (optional)').fill('existing-id');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByText('Recorded worker', { exact: true })).toBeVisible();
    await dialog.getByLabel('Use this existing instance and retain its recorded fields').check();
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    const result = await rpc({
      oneofKind: 'query',
      query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], columns: ['name'], limit: 25 }),
    });
    expect(result.page.total).toBe(1n);
    expect(result.page.items[0].target).toEqual(existing);
    expect(textOf(result.page.items[0].fields, 'name')).toBe('Recorded worker');
  });
});

test('a retired exact match is visible for review without becoming a current replacement', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create, workload, runtime, target } = await recordingFixture(url);
    const historical = await create(m.AssetKind.CONTAINER, [
      field('name', 'Retired worker'),
      field('runtime_object_id', 'historical-id'),
      field('runtime_lifetime', 'historical-lifetime'),
      field('lifecycle', 'ASSET_LIFECYCLE_RETIRED'),
    ]);
    for (const [from, to, kind] of [
      [workload, historical, m.RelationKind.CONTAINS],
      [historical, runtime, m.RelationKind.RUNS_ON],
    ] as const)
      await rpc({
        oneofKind: 'relation',
        relation: m.Relationship.create({ relation: { from, to, kind } }),
      });
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Runtime object ID (optional)').fill('historical-id');
    await dialog
      .getByLabel('Created at or lifetime evidence (optional)')
      .fill('historical-lifetime');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByText('Recorded lifecycle: retired', { exact: true })).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Open historical instance' })).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Save', exact: true })).toBeDisabled();
    expect(
      (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
        })
      ).page.total,
    ).toBe(1n);
  });
});

test('a definitively rejected recording leaves an editable draft and no result', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, target, revision } = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('Partial worker');
    const base = await revision();
    const reject = async (route: Route) => {
      const request = sentRequest(route);
      if (request.command.oneofKind !== 'recordContainer') return route.continue();
      // The server rejects retirement on a workload-only recording.
      request.command.recordContainer.retireOld = true;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length, 1);
      frame.set(bytes, 5);
      await route.fulfill({ response: await route.fetch({ postData: frame }) });
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', reject);
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByRole('alert')).toBeVisible();
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('Partial worker');
    expect(await revision()).toBe(base);
    expect(
      (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
        })
      ).page.total,
    ).toBe(0n);
    await page.unroute('**/omloom.workspace.v1.Workspace/Call', reject);
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
  });
});

test('a second independent browser reads an accepted recording without browser custody', async ({
  page,
  browser,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('Partial worker');
    let submissions = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (request.command.oneofKind === 'recordContainer') {
        submissions++;
        await route.fetch();
        return route.abort('failed');
      }
      await route.continue();
    });
    await dialog.getByRole('button', { name: 'Record and next' }).click();
    await expect(dialog.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    expect(submissions).toBe(1);
    const independent = await browser.newContext();
    try {
      const other = await independent.newPage();
      await other.goto(target);
      await other.getByRole('button', { name: 'Record new instance' }).click();
      const reopened = other.getByRole('dialog');
      const recordings = reopened.getByRole('region', { name: 'Recent recordings' });
      await expect(recordings.getByRole('listitem')).toHaveText([
        /^Partial worker\s*Open recorded instance$/,
      ]);
      await expect(
        recordings.getByRole('button', { name: 'Open recorded instance' }),
      ).toBeVisible();
      await expect(reopened.getByLabel('Name', { exact: true })).toHaveValue('');
      expect(
        (
          await rpc({
            oneofKind: 'query',
            query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
          })
        ).page.total,
      ).toBe(1n);
    } finally {
      await independent.close();
    }
  });
});

test('record and next recovers when interrupted during next preparation', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('First worker');
    let committed = false;
    const gate = Promise.withResolvers<void>();
    const nextPreparation = Promise.withResolvers<void>();
    const delay = async (route: Route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'recordContainer') {
        const response = await route.fetch();
        committed = true;
        return route.fulfill({ response });
      }
      if (committed && command.oneofKind === 'prepareContainerRecording') {
        nextPreparation.resolve();
        await gate.promise;
        return route.abort('failed');
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', delay);
    try {
      await dialog.getByRole('button', { name: 'Record and next' }).click();
      await nextPreparation.promise;
      await page.reload();
    } finally {
      gate.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
    await page.getByRole('button', { name: 'Record new instance' }).click();
    await expect(dialog.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('');
    expect(
      (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
        })
      ).page.total,
    ).toBe(1n);
  });
});

test('a confirmed recording can finish when next preparation is unavailable', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, rpc, target } = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('First worker');
    let commits = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind === 'recordContainer') {
        const response = await route.fetch();
        commits++;
        return route.fulfill({ response });
      }
      if (commits && command.oneofKind === 'prepareContainerRecording')
        return route.abort('failed');
      await route.continue();
    });
    await dialog.getByRole('button', { name: 'Record and next' }).click();
    await expect(dialog.getByRole('alert')).toContainText('Instance recorded.');
    await expect(dialog.getByRole('button', { name: 'Finish', exact: true })).toBeEnabled();
    expect(commits).toBe(1);
    await dialog.getByRole('button', { name: 'Finish', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    const result = await rpc({
      oneofKind: 'query',
      query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
    });
    expect(result.page.total).toBe(1n);
    await page.unrouteAll({ behavior: 'wait' });
    await page.reload();
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('');
  });
});

test('a confirmed result remains recoverable if navigation interrupts the response', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create, target } = await recordingFixture(url);
    const other = await create(m.AssetKind.WORKLOAD, [field('name', 'Other workload')]);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('First worker');
    const committed = Promise.withResolvers<void>();
    const gate = Promise.withResolvers<void>();
    const hold = async (route: Route) => {
      const { command } = sentRequest(route);
      if (command.oneofKind !== 'recordContainer') return route.continue();
      await route.fetch();
      committed.resolve();
      await gate.promise;
      await route.abort('failed');
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', hold);
    try {
      await dialog.getByRole('button', { name: 'Save', exact: true }).click();
      await committed.promise;
      await page.evaluate(({ assetId, incarnation }) => {
        location.hash = `/?asset=${assetId}&incarnation=${incarnation}`;
      }, other);
      await expect(dialog).toBeHidden();
    } finally {
      gate.resolve();
      await page.unrouteAll({ behavior: 'wait' });
    }
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    expect(
      (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
        })
      ).page.total,
    ).toBe(1n);
  });
});

test('an unavailable older result cannot create another instance automatically', async ({
  page,
}) => {
  await withFieldHost(async (url) => {
    const { m, rpc, create, target } = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const dialog = page.getByRole('dialog', { name: 'Record new instance' });
    await dialog.getByLabel('Name', { exact: true }).fill('Unconfirmed worker');
    let interrupted = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (!interrupted && request.command.oneofKind === 'recordContainer') {
        interrupted = true;
        await create(m.AssetKind.WORKLOAD, [field('name', 'Independent one')]);
        await create(m.AssetKind.WORKLOAD, [field('name', 'Independent two')]);
        await route.abort('failed');
        return;
      }
      await route.continue();
    });
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByRole('alert')).toContainText('response was interrupted');
    await expect(dialog.getByLabel('Name', { exact: true })).toHaveValue('');
    expect(
      (
        await rpc({
          oneofKind: 'query',
          query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], limit: 25 }),
        })
      ).page.total,
    ).toBe(0n);
    await dialog.getByLabel('Name', { exact: true }).fill('Separate worker');
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
  });
});
