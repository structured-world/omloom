import { test, expect, type Route } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
import * as m from './messages.ts';
import { sentRequest, textField as field, textOf, workspaceClient } from './workspace-client.ts';

/** The same finding with other text in one of its fields. */
const renamed = (finding: m.HostFinding, texts: Record<string, string>) =>
  m.HostFinding.create({
    ...finding,
    fields: finding.fields.map((value) =>
      value.name in texts ? field(value.name, texts[value.name]) : value,
    ),
  });

function report(instance: string, observedAt: bigint) {
  const runtime = `docker/${'d'.repeat(64)}`;
  const id = instance.length === 64 ? instance : instance.repeat(64);
  const name = `worker-${instance.slice(-6)}`;
  const workload = `${runtime}/workload/${id}`;
  return m.HostReport.create({
    version: 1,
    platform: 'linux',
    sourceBasis: 'a'.repeat(64),
    bootBasis: 'b'.repeat(64),
    observedAt,
    coverage: [{ module: 'docker', status: 'verified', detail: 'Selected local runtime' }],
    findings: [
      { key: 'hardware', kind: m.AssetKind.DEVICE, fields: [field('name', 'Local host')] },
      {
        key: 'installation',
        kind: m.AssetKind.SOFTWARE_INSTALLATION,
        parent: 'hardware',
        fields: [field('name', 'Linux')],
      },
      {
        key: runtime,
        kind: m.AssetKind.SOFTWARE_INSTALLATION,
        parent: 'installation',
        fields: [
          field('name', 'Docker runtime'),
          field('installation_kind', 'INSTALLATION_KIND_CONTAINER_RUNTIME'),
        ],
      },
      {
        key: workload,
        kind: m.AssetKind.WORKLOAD,
        parent: runtime,
        fields: [
          field('name', name),
          field('workload_kind', 'WORKLOAD_KIND_COMPOSE'),
          field('compose_project', 'project'),
          field('compose_service', 'worker'),
        ],
      },
      {
        key: `${runtime}/container/${id}`,
        kind: m.AssetKind.CONTAINER,
        parent: workload,
        runtime,
        fields: [
          field('name', name),
          field('runtime_object_id', id),
          field('runtime_lifetime', String(observedAt)),
        ],
      },
    ],
  });
}

async function prepareRecreation(
  url: string,
  instances: [string, ...string[]],
  extraWorkloads = 0,
) {
  const { rpc, read } = workspaceClient(url);
  const first = report('a', 100n);
  for (let index = 0; index < extraWorkloads; index++) {
    const workload = report((index + 1).toString(16).padStart(64, '0'), 100n).findings[3];
    first.findings.push(
      renamed(workload, { name: `Deployment ${index}`, compose_service: `other-${index}` }),
    );
  }
  const preview = await rpc({
    oneofKind: 'hostImport',
    hostImport: m.HostImport.create({
      source: 'Local observations',
      report: first,
      selection: first.findings.map((item) => ({ key: item.key })),
    }),
  });
  const accepted = await rpc({
    oneofKind: 'hostImport',
    hostImport: m.HostImport.create({ preview: preview.preview.id }),
  });
  const [host, , runtime, workload, old] = accepted.mutation.targets;
  const second = report(instances[0], 200n);
  for (const name of instances.slice(1))
    second.findings.push(...report(name, 200n).findings.slice(3));
  const refreshReport = async (report: m.HostReport) => {
    const sources = await rpc({
      oneofKind: 'hostSources',
      hostSources: m.HostSources.create({ host, report }),
    });
    const source = sources.hostSourceOptions.sources[0];
    const refresh = await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({
        report,
        refresh: { host, sourceRef: source.reference },
        selection: source.matches,
      }),
    });
    await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({ preview: refresh.preview.id }),
    });
  };
  await refreshReport(second);
  const containers = () =>
    read({
      oneofKind: 'query',
      query: m.Query.create({
        kinds: [m.AssetKind.CONTAINER],
        columns: ['name', 'lifecycle', 'runtime_object_id'],
        limit: 25,
      }),
    });
  const candidates = async () =>
    (
      await read(
        {
          oneofKind: 'containerRecreations',
          containerRecreations: m.ContainerRecreationQuery.create(),
        },
        workload,
      )
    ).containerRecreationPage.candidates;
  return { rpc, runtime, workload, old, containers, candidates, refreshReport };
}

