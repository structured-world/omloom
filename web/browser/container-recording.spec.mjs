import { test, expect } from '@playwright/test';
import { withFieldHost } from './field-host.mjs';
import { workspaceClient } from './workspace-client.mjs';

for (const width of [1440, 390]) test(`record container recreation and recover lost response at ${width}px`, async ({ page }) => {
  // The actual server commits before the response is lost. The same submitted
  // command returns its original result, without creating a second container.
  await withFieldHost(async url => {
    const { m, rpc } = await workspaceClient(url);
    const field = (name, value) => ({ name, value: { oneofKind: 'text', text: value } });
    async function create(kind, changes) {
      return (await rpc({ oneofKind: 'write', write: m.Write.create({ kind, changes }) })).mutation.targets[0];
    }
    const workload = await create(m.AssetKind.WORKLOAD, [field('name', 'Deployment')]);
    const runtime = await create(m.AssetKind.SOFTWARE_INSTALLATION, [field('name', 'Docker runtime'), field('installation_kind', 'INSTALLATION_KIND_CONTAINER_RUNTIME')]);
    const old = await create(m.AssetKind.CONTAINER, [field('name', 'Worker'), field('runtime_object_id', 'old-id'), field('runtime_lifetime', 'before')]);
    for (const [from, to, kind] of [[workload, old, m.RelationKind.CONTAINS], [workload, runtime, m.RelationKind.RUNS_ON], [old, runtime, m.RelationKind.RUNS_ON]]) {
      await rpc({ oneofKind: 'relation', relation: m.Relationship.create({ relation: { from, to, kind } }) });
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
    const lose = async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (request.command.oneofKind === 'recordContainer') {
        if (!lost) { lost = true; await route.fetch(); }
        await route.abort('failed'); return;
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', lose);
    await dialog.getByRole('button', { name: 'Save', exact: true }).click();
    await expect(dialog.getByRole('button', { name: 'Retry check' })).toBeEnabled();
    await page.unroute('**/omloom.workspace.v1.Workspace/Call', lose);
    await page.reload();
    await page.getByRole('button', { name: 'Record recreation' }).click();
    await expect(page.getByRole('button', { name: 'Open recorded instance' })).toBeVisible();
    const instances = (await rpc({ oneofKind: 'query', query: m.Query.create({ kinds: [m.AssetKind.CONTAINER], columns: ['name', 'runtime_object_id', 'lifecycle'], limit: 25 }) })).page.items;
    expect(instances).toHaveLength(2);
    expect(instances.find(item => item.target.assetId === old.assetId).fields.find(f => f.name === 'lifecycle').value.text).toBe('ASSET_LIFECYCLE_RETIRED');
    expect(instances.filter(item => item.fields.some(f => f.name === 'runtime_object_id' && f.value.text === 'new-id'))).toHaveLength(1);
    expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(true);
    await page.getByRole('button', { name: 'Record new instance' }).click();
    const next = page.getByRole('dialog', { name: 'Record new instance' });
    await next.getByLabel('Name', { exact: true }).fill('Replica');
    await next.getByRole('button', { name: 'Record and next' }).click();
    await expect(next.getByRole('status')).toContainText('Ready for the next instance');
    await expect(next.getByLabel('Name', { exact: true })).toHaveValue('');
    await expect(next.getByLabel('Runtime object ID (optional)')).toHaveValue('');
    await expect(next.getByText('Docker runtime', { exact: true })).toBeVisible();
  });
});

async function recordingFixture(url) {
  const { m, rpc, revision } = await workspaceClient(url);
  const field = (name, value) => ({ name, value: { oneofKind: 'text', text: value } });
  const create = async (kind, changes) => (await rpc({ oneofKind: 'write', write: m.Write.create({ kind, changes }) })).mutation.targets[0];
  const workload = await create(m.AssetKind.WORKLOAD, [field('name', 'Deployment')]);
  const runtime = await create(m.AssetKind.SOFTWARE_INSTALLATION, [field('name', 'Runtime'), field('installation_kind', 'INSTALLATION_KIND_CONTAINER_RUNTIME')]);
  await rpc({ oneofKind: 'relation', relation: m.Relationship.create({ relation: { from: workload, to: runtime, kind: m.RelationKind.RUNS_ON } }) });
  return { m, rpc, revision, create, field, workload, runtime, target: `${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}` };
}

test('a complete runtime identity can find an existing instance without retyping its name', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,create,field,workload,runtime,target} = await recordingFixture(url);
    const existing = await create(m.AssetKind.CONTAINER,[field('name','Recorded worker'),field('runtime_object_id','existing-id'),field('runtime_lifetime','existing-lifetime')]);
    for (const [from,to,kind] of [[workload,existing,m.RelationKind.CONTAINS],[existing,runtime,m.RelationKind.RUNS_ON]]) await rpc({oneofKind:'relation',relation:m.Relationship.create({relation:{from,to,kind}})});
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('');
    await expect(dialog.getByRole('button',{name:'Save',exact:true})).toBeDisabled();
    await dialog.getByLabel('Runtime object ID (optional)').fill('unrecorded-id');
    await dialog.getByLabel('Created at or lifetime evidence (optional)').fill('existing-lifetime');
    await expect(dialog.getByRole('button',{name:'Save',exact:true})).toBeEnabled();
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByRole('alert')).toContainText('enter a name for a new instance');
    await dialog.getByLabel('Runtime object ID (optional)').fill('existing-id');
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByText('Recorded worker',{exact:true})).toBeVisible();
    await dialog.getByLabel('Use this existing instance and retain its recorded fields').check();
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
    const result = await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],columns:['name'],limit:25})});
    expect(result.page.total).toBe(1n);
    expect(result.page.items[0].target).toEqual(existing);
    expect(result.page.items[0].fields.find(f=>f.name==='name').value.text).toBe('Recorded worker');
  });
});

