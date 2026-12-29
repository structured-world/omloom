import { test, expect, type Route } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
import type { AssetKind, AssetRef } from './messages.ts';
import { sentRequest, workspaceClient } from './workspace-client.ts';

for (const scenario of ['retry', 'scoped', 'restore'])
  test(`recorded power comparison: ${scenario}`, async ({ page }) => {
    // The actual server returns a result for the prior anchor; navigation must discard it.
    await withFieldHost(async (url) => {
      const { m, rpc } = workspaceClient(url);
      async function create(kind: AssetKind, name: string) {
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
      const rack = await create(m.AssetKind.RACK, 'Power rack');
      const device = await create(m.AssetKind.DEVICE, 'Server with two inputs');
      const a = await create(m.AssetKind.PORT, 'PSU connector one');
      const b = await create(m.AssetKind.PORT, 'PSU connector two');
      const common = await create(m.AssetKind.POWER_FEED, 'Shared supply');
      for (const [from, to, kind] of [
        [device, rack, m.RelationKind.INSTALLED_IN],
        [device, a, m.RelationKind.POWERED_BY],
        [device, b, m.RelationKind.POWERED_BY],
        [a, common, m.RelationKind.POWERED_BY],
        [b, common, m.RelationKind.POWERED_BY],
      ] as const) {
        await rpc({
          oneofKind: 'relation',
          relation: m.Relationship.create({ relation: { from, to, kind } }),
        });
      }
      await rpc({
        oneofKind: 'physical',
        physical: m.Physical.create({
          action: {
            oneofKind: 'define',
            define: {
              definition: m.PhysicalDefinition.create({
                target: device,
                basis: 'Reviewed both input bindings',
                powerSourcesComplete: true,
              }),
            },
          },
        }),
      });
      const route = (target: AssetRef) =>
        `${url}/#/?view=2&asset=${target.assetId}&incarnation=${target.incarnation}`;
      await page.goto(route(rack));
      const panel = page.getByRole('group', { name: 'Recorded power paths', exact: true });
      let failedInputRead = false;
      const failFirstInputRead = async (route: Route) => {
        const request = sentRequest(route);
        if (
          !failedInputRead &&
          request.command.oneofKind === 'read' &&
          request.command.read.powerInputs
        ) {
          failedInputRead = true;
          await route.abort('failed');
        } else await route.continue();
      };
      const toggle = panel.getByText('Compare recorded power paths', { exact: true });
      if (scenario === 'retry') {
        await page.route('**/omloom.workspace.v1.Workspace/Call', failFirstInputRead);
        await toggle.click();
        await expect(panel.getByRole('alert')).toBeVisible();
        await toggle.click();
        await page.unroute('**/omloom.workspace.v1.Workspace/Call', failFirstInputRead);
      }
      await panel.getByText('Compare recorded power paths', { exact: true }).click();
      const initial = panel.getByRole('region', { name: 'Input feed 1', exact: true });
      await expect(
        initial.getByRole('button', { name: 'PSU connector one', exact: true }),
      ).toBeVisible();
      await expect(
        initial.getByRole('button', { name: 'PSU connector two', exact: true }),
      ).toBeVisible();
      await expect(
        panel.getByRole('button', { name: 'Check power path separation', exact: true }),
      ).toBeDisabled();
      if (scenario === 'retry') {
        await expect(panel.getByRole('alert')).toHaveCount(0);
        return;
      }
      await page.goto(
        scenario === 'scoped'
          ? `${route(device)}&scope=${rack.assetId}&scopeInc=${rack.incarnation}`
          : route(device),
      );
      await panel.getByText('Compare recorded power paths', { exact: true }).click();
      await expect(
        panel.getByRole('button', { name: 'Check power path separation', exact: true }),
      ).toBeEnabled();
      await expect(panel.getByText('PSU connector one', { exact: true })).toBeVisible();
      await expect(panel.getByText('PSU connector two', { exact: true })).toBeVisible();
      await panel.getByRole('button', { name: 'Check power path separation', exact: true }).click();
      const result = panel.getByRole('region', { name: 'Power path result', exact: true });
      await expect(
        result.getByRole('heading', { name: 'Both inputs depend on Shared supply', exact: true }),
      ).toBeVisible();
      await result
        .getByRole('button', { name: 'Shared supply Shared dependency', exact: true })
        .first()
        .click();
      await expect(
        page
          .getByRole('region', { name: 'Resource details' })
          .getByRole('heading', { name: 'Shared supply', exact: true }),
      ).toBeVisible();
      await page.getByRole('button', { name: 'Close resource details', exact: true }).click();
      await expect(
        result.getByRole('heading', { name: 'Both inputs depend on Shared supply', exact: true }),
      ).toBeFocused();
      await panel.getByRole('button', { name: 'Change input A', exact: true }).click();
      await expect(
        initial.getByRole('button', { name: 'PSU connector one', exact: true }),
      ).toBeVisible();
      await expect(
        initial.getByRole('button', { name: 'PSU connector two', exact: true }),
      ).toBeVisible();
      await initial.getByRole('button', { name: 'PSU connector one', exact: true }).click();
      // Choose the distinct second input explicitly, independent of the stored ordering.
      await panel.getByRole('button', { name: 'Change input B', exact: true }).click();
      await panel
        .getByRole('region', { name: 'Input feed 2', exact: true })
        .getByRole('button', { name: 'PSU connector two', exact: true })
        .click();
      if (scenario === 'restore') return;
      const ready = Promise.withResolvers<void>();
      const release = Promise.withResolvers<void>();
      const delivered = Promise.withResolvers<void>();
      await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
        const request = sentRequest(route);
        if (request.command.oneofKind !== 'evaluateRequirements') return route.continue();
        const response = await route.fetch();
        ready.resolve();
        await release.promise;
        try {
          await route.fulfill({ response });
        } catch (error) {
          if (!route.request().failure()) throw error;
        } finally {
          delivered.resolve();
        }
      });
      try {
        await panel
          .getByRole('button', { name: 'Check power path separation', exact: true })
          .click();
        await ready.promise;
        await page.goto(route(common));
        await expect(
          page
            .getByRole('region', { name: 'Resource details' })
            .getByRole('heading', { name: 'Shared supply', exact: true }),
        ).toBeVisible();
        release.resolve();
        await delivered.promise;
        await expect(
          page.getByRole('region', { name: 'Power path result', exact: true }),
        ).toHaveCount(0);
        await expect(
          panel.getByText('Compare recorded power paths', { exact: true }),
        ).toBeVisible();
      } finally {
        release.resolve();
        await page.unrouteAll({ behavior: 'wait' });
      }
    });
  });
