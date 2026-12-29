import { test, expect, type Page } from '@playwright/test';
import { withFieldHost } from './field-host.ts';
import { sentRequest, workspaceClient } from './workspace-client.ts';

/** Holds the answers to the list reads that start after this call. */
async function holdLists(page: Page) {
  const arrived = Promise.withResolvers<void>();
  const release = Promise.withResolvers<void>();
  await page.route('**/omloom.workspace.v1.Workspace/Call', async (route) => {
    if (sentRequest(route).command.oneofKind === 'query') {
      arrived.resolve();
      await release.promise;
    }
    await route.continue();
  });
  return { arrived: arrived.promise, release: release.resolve };
}

test('another view replaces the shown one together with its data', async ({ page }) => {
  // The page used to rebuild itself around the old rows first and move again when the new ones came.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    await create(m.AssetKind.DEVICE, 'Steady server');
    await page.goto(url);
    const row = page.getByRole('button', { name: 'Steady server', exact: true });
    const heading = page.getByRole('heading', { level: 1 });
    const categories = page.getByRole('navigation', { name: 'Resource categories', exact: true });
    const selectors = page.getByRole('combobox', { name: 'Site', exact: true });
    const network = page
      .getByRole('navigation', { name: 'Views', exact: true })
      .getByRole('button', { name: 'Network' });
    await expect(row).toBeVisible();
    await expect(heading).toHaveText('Overview');

    const lists = await holdLists(page);
    await network.click();
    await lists.arrived;
    await expect(network).toHaveAttribute('aria-pressed', 'true');
    await expect(heading).toHaveText('Overview');
    await expect(row).toBeVisible();
    await expect(categories).toHaveCount(0);
    await expect(selectors).toHaveCount(0);

    lists.release();
    await expect(heading).toHaveText('Network');
    await expect(row).toHaveCount(0);
    await expect(categories).toBeVisible();
    await expect(selectors).toBeVisible();
  });
});

test('an unknown address names itself and leads back to the workspace', async ({ page }) => {
  // Every address used to open the workspace, so a mistyped link looked like an empty selection.
  await withFieldHost(async (url) => {
    await page.goto(`${url}/#/no/such/page`);
    await expect(page.getByRole('heading', { name: 'Page not found', exact: true })).toBeVisible();
    await page.getByRole('link', { name: 'Open the workspace', exact: true }).click();
    await expect(page.getByRole('heading', { level: 1, name: 'Overview' })).toBeVisible();
  });
});

test('a refresh leaves the map and the panels of the opened resource in place', async ({
  page,
}) => {
  // They used to be hidden or built anew for every read, which made the page jump.
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    await create(m.AssetKind.L2_DOMAIN, 'Steady segment');
    const server = await create(m.AssetKind.DEVICE, 'Steady server');
    const refresh = page.getByRole('banner').getByRole('button', { name: 'Refresh' });

    await page.goto(`${url}/#/?view=${m.View.NETWORK}`);
    const map = page.getByRole('region', { name: 'Current network topology', exact: true });
    await expect(map).toBeVisible();
    const lists = await holdLists(page);
    await refresh.click();
    await lists.arrived;
    await expect(map).toBeVisible();
    lists.release();
    await expect(refresh).toBeEnabled();

    await page.goto(
      `${url}/#/?view=${m.View.HARDWARE}&asset=${server.assetId}&incarnation=${server.incarnation}`,
    );
    const panel = page.getByRole('region', { name: 'Ownership and responsibility', exact: true });
    await expect(panel).toBeVisible();
    const shown = await panel.elementHandle();
    await expect(refresh).toBeEnabled();
    const next = await holdLists(page);
    await refresh.click();
    await next.arrived;
    await expect(panel).toBeVisible();
    next.release();
    await expect(refresh).toBeEnabled();
    expect(await shown.evaluate((element) => element.isConnected)).toBe(true);
  });
});