for (const width of [1440, 390])
  test(`review discovery recreation at ${width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { rpc, workload, old, containers, candidates } = await prepareRecreation(url, ['b']);
      const initial = (await containers()).page;
      expect(initial.total).toBe(1n);
      const pending = await candidates();
      expect(pending).toHaveLength(1);
      const [former] = pending[0].associations[0].formerInstances;
      expect(former.target).toEqual(old);
      expect(former.fields.find((field) => field.name === 'name')?.value.text).toBe('worker-a');
      await page.setViewportSize({ width, height: 900 });
      // Let the resource detail and proposal render while its containing
      // inventory query is in flight. Its completion must preserve the review.
      const queryGate = Promise.withResolvers<void>();
      let held = false;
      const holdQuery = async (route: Route) => {
        const request = sentRequest(route);
        if (!held && request.command.oneofKind === 'query') {
          held = true;
          const response = await route.fetch();
          await queryGate.promise;
          await route.fulfill({ response });
        } else await route.continue();
      };
      await page.route('**/omloom.workspace.v1.Workspace/Call', holdQuery);
      await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: 'worker-a', exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Changes to clarify', exact: true }).press('Enter');
      const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
      await dialog
        .getByRole('button', { name: 'Possible recreation: worker-b', exact: true })
        .click();
      queryGate.resolve();
      await expect(
        page.getByText(`Current accepted state · revision ${initial.revision}`, { exact: true }),
      ).toHaveCount(1);
      await page.unroute('**/omloom.workspace.v1.Workspace/Call', holdQuery);
      await expect(dialog.getByRole('radio', { name: 'Leave all unchanged' })).toBeChecked();
      await expect(dialog.getByRole('radio', { name: 'worker-a', exact: true })).toBeChecked();
      await expect(dialog.getByRole('radio', { name: 'Record worker-a as retired' })).toBeVisible();
      await dialog.getByRole('button', { name: 'Leave for later' }).click();
      await dialog
        .getByRole('button', { name: 'Possible recreation: worker-b', exact: true })
        .click();
      if (width === 1440)
        await dialog.getByRole('radio', { name: 'Record worker-a as retired' }).check();
      expect(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth)).toBe(
        true,
      );
      await dialog.getByRole('button', { name: 'Confirm', exact: true }).click();
      await expect(dialog).toBeHidden();
      const result = (await containers()).page;
      expect(result.total).toBe(2n);
      const oldItem = result.items.find((item) => item.target.assetId === old.assetId)!;
      const lifecycle = textOf(oldItem.fields, 'lifecycle');
      if (width === 1440) expect(lifecycle).toBe('ASSET_LIFECYCLE_RETIRED');
      else expect(lifecycle).not.toBe('ASSET_LIFECYCLE_RETIRED');
      const current = result.items.filter((item) =>
        item.fields.some(
          (value) => value.name === 'runtime_object_id' && value.value.text === 'b'.repeat(64),
        ),
      );
      expect(current).toHaveLength(1);
      expect(
        (
          await rpc({
            oneofKind: 'query',
            query: m.Query.create({ kinds: [m.AssetKind.WORKLOAD], limit: 25 }),
          })
        ).page.total,
      ).toBe(1n);
      await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: 'worker-a', exact: true }),
      ).toBeVisible();
      await expect(
        page.getByRole('button', { name: 'Changes to clarify', exact: true }),
      ).toHaveCount(0);
    });
  });

// Review a group without coupling its independent outcomes. Losing the last
// response after commit does not duplicate it or resurrect the dismissed row.
test('confirm next, dismiss and recover an independent discovery result', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { workload, containers, candidates } = await prepareRecreation(url, ['b', 'c', 'e']);
    await page.setViewportSize({ width: 390, height: 900 });
    await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
    await page.getByRole('button', { name: 'Changes to clarify', exact: true }).click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    await dialog
      .getByRole('button', { name: 'Possible recreation: worker-b', exact: true })
      .click();
    await dialog.getByRole('button', { name: 'Confirm and next' }).click();
    await expect.poll(async () => (await candidates()).length).toBe(2);
    const next = textOf((await candidates())[0].fields, 'name')!;
    await expect(dialog.getByText(next, { exact: true })).toBeVisible();
    await dialog.getByRole('button', { name: 'Not this association' }).click();
    const remaining = dialog.getByRole('button', { name: /^Possible recreation:/ });
    await expect(remaining).toHaveCount(1);
    await remaining.click();
    const submitted: (Buffer | null)[] = [];
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (request.command.oneofKind === 'recordContainer') {
        submitted.push(route.request().postDataBuffer());
        const response = await route.fetch();
        if (submitted.length === 1) await route.abort('failed');
        else await route.fulfill({ response });
      } else await route.continue();
    });
    await dialog.getByRole('button', { name: 'Confirm', exact: true }).click();
    await expect(dialog).toBeHidden();
    expect(submitted).toHaveLength(2);
    expect(submitted[1]).toEqual(submitted[0]);
    expect((await containers()).page.total).toBe(3n);
    expect(await candidates()).toHaveLength(0);
    await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: 'worker-a', exact: true }),
    ).toBeVisible();
    expect((await containers()).page.total).toBe(3n);
    expect(await candidates()).toHaveLength(0);
  });
});

// Accepted or uncertain recording results must refresh the current selection
// even when navigation has removed the originating review panel.
for (const interrupted of [false, true])
  test(`recording refreshes the new scope after navigation (interrupted: ${interrupted})`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { runtime, workload, containers } = await prepareRecreation(
        url,
        ['b'],
        interrupted ? 0 : 25,
      );
      const initial = (await containers()).page;
      const origin = () =>
        JSON.parse(new URLSearchParams(new URL(page.url()).hash.split('?')[1]).get('origin')!) as {
          cursor?: string;
        };
      if (interrupted) {
        await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
      } else {
        await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
        await page.getByRole('button', { name: 'Next page →' }).click();
        await page.getByRole('button', { name: 'worker-a', exact: true }).click();
      }
      await page.getByRole('button', { name: 'Changes to clarify', exact: true }).click();
      const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
      await dialog
        .getByRole('button', { name: 'Possible recreation: worker-b', exact: true })
        .click();
      const gate = Promise.withResolvers<void>();
      const requested = Promise.withResolvers<void>();
      const delivered = Promise.withResolvers<void>();
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const request = sentRequest(route);
        if (request.command.oneofKind === 'recordContainer') {
          requested.resolve();
          await gate.promise;
          const response = await route.fetch();
          if (interrupted) await route.abort('failed');
          else await route.fulfill({ response });
          delivered.resolve();
        } else await route.continue();
      });
      await dialog.getByRole('button', { name: 'Confirm', exact: true }).click();
      await requested.promise;
      try {
        if (interrupted) {
          await page.evaluate(({ assetId, incarnation }) => {
            location.hash = `#/?asset=${assetId}&incarnation=${incarnation}`;
          }, runtime);
        } else {
          await page.goBack();
          await expect(page.getByRole('region', { name: 'Resource details' })).toHaveCount(0);
          await expect(page.getByRole('button', { name: 'worker-a', exact: true })).toBeVisible();
          await page.getByRole('button', { name: 'Open owner Docker runtime' }).click();
        }
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name: 'Docker runtime', exact: true }),
        ).toBeVisible();
        await expect(
          page.getByText(`Current accepted state · revision ${initial.revision}`, { exact: true }),
        ).toHaveCount(1);
        if (!interrupted) expect(origin().cursor).toBeTruthy();
      } finally {
        gate.resolve();
      }
      await delivered.promise;
      const current = (await containers()).page;
      expect(current.total).toBe(2n);
      await expect(
        page.getByText(`Current accepted state · revision ${current.revision}`, { exact: true }),
      ).toHaveCount(1);
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: 'Docker runtime', exact: true }),
      ).toBeVisible();
      await expect(dialog).toHaveCount(0);
      if (!interrupted) {
        expect(origin().cursor).toBeUndefined();
        await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
        await expect(page.getByRole('region', { name: 'Resource details' })).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Deployment 0', exact: true })).toBeVisible();
        await expect(page.getByRole('button', { name: 'Reload selection' })).toHaveCount(0);
        await expect(page.getByRole('button', { name: 'Next page →' })).toBeEnabled();
      }
    });
  });

