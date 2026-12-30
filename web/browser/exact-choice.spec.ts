import { test, expect, type Page } from '@playwright/test';
import { mkdtemp, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { withFieldHost } from './field-host.ts';
import type { AssetRef } from './messages.ts';
import {
  CALLS,
  currentPlace,
  details,
  holdReads,
  resourceTree,
  rowsOf,
  treeRow,
} from './navigation.ts';
import { sentRequest, textField, workspaceClient } from './workspace-client.ts';

const LAPTOP = { width: 1280, height: 720 };
const PHONE = { width: 390, height: 844 };

const inventory = (page: Page) => page.getByRole('region', { name: 'Inventory', exact: true });
const here = (page: Page) => currentPlace(page).locator('[aria-current]');
const openTree = (page: Page) =>
  page.getByRole('button', { name: 'Browse the resource tree', exact: true }).click();

/** Two racks that each hold a device of the same name. */
async function equalDevices(url: string) {
  const { m, create } = workspaceClient(url);
  const place = async (name: string) => {
    const rack = await create(m.AssetKind.RACK, name);
    return { rack, device: await create(m.AssetKind.DEVICE, 'edge-07', rack) };
  };
  return { m, first: await place('R07'), second: await place('R08') };
}

/** Two devices of one name that only the ends of their descriptions tell apart. */
async function describedTwins(url: string) {
  const { m, rpc } = workspaceClient(url);
  const device = async (description: string): Promise<AssetRef> =>
    (
      await rpc({
        oneofKind: 'write',
        write: m.Write.create({
          kind: m.AssetKind.DEVICE,
          changes: [textField('name', 'edge-07'), textField('description', description)],
        }),
      })
    ).mutation.targets[0];
  return {
    m,
    upper: await device('Core replacement for Warsaw, R07 upper'),
    lower: await device('Core replacement for Warsaw, R08 lower'),
  };
}

for (const size of [LAPTOP, PHONE])
  test(`rows of the former branch are gone before the new ones arrive at ${size.width}px`, async ({
    page,
  }) => {
    // The new branch holds a device of the same name, so an old row would pass for it.
    await withFieldHost(async (url) => {
      const { first, second } = await equalDevices(url);
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?branch=${first.rack.assetId}&branchInc=${first.rack.incarnation}`);
      const row = inventory(page).getByRole('button', { name: 'edge-07', exact: true });
      await expect(here(page)).toHaveText('R07');
      await expect(row).toBeVisible();
      const held = await holdReads(page, 'query', second.rack);
      if (size === PHONE) await openTree(page);
      await treeRow(page, 'R08').click();
      await held.arrived;
      await expect(here(page)).toHaveText('R08');
      await expect(row).toHaveCount(0);
      await expect(inventory(page)).not.toContainText('1 resources');
      await expect(
        inventory(page).getByRole('status').getByText('Loading resources…'),
      ).toBeVisible();
      // Its place on the screen no longer leads anywhere.
      const address = page.url();
      const former = (await rowsOf(page).first().boundingBox())!;
      await page.mouse.click(former.x + former.width / 2, former.y + former.height / 2);
      expect(page.url()).toBe(address);

      // The former branch comes back at once: its rows are its own again.
      await page.goBack();
      await expect(here(page)).toHaveText('R07');
      await expect(row).toBeVisible();
      await page.goForward();
      await expect(here(page)).toHaveText('R08');
      await expect(row).toHaveCount(0);
      held.release();
      await expect(row).toBeVisible();
      await expect(inventory(page)).toContainText('1 resources');
      await row.focus();
      await page.keyboard.press('Enter');
      await expect(page).toHaveURL(new RegExp(`asset=${second.device.assetId}`));
      await expect(details(page)).toBeVisible();
    });
  });

test('a branch that cannot be read shows no rows of the former one', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { first, second } = await equalDevices(url);
    await page.setViewportSize(LAPTOP);
    await page.goto(`${url}/#/?branch=${first.rack.assetId}&branchInc=${first.rack.incarnation}`);
    await expect(rowsOf(page)).toHaveCount(1);
    await page.route(CALLS, (route) => {
      const { command } = sentRequest(route);
      return command.oneofKind === 'query' && command.query.focus?.assetId === second.rack.assetId
        ? route.abort('failed')
        : route.continue();
    });
    await treeRow(page, 'R08').click();
    await expect(page.getByRole('alert')).toBeVisible();
    await expect(here(page)).not.toHaveText('R07');
    await expect(rowsOf(page)).toHaveCount(0);
    // Nothing was counted.
    await expect(inventory(page)).not.toContainText(/\d resources/);
  });
});

test('on a phone an opened card never lists what the former place holds', async ({ page }) => {
  await withFieldHost(async (url) => {
    const { m, create } = workspaceClient(url);
    const rack = await create(m.AssetKind.RACK, 'R07');
    const device = await create(m.AssetKind.DEVICE, 'edge-07', rack);
    await create(m.AssetKind.DEVICE, 'edge-08', rack);
    await create(m.AssetKind.PORT, 'Gi1/0/24', device);
    await page.setViewportSize(PHONE);
    await page.goto(`${url}/#/?branch=${rack.assetId}&branchInc=${rack.incarnation}`);
    await expect(rowsOf(page)).toHaveCount(2);
    const held = await holdReads(page, 'query', device);
    await rowsOf(page).getByRole('button', { name: 'edge-07', exact: true }).click();
    const local = page.getByRole('region', { name: 'Local resources', exact: true });
    await expect(local).toBeVisible();
    await held.arrived;
    await expect(local.getByRole('button', { name: 'edge-08', exact: true })).toHaveCount(0);
    held.release();
    await expect(local.getByRole('button', { name: 'Gi1/0/24', exact: true })).toBeVisible();
    await expect(local.getByRole('button', { name: 'edge-08', exact: true })).toHaveCount(0);
  });
});

for (const size of [LAPTOP, PHONE])
  test(`the ends of long descriptions tell equal names apart at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { lower } = await describedTwins(url);
      await page.setViewportSize(size);
      await page.goto(url);
      await expect(rowsOf(page)).toHaveCount(2);
      if (size === PHONE) await openTree(page);
      const field = page.getByLabel('Find in tree', { exact: true });
      const found = page.getByRole('tree', { name: 'Resources found in the tree', exact: true });
      for (const [term, tree] of [
        ['', resourceTree(page)],
        ['edge', found],
      ] as const) {
        await field.fill(term);
        for (const end of ['R07 upper', 'R08 lower']) {
          const row = tree.getByRole('treeitem', { name: new RegExp(end) });
          await expect(row.locator('small')).toHaveText(`· …${end}`);
          // The whole of it is on the screen, not behind an ellipsis.
          expect(
            await row
              .locator('.ellipsis')
              .first()
              .evaluate((text) => text.scrollWidth <= text.clientWidth),
          ).toBe(true);
          await expect(row).toHaveAttribute('title', new RegExp(`Core replacement .* ${end}$`));
        }
      }
      await field.focus();
      await page.keyboard.press('ArrowDown');
      const active = found.locator('.resource-row.active');
      await expect(active).toHaveCount(1);
      if (!(await active.getAttribute('title'))!.endsWith('R08 lower'))
        await page.keyboard.press('ArrowDown');
      await expect(active).toHaveAttribute('title', /R08 lower$/);
      // The keyboard has no pointer to ask with, so the marked row says it in full.
      await expect(page.getByRole('tooltip')).toHaveText(/Core replacement for Warsaw, R08 lower$/);
      await page.keyboard.press('Enter');
      await expect(page).toHaveURL(new RegExp(lower.assetId));
    });
  });

for (const size of [LAPTOP, PHONE])
  test(`equal roots of a scope are told apart at ${size.width}px`, async ({ page }) => {
    await withFieldHost(async (url) => {
      const { m, create } = workspaceClient(url);
      const racks: AssetRef[] = [];
      for (const device of ['edge-07', 'edge-08']) {
        const rack = await create(m.AssetKind.RACK, 'R07');
        await create(m.AssetKind.DEVICE, device, rack);
        racks.push(rack);
      }
      const scope = racks
        .map(({ assetId, incarnation }) => `scope=${assetId}&scopeInc=${incarnation}`)
        .join('&');
      await page.setViewportSize(size);
      for (const [search, count] of [
        ['', 2],
        ['&search=nothing', 0],
      ] as const) {
        await page.goto(`${url}/#/?${scope}${search}`);
        await expect(rowsOf(page)).toHaveCount(count);
        for (const target of racks) {
          await currentPlace(page).getByRole('button', { name: '2 selected roots' }).click();
          await page
            .getByRole('button', { name: `R07 ${target.assetId.slice(-8)}`, exact: true })
            .click();
          await expect(page).toHaveURL(new RegExp(`asset=${target.assetId}`));
          await expect(details(page)).toBeVisible();
          await page.goBack();
          await expect(details(page)).toHaveCount(0);
        }
      }
    });
  });