test('a retired exact match is visible for review without becoming a current replacement', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,create,field,workload,runtime,target} = await recordingFixture(url);
    const historical = await create(m.AssetKind.CONTAINER,[field('name','Retired worker'),field('runtime_object_id','historical-id'),field('runtime_lifetime','historical-lifetime'),field('lifecycle','ASSET_LIFECYCLE_RETIRED')]);
    for (const [from,to,kind] of [[workload,historical,m.RelationKind.CONTAINS],[historical,runtime,m.RelationKind.RUNS_ON]]) await rpc({oneofKind:'relation',relation:m.Relationship.create({relation:{from,to,kind}})});
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Runtime object ID (optional)').fill('historical-id');
    await dialog.getByLabel('Created at or lifetime evidence (optional)').fill('historical-lifetime');
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByText('Recorded lifecycle: retired',{exact:true})).toBeVisible();
    await expect(dialog.getByRole('button',{name:'Open historical instance'})).toBeVisible();
    await expect(dialog.getByRole('button',{name:'Save',exact:true})).toBeDisabled();
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(1n);
  });
});

test('a definitively rejected container recording restores the draft', async ({page}) => {
  await withFieldHost(async url => {
    const {m, create, field, target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('Partial worker');
    let interrupted = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (!interrupted && request.command.oneofKind==='recordContainer') {
        interrupted = true;
        await create(m.AssetKind.WORKLOAD,[field('name','Independent mutation')]);
        await route.abort('failed'); return;
      }
      await route.continue();
    });
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('Partial worker');
    await expect(dialog.getByRole('button',{name:'Save',exact:true})).toBeEnabled();
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
  });
});

test('a lost admission rejection restores the draft without an independent edit', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,target,revision} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('Partial worker');
    const base = await revision();
    let attempts = 0;
    const reject = async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (request.command.oneofKind !== 'recordContainer') return route.continue();
      // The submitted retirement is inadmissible for this workload-only recording.
      // Both invocations reach the actual store with the same rejected payload.
      request.command.recordContainer.retireOld = true;
      const bytes = m.Request.toBinary(request);
      const frame = Buffer.alloc(bytes.length + 5);
      frame.writeUInt32BE(bytes.length,1); frame.set(bytes,5);
      const response = await route.fetch({ postData: frame });
      if (++attempts === 1) return route.abort('failed');
      await route.fulfill({ response });
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call',reject);
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('Partial worker');
    await expect(dialog.getByRole('alert')).toContainText('Your draft is retained');
    expect(await revision()).toBe(base + 1n);
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(0n);
    await page.unroute('**/omloom.workspace.v1.Workspace/Call',reject);
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(1n);
  });
});

test('a second tab cannot erase the original partial recording recovery', async ({page,context}) => {
  await withFieldHost(async url => {
    const {m,rpc,target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('Partial worker');
    let committed = false;
    const lose = async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (request.command.oneofKind==='recordContainer') {
        if (!committed) { committed=true; await route.fetch(); }
        await route.abort('failed');return;
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call',lose);
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByRole('button',{name:'Retry check'})).toBeEnabled();
    const other = await context.newPage();
    await other.goto(target);
    await other.getByRole('button',{name:'Record new instance'}).click();
    await expect(other.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
    await page.unroute('**/omloom.workspace.v1.Workspace/Call',lose);
    await page.reload();
    await page.getByRole('button',{name:'Record new instance'}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
    const result = await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})});
    expect(result.page.total).toBe(1n);
    await other.close();
  });
});

test('record and next retains its continuation after a lost response and reload', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('First worker');
    let committed = false;
    const lose = async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (request.command.oneofKind==='recordContainer') {
        if (!committed) { committed=true; await route.fetch(); }
        await route.abort('failed'); return;
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call',lose);
    await dialog.getByRole('button',{name:'Record and next'}).click();
    await expect(dialog.getByRole('button',{name:'Retry check'})).toBeEnabled();
    await page.unroute('**/omloom.workspace.v1.Workspace/Call',lose);
    await page.reload();
    await page.getByRole('button',{name:'Record new instance'}).click();
    await expect(dialog.getByRole('status')).toContainText('Ready for the next instance');
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('');
    await expect(dialog.getByText('Runtime',{exact:true})).toBeVisible();
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(1n);
  });
});