// Opening the current list's runtime owner must keep workload review actions live.
test('workload indicator opens discovery review in runtime details', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { runtime } = await prepareRecreation(url, ['b']);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
    const badge = page.getByRole('button', { name: 'Changes to clarify for worker-a' });
    await expect(badge).toBeVisible();
    await page.getByRole('button', { name: /^Open owner .*Docker runtime/ }).click();
    await expect(
      page
        .getByRole('region', { name: 'Resource details' })
        .getByRole('heading', { name: 'Docker runtime', exact: true }),
    ).toBeVisible();
    await badge.click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    const selected = dialog.getByRole('radio', { name: 'worker-a', exact: true });
    const proposal = dialog.getByRole('button', {
      name: 'Possible recreation: worker-b',
      exact: true,
    });
    // A row can become actionable while the enclosing review is still loading.
    // Either path must open the correct proposal in the current workload.
    await expect(selected.or(proposal)).toBeVisible();
    if (await proposal.isVisible()) await proposal.click();
    await expect(selected).toBeChecked();
  });
});

// Expiry can change discovery availability without changing the inventory revision.
test('inventory refresh rechecks discovery at the same revision', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { runtime } = await prepareRecreation(url, ['b']);
    let indicators = 0;
    let availability = 0;
    page.on('request', (request) => {
      if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return;
      const command = sentRequest(request).command;
      if (command.oneofKind !== 'containerRecreations') return;
      if (command.containerRecreations.indicatorsOnly) indicators++;
      else if (command.containerRecreations.pageSize === 1) availability++;
    });
    await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
    await expect(
      page.getByRole('button', { name: 'Changes to clarify for worker-a' }),
    ).toBeVisible();
    await expect.poll(() => availability).toBeGreaterThan(0);
    const previousIndicators = indicators;
    const previousAvailability = availability;
    await page.getByRole('button', { name: 'Refresh', exact: true }).click();
    await expect.poll(() => indicators).toBeGreaterThan(previousIndicators);
    await expect.poll(() => availability).toBeGreaterThan(previousAvailability);
  });
});