for (const size of [LAPTOP, PHONE])
  test(`listed equal roots are told apart by their descriptions at ${size.width}px`, async ({
    page,
  }) => {
    await withFieldHost(async (url) => {
      const { upper, lower } = await describedTwins(url);
      const scope = [upper, lower]
        .map(({ assetId, incarnation }) => `scope=${assetId}&scopeInc=${incarnation}`)
        .join('&');
      const menu = () =>
        currentPlace(page).getByRole('button', { name: '2 selected roots' }).click();
      const choice = (distinction: string) =>
        page.getByRole('button', { name: `edge-07 ${distinction}`, exact: true });
      await page.setViewportSize(size);
      await page.goto(`${url}/#/?${scope}&search=Warsaw`);
      await expect(rowsOf(page)).toHaveCount(2);
      await menu();
      await expect(choice('…R07 upper')).toBeVisible();
      await choice('…R08 lower').click();
      await expect(page).toHaveURL(new RegExp(`asset=${lower.assetId}`));

      // With one of them in the list, nothing says that the other is not described the same.
      await page.goto(`${url}/#/?${scope}&search=lower`);
      await expect(rowsOf(page)).toHaveCount(1);
      await menu();
      for (const { assetId } of [upper, lower])
        await expect(choice(assetId.slice(-8))).toBeVisible();
    });
  });