test('record and next recovers when interrupted during next preparation', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('First worker');
    let committed = false;
    let release, reached;
    const gate = new Promise(resolve => { release = resolve; });
    const nextPreparation = new Promise(resolve => { reached = resolve; });
    const delay = async route => {
      const {command} = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (command.oneofKind==='recordContainer') {
        const response = await route.fetch(); committed = true;
        return route.fulfill({response});
      }
      if (committed && command.oneofKind==='prepareContainerRecording') {
        reached(); await gate; return route.abort('failed');
      }
      await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call',delay);
    try {
      await dialog.getByRole('button',{name:'Record and next'}).click();
      await nextPreparation;
      await page.reload();
    } finally { release(); await page.unrouteAll({behavior:'wait'}); }
    await page.getByRole('button',{name:'Record new instance'}).click();
    await expect(dialog.getByRole('status')).toContainText('Ready for the next instance');
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('');
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(1n);
  });
});

test('adopting a pending recording uses its own continuation in another tab', async ({page,context}) => {
  await withFieldHost(async url => {
    const {m,rpc,target} = await recordingFixture(url);
    const other = await context.newPage();
    for (const tab of [page,other]) {
      await tab.goto(target);
      await tab.getByRole('button',{name:'Record new instance'}).click();
    }
    const first = page.getByRole('dialog',{name:'Record new instance'});
    const second = other.getByRole('dialog',{name:'Record new instance'});
    await first.getByLabel('Name',{exact:true}).fill('Original worker');
    await second.getByLabel('Name',{exact:true}).fill('Unsubmitted worker');
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (request.command.oneofKind==='recordContainer') return route.abort('failed');
      await route.continue();
    });
    await first.getByRole('button',{name:'Record and next'}).click();
    await expect(first.getByRole('button',{name:'Retry check'})).toBeEnabled();
    await second.getByRole('button',{name:'Save',exact:true}).click();
    await second.getByRole('button',{name:'Retry check'}).click();
    await expect(second.getByRole('status')).toContainText('Ready for the next instance');
    await expect(second.getByLabel('Name',{exact:true})).toHaveValue('');
    const result = await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],columns:['name'],limit:25})});
    expect(result.page.total).toBe(1n);
    expect(result.page.items[0].fields.find(field=>field.name==='name').value.text).toBe('Original worker');
    await other.close();
  });
});

test('a confirmed recording can finish when next preparation is unavailable', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('First worker');
    let commits = 0;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      const {command} = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (command.oneofKind==='recordContainer') {
        const response = await route.fetch(); commits++;
        return route.fulfill({response});
      }
      if (commits && command.oneofKind==='prepareContainerRecording') return route.abort('failed');
      await route.continue();
    });
    await dialog.getByRole('button',{name:'Record and next'}).click();
    await expect(dialog.getByRole('alert')).toContainText('Instance recorded.');
    await expect(dialog.getByRole('button',{name:'Finish',exact:true})).toBeEnabled();
    expect(commits).toBe(1);
    await dialog.getByRole('button',{name:'Finish',exact:true}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
    const result = await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})});
    expect(result.page.total).toBe(1n);
    await page.unrouteAll({behavior:'wait'});
    await page.reload();
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('');
  });
});

test('an unavailable older result cannot create another instance automatically', async ({page}) => {
  await withFieldHost(async url => {
    const {m,rpc,create,field,target} = await recordingFixture(url);
    await page.goto(target);
    await page.getByRole('button',{name:'Record new instance'}).click();
    const dialog = page.getByRole('dialog',{name:'Record new instance'});
    await dialog.getByLabel('Name',{exact:true}).fill('Unconfirmed worker');
    let interrupted = false;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async route => {
      const request = m.Request.fromBinary(route.request().postDataBuffer().subarray(5));
      if (!interrupted && request.command.oneofKind==='recordContainer') {
        interrupted=true;
        await create(m.AssetKind.WORKLOAD,[field('name','Independent one')]);
        await create(m.AssetKind.WORKLOAD,[field('name','Independent two')]);
        await route.abort('failed');return;
      }
      await route.continue();
    });
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(dialog.getByRole('button',{name:'Review current workload'})).toBeEnabled();
    await dialog.getByRole('button',{name:'Record a separate instance'}).click();
    await expect(dialog.getByLabel('Name',{exact:true})).toHaveValue('');
    expect((await rpc({oneofKind:'query',query:m.Query.create({kinds:[m.AssetKind.CONTAINER],limit:25})})).page.total).toBe(0n);
    await dialog.getByLabel('Name',{exact:true}).fill('Separate worker');
    await dialog.getByRole('button',{name:'Save',exact:true}).click();
    await expect(page.getByRole('button',{name:'Open recorded instance'})).toBeVisible();
  });
});