// Failed indicator reads still offer a workload-scoped recovery action.
test('failed workload indicator lookup keeps scoped review available', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { runtime } = await prepareRecreation(url, ['b']);
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const command = sentRequest(route).command;
      if (
        command.oneofKind === 'containerRecreations' &&
        command.containerRecreations.indicatorsOnly
      )
        await route.abort('failed');
      else await route.continue();
    });
    await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
    const retry = page.getByRole('button', { name: 'Check for changes for worker-a' });
    await expect(retry).toBeVisible();
    await retry.click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    const selected = dialog.getByRole('radio', { name: 'worker-a', exact: true });
    const proposal = dialog.getByRole('button', {
      name: 'Possible recreation: worker-b',
      exact: true,
    });
    await expect(selected.or(proposal)).toBeVisible();
    if (await proposal.isVisible()) await proposal.click();
    await expect(selected).toBeChecked();
  });
});

// Indicators cover visible workloads beyond the first runtime review page
// and the row launcher retains the specific workload's review scope.
test('workload review includes proposals beyond the first runtime page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { rpc, read } = workspaceClient(url);
    function deploymentReport(offset: number, observedAt: bigint) {
      const source = report((offset + 1).toString(16).padStart(64, '0'), observedAt);
      source.findings.splice(3);
      for (let index = 0; index < 26; index++) {
        const [deployment, ...instances] = report(
          (offset + index + 1).toString(16).padStart(64, '0'),
          observedAt,
        ).findings.slice(3);
        source.findings.push(
          renamed(deployment, { name: `Deployment ${index}`, compose_service: `service-${index}` }),
          ...instances,
        );
      }
      return source;
    }
    const initial = deploymentReport(0, 100n);
    const preview = await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({
        source: 'Local observations',
        report: initial,
        selection: initial.findings
          .filter((item) => item.kind !== m.AssetKind.CONTAINER)
          .map((item) => ({ key: item.key })),
      }),
    });
    const accepted = await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({ preview: preview.preview.id }),
    });
    const [host, , runtime] = accepted.mutation.targets;
    const next = deploymentReport(100, 200n);
    const sources = await rpc({
      oneofKind: 'hostSources',
      hostSources: m.HostSources.create({ host, report: next }),
    });
    const source = sources.hostSourceOptions.sources[0];
    const refresh = await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({
        report: next,
        refresh: { host, sourceRef: source.reference },
        selection: source.matches,
      }),
    });
    await rpc({
      oneofKind: 'hostImport',
      hostImport: m.HostImport.create({ preview: refresh.preview.id }),
    });
    const query = (cursor?: string) =>
      read(
        {
          oneofKind: 'containerRecreations',
          containerRecreations: m.ContainerRecreationQuery.create(cursor ? { cursor } : {}),
        },
        runtime,
      );
    const first = (await query()).containerRecreationPage;
    expect(first.candidates).toHaveLength(25);
    const later = (await query(first.next)).containerRecreationPage.candidates[0];
    const workload = later.associations[0].workload;
    const name = textOf(workload.fields, 'name')!;
    const initialReads: m.ContainerRecreationQuery[] = [];
    page.on('request', (request) => {
      if (!request.url().endsWith('/omloom.workspace.v1.Workspace/Call')) return;
      const command = sentRequest(request).command;
      if (command.oneofKind === 'containerRecreations')
        initialReads.push(command.containerRecreations);
    });
    await page.goto(
      `${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}&search=${encodeURIComponent(name)}`,
    );
    const badge = page.getByRole('button', { name: `Changes to clarify for ${name}` });
    await expect(badge).toBeVisible();
    expect(initialReads.some((request) => request.indicatorsOnly)).toBe(true);
    expect(initialReads.every((request) => request.indicatorsOnly || request.pageSize === 1)).toBe(
      true,
    );
    await badge.click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    const selected = dialog.getByRole('radio', { name, exact: true });
    const proposal = dialog.getByRole('button', {
      name: `Possible recreation: ${textOf(later.fields, 'name')}`,
      exact: true,
    });
    await expect(selected.or(proposal)).toBeVisible();
    if (await proposal.isVisible()) await proposal.click();
    await expect(selected).toBeChecked();
  });
});