test('a selected scope is no parent of a place whose way to it is hidden', async ({ page }) => {
  const dir = await mkdtemp(join(tmpdir(), 'omloom-scope-path-'));
  try {
    const kept = join(dir, 'data');
    const { rack, port } = await withFieldHost(
      async (url) => {
        const { m, create } = workspaceClient(url);
        const rack = await create(m.AssetKind.RACK, 'R07');
        const device = await create(m.AssetKind.DEVICE, 'Private host', rack);
        return { rack, port: await create(m.AssetKind.PORT, 'eth0', device) };
      },
      { kept },
    );
    const grants = join(dir, 'grants.json');
    const readable = (kinds: string[], read: object) => ({
      selection: { scope: 'kinds', kinds },
      read,
      write: { mode: 'all' },
      writable: true,
    });
    // The port is known to be inside the rack, but what holds it there has no name to show.
    await writeFile(
      grants,
      JSON.stringify([
        readable(['ASSET_KIND_RACK', 'ASSET_KIND_PORT'], { mode: 'all' }),
        readable(['ASSET_KIND_DEVICE'], { mode: 'selected', fields: ['relations'] }),
      ]),
    );
    await withFieldHost(
      async (url) => {
        await page.setViewportSize(LAPTOP);
        await page.goto(
          `${url}/#/?scope=${rack.assetId}&scopeInc=${rack.incarnation}` +
            `&branch=${port.assetId}&branchInc=${port.incarnation}`,
        );
        await expect(here(page)).toHaveText('eth0');
        // The way starts at the port; the rack is named beside it as the scope.
        await expect(currentPlace(page).getByRole('listitem')).toHaveCount(1);
        await expect(
          currentPlace(page).getByRole('button', { name: 'Selected scope: R07', exact: true }),
        ).toBeVisible();
        await expect(page.getByText('Private host')).toHaveCount(0);
      },
      { kept, command: ['target/debug/omloom-dev', '--grants', grants] },
    );
  } finally {
    await rm(dir, { recursive: true, force: true });
  }
});