// Several proposals for a clicked workload are reviewed without showing
// the independent proposals of its neighboring deployment.
test('workload indicator scopes multiple discovery proposals', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { rpc, runtime, refreshReport } = await prepareRecreation(url, ['b', 'c']);
    await rpc({
      oneofKind: 'write',
      write: m.Write.create({
        kind: m.AssetKind.WORKLOAD,
        parent: runtime,
        changes: [
          field('name', 'Other deployment'),
          field('workload_kind', 'WORKLOAD_KIND_COMPOSE'),
          field('compose_project', 'project'),
          field('compose_service', 'other'),
        ],
      }),
    });
    const updated = report('b', 200n);
    updated.observedAt = 300n;
    updated.findings.push(...report('c', 200n).findings.slice(3));
    const [additional, ...instances] = report('d', 300n).findings.slice(3);
    updated.findings.push(renamed(additional, { compose_service: 'other' }), ...instances);
    await refreshReport(updated);
    await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
    const badge = page.getByRole('button', { name: 'Changes to clarify for worker-a' });
    await expect(badge).toBeVisible();
    await badge.click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    await expect(dialog.getByRole('button', { name: /^Possible recreation:/ })).toHaveCount(2);
    await expect(
      dialog.getByRole('button', { name: 'Possible recreation: worker-b', exact: true }),
    ).toBeVisible();
    await expect(
      dialog.getByRole('button', { name: 'Possible recreation: worker-c', exact: true }),
    ).toBeVisible();
  });
});

// Review must use the same facts and revision even when a badge is clicked
// while a newer permitted page is arriving.
test('a replaced discovery page cannot confirm its older selection', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { runtime, refreshReport, containers } = await prepareRecreation(url, ['b']);
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.goto(`${url}/#/?scope=${runtime.assetId}&scopeInc=${runtime.incarnation}`);
    const badge = page.getByRole('button', { name: 'Changes to clarify for worker-a' });
    await expect(badge).toBeVisible();
    const updated = report('b', 200n);
    updated.observedAt = 300n;
    updated.findings.at(-1)!.fields[0] = field('name', 'Worker updated');
    await refreshReport(updated);
    const gate = Promise.withResolvers<void>();
    const requested = Promise.withResolvers<void>();
    let held = false;
    const hold = async (route: Route) => {
      const request = sentRequest(route);
      if (!held && request.command.oneofKind === 'containerRecreations') {
        held = true;
        const response = await route.fetch();
        requested.resolve();
        await gate.promise;
        await route.fulfill({ response });
      } else await route.continue();
    };
    await page.route('**/omloom.workspace.v1.Workspace/Call', hold);
    await page.getByRole('button', { name: 'Refresh', exact: true }).click();
    await requested.promise;
    await badge.click();
    gate.resolve();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    await expect(
      dialog.getByRole('button', { name: 'Possible recreation: Worker updated', exact: true }),
    ).toBeVisible();
    await expect(dialog.getByRole('button', { name: 'Confirm', exact: true })).toHaveCount(0);
    expect((await containers()).page.total).toBe(1n);
  });
});

// A failed read is recoverable without changing scope; later pages always
// provide navigation back to the previous work.
test('retry a discovery read and return to the first proposal page', async ({ page }) => {
  await withFieldHost(async (url) => {
    const names = Array.from({ length: 26 }, (_, index) =>
      (index + 1).toString(16).padStart(64, '0'),
    ) as [string, ...string[]];
    const { workload } = await prepareRecreation(url, names);
    let unavailable = true;
    await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
      const request = sentRequest(route);
      if (unavailable && request.command.oneofKind === 'containerRecreations')
        await route.abort('failed');
      else await route.continue();
    });
    await page.goto(`${url}/#/?asset=${workload.assetId}&incarnation=${workload.incarnation}`);
    // The arriving list repeats the failed read by itself, so nothing may recover before that.
    await expect(page.getByText(/^Current accepted state · revision [1-9]/)).toBeVisible();
    const retry = page.getByRole('button', { name: 'Retry discovery review', exact: true });
    await expect(retry).toBeEnabled();
    unavailable = false;
    await retry.click();
    const dialog = page.getByRole('dialog', { name: 'Discovered container changes' });
    const proposals = dialog.getByRole('button', { name: /^Possible recreation:/ });
    await expect(proposals).toHaveCount(25);
    await dialog.getByRole('button', { name: 'More', exact: true }).click();
    await expect(proposals).toHaveCount(1);
    await dialog.getByRole('button', { name: 'First page', exact: true }).click();
    await expect(proposals).toHaveCount(25);
  });
});
